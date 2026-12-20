//! 由本机宿主提供固定模型连接。动作参数只能描述任务，不能指定密钥或传输目的地。
use crate::{Error, Result, Value, Values, native::Control, network, runtime::Params};
use reqwest::{Client, Url, header, redirect::Policy};
use serde_json::json;
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
pub struct AiConfig {
    endpoint: Url,
    origin: String,
    model: String,
    key: Arc<str>,
}

fn invalid(message: &str) -> Error {
    Error::new("INVALID_INPUT", message)
}

impl AiConfig {
    /// 仅接受完整的 Chat Completions 地址。允许本机模型使用回环 HTTP。
    pub fn new(endpoint: &str, model: &str, api_key: &str) -> Result<Self> {
        let origin = network::origin(endpoint)?;
        let endpoint = Url::parse(endpoint).map_err(|_| invalid("模型接口地址无效"))?;
        let local = endpoint.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint.path().ends_with("/chat/completions")
            || (endpoint.scheme() != "https" && !local)
        {
            return Err(invalid(
                "请使用完整的 HTTPS /chat/completions 地址，本机回环服务可使用 HTTP",
            ));
        }
        if model.trim().is_empty() || model.len() > 256 || model.chars().any(char::is_control) {
            return Err(invalid("请指定本机模型名称"));
        }
        if api_key.len() > 8192 || !api_key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(invalid("模型凭据格式无效"));
        }
        Ok(Self {
            endpoint,
            origin,
            model: model.trim().into(),
            key: Arc::from(api_key),
        })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn model(&self) -> &str {
        &self.model
    }
}

mod schema;

// 动作不拥有连接配置，也不能传入自定义 HTTP 标头、远程图片或工具定义。
fn validate_options(p: &Params, config: &AiConfig) -> Result<()> {
    for field in [
        "apiurlformat",
        "apikey",
        "apiorg",
        "baseurl",
        "url",
        "endpointurl",
        "header",
        "headers",
        "authorization",
        "proxy",
    ] {
        if !p.s(field, "").trim().is_empty() {
            return Err(Error::new(
                "PERMISSION",
                "AI 步骤只能使用宿主提供的模型连接，不能覆盖地址、请求头或凭据",
            ));
        }
    }
    let model = p.s("model", "");
    if (!model.is_empty() && model != config.model)
        || p.b("forceproxy", false)?
        || p.b("skipcertverify", false)?
    {
        return Err(Error::new(
            "PERMISSION",
            "AI 步骤禁止切换已授权的模型或传输配置",
        ));
    }
    if !matches!(p.s("endpoint", "chat").as_str(), "" | "chat")
        || p.s("outputmode", "direct") != "direct"
        || p.b("stream", false)?
        || p.i("n", 1)? != 1
        || !p.s("sessionid", "").is_empty()
    {
        return Err(invalid(
            "仅支持单次、非流式 Chat，连续对话请显式传入历史消息",
        ));
    }
    Ok(())
}

fn scenario(runner: &str, p: &Params) -> Result<(&'static str, bool)> {
    let id = if runner == "aivision" {
        "image.understanding"
    } else {
        "text.general"
    };
    let request = p.s(
        if runner == "ai" {
            "globalusecaseid"
        } else {
            "usecaseid"
        },
        "",
    );
    let fallback = !request.trim().is_empty() && request != id;
    if fallback && p.s("missingusecasebehavior", "UseBaseUseCase") != "UseBaseUseCase" {
        return Err(Error::step("未配置所选 AI 任务场景"));
    }
    Ok((id, fallback))
}

fn required(p: &Params, key: &str) -> Result<String> {
    let value = p.s(key, "");
    if value.trim().is_empty() {
        return Err(Error::step(format!("缺少 AI 参数 {key}")));
    }
    Ok(value)
}

fn text_prompt(p: &Params) -> Result<String> {
    let goal = match p.s("operation", "summarize").as_str() {
        "custom" => return required(p, "systemprompt"),
        "summarize" => "概括材料要点、关键数字和结论。".to_owned(),
        "rewrite" => "重新表述原文，保留信息和原意。".into(),
        "shorten" => "删去重复和赘述，保留核心事实。".into(),
        "expand" => "补充必要的解释和衔接，不捏造新事实。".into(),
        "translate" => format!(
            "翻译成{}，保留原文的段落和术语。",
            p.s("targetlanguage", "中文")
        ),
        "proofread" => "校正错字、标点和语病，保留作者原意。".into(),
        "tone" => "按照补充要求调整语气，保持原有事实。".into(),
        "title" => "根据材料拟定简洁的标题。".into(),
        "keywords" => "提取能代表材料主题的关键词。".into(),
        _ => return Err(invalid("未知 AI 文本操作")),
    };
    Ok(format!(
        "{goal}只输出处理结果。\n{}",
        p.s("instructions", "")
    ))
}

fn parsed(p: &Params, key: &str) -> Result<Value> {
    let v = p.val(key);
    if let Some(s) = v.as_str() {
        serde_json::from_str(s).map_err(|_| invalid("AI 参数需要有效 JSON"))
    } else {
        Ok(v)
    }
}
fn categories(p: &Params) -> Result<Values> {
    let mut values = Values::new();
    let mut keys = std::collections::HashSet::new();
    for (key, v) in network::pairs(&p.val("categories"), '=')? {
        let key = key.trim();
        if key.is_empty() || !keys.insert(key.to_lowercase()) || !v.is_string() {
            return Err(invalid("分类键不能为空或重复，分类说明须为文本"));
        }
        values.insert(key.into(), v);
    }
    if values.is_empty() {
        return Err(invalid("请至少提供一个分类"));
    }
    Ok(values)
}
fn canonical<'a>(categories: &'a Values, s: &str) -> Option<&'a str> {
    let key = s.trim().to_lowercase();
    categories
        .keys()
        .find(|k| k.to_lowercase() == key)
        .map(String::as_str)
}

fn image(p: &Params) -> Result<String> {
    let data = p.0.get("image").and_then(Value::as_str).unwrap_or("");
    if !data.starts_with("data:image/") {
        return Err(invalid("图片理解只接收已载入的图片变量"));
    }
    let (w, h, pixels) = crate::images::decode_rgba(data)?;
    let data = crate::images::rgba_data_url(w, h, pixels)?;
    let payload = data
        .split_once(',')
        .ok_or_else(|| invalid("图片编码失败"))?
        .1;
    if payload.len() / 4 * 3 - payload.bytes().rev().take_while(|&b| b == b'=').count()
        > 10 * 1024 * 1024
    {
        return Err(Error::new("LIMIT", "图片 PNG 编码超过 10 MiB"));
    }
    Ok(data)
}

struct Task {
    messages: Vec<Value>,
    response_format: Option<Value>,
    labels: Option<Values>,
}
impl Task {
    fn new(runner: &str, p: &Params) -> Result<Self> {
        let mut response_format = None;
        let mut labels = None;
        let (system, user) = match runner {
            "ai" => {
                if !p.s("respformat", "").trim().is_empty() {
                    let format = if p.s("respformat", "") == "json_object" {
                        json!({"type":"json_object"})
                    } else {
                        parsed(p, "respformat")?
                    };
                    match format["type"].as_str() {
                        Some("json_object") => {}
                        Some("json_schema") => schema::check(&format["json_schema"]["schema"])?,
                        _ => return Err(invalid("只支持 json_object 和 json_schema 响应格式")),
                    }
                    response_format = Some(format);
                }
                (p.s("systemprompt", ""), Value::from(required(p, "prompt")?))
            }
            "aitext" => (text_prompt(p)?, required(p, "text")?.into()),
            "aivision" => {
                let question = required(p, "question")?;
                let context = p.s("contexttext", "");
                let text = if context.is_empty() {
                    question
                } else {
                    format!("{question}\n背景材料：\n{context}")
                };
                (
                    p.s("systemprompt", ""),
                    json!([
                        {"type":"text","text":text},
                        {"type":"image_url","image_url":{"url":image(p)?}}
                    ]),
                )
            }
            "aiclassify" => {
                let map = categories(p)?;
                let default = p.s("defaultkey", "");
                if !default.trim().is_empty() && canonical(&map, &default).is_none() {
                    return Err(invalid("默认分类必须是现有分类键"));
                }
                let ids = map.keys().collect::<Vec<_>>();
                let schema = json!({"type":"object","properties":{"key":{"type":"string","enum":ids},"reason":{"type":"string"}},
                    "required":["key","reason"],"additionalProperties":false});
                response_format = Some(schema::format("classification", schema));
                let prompt = format!(
                    "选择最符合材料的一项，用 key 返回分类键，reason 简述依据。分类定义：{}\n{}",
                    Value::Object(map.clone()),
                    p.s("instructions", "")
                );
                labels = Some(map);
                (prompt, required(p, "text")?.into())
            }
            "aiextract" => {
                let schema = parsed(p, "jsonschema")?;
                schema::check(&schema)?;
                response_format = Some(schema::format("extraction", schema));
                (
                    format!(
                        "从材料中提取符合指定 JSON Schema 的数据，只输出 JSON 对象。\n{}",
                        p.s("instructions", "")
                    ),
                    required(p, "text")?.into(),
                )
            }
            _ => return Err(invalid("未知 AI 步骤")),
        };
        let mut messages = Vec::new();
        if !system.is_empty() {
            messages.push(json!({"role":"system","content":system}))
        }
        if runner == "ai" && !p.s("historymessages", "").trim().is_empty() {
            let Value::Array(previous) = parsed(p, "historymessages")? else {
                return Err(invalid("历史消息需要数组"));
            };
            if previous.len() > 256 {
                return Err(Error::new("LIMIT", "历史消息超过 256 条"));
            }
            for message in previous {
                if !matches!(
                    message["role"].as_str(),
                    Some("system" | "user" | "assistant")
                ) || !message["content"].is_string()
                {
                    return Err(invalid("历史消息只支持 system、user、assistant 文本"));
                }
                if message["role"] == "system" && messages.first() == Some(&message) {
                    continue;
                }
                messages.push(json!({"role":message["role"],"content":message["content"]}));
            }
        }
        messages.push(json!({"role":"user","content":user}));
        Ok(Self {
            messages,
            response_format,
            labels,
        })
    }

    fn body(&self, runner: &str, model: &str, p: &Params) -> Result<Vec<u8>> {
        let mut body = json!({"model":model,"messages":self.messages,"stream":false});
        let mut tokens = p.i(
            if runner == "ai" {
                "maxtokens"
            } else {
                "maxoutputtokens"
            },
            0,
        )?;
        if runner == "aiclassify" && tokens == 0 {
            tokens = 512
        }
        if !(0..=1_048_576).contains(&tokens) {
            return Err(invalid("AI 输出 Token 数超出范围"));
        }
        if tokens > 0 {
            body["max_completion_tokens"] = tokens.into()
        }
        for (key, out, limit, default) in [
            ("temperature", "temperature", 2., 0.2),
            ("topp", "top_p", 1., 1.),
        ] {
            if runner != "ai" && (key == "topp" || p.s(key, "").trim().is_empty()) {
                continue;
            }
            let number = if p.s(key, "").trim().is_empty() {
                default
            } else {
                crate::value::number(&p.val(key))?
            };
            if !(0.0..=limit).contains(&number) {
                return Err(invalid("AI 采样参数超出范围"));
            }
            body[out] = number.into();
        }
        if let Some(format) = &self.response_format {
            body["response_format"] = format.clone()
        }
        if runner == "ai" {
            let stops = p
                .s("stop", "")
                .lines()
                .filter(|s| !s.is_empty())
                .map(crate::value::unescape)
                .collect::<Vec<_>>();
            if stops.len() > 4 {
                return Err(invalid("停止符不能超过 4 个"));
            }
            if !stops.is_empty() {
                body["stop"] = stops.into()
            }
            for (key, value) in network::pairs(&p.val("extraprops"), '=')? {
                match key.as_str() {
                    "seed" => body["seed"] = crate::value::int(&value)?.into(),
                    "frequency_penalty" | "presence_penalty" => {
                        let n = crate::value::number(&value)?;
                        if !(-2.0..=2.0).contains(&n) {
                            return Err(invalid("AI 惩罚系数超出范围"));
                        }
                        body[key] = n.into();
                    }
                    _ => {
                        return Err(invalid(
                            "仅支持 seed、frequency_penalty 和 presence_penalty 附加参数",
                        ));
                    }
                }
            }
        }
        let data = serde_json::to_vec(&body).map_err(|_| invalid("无法编码模型请求"))?;
        if data.len() > 16 * 1024 * 1024 {
            return Err(Error::new("LIMIT", "模型请求超过 16 MiB"));
        }
        Ok(data)
    }
}

fn complete(
    task: Task,
    p: &Params,
    runner: &str,
    config: &AiConfig,
    raw: String,
) -> Result<Values> {
    let response: Value =
        serde_json::from_str(&raw).map_err(|_| Error::step("模型接口未返回有效 JSON"))?;
    // 原始响应可能被写入变量或调试快照，拒绝回显本机凭据的响应。
    if !config.key.is_empty()
        && (raw.contains(config.key.as_ref()) || response.to_string().contains(config.key.as_ref()))
    {
        return Err(Error::new("PERMISSION", "模型响应包含本机凭据，已拒绝传递"));
    }
    let choice = &response["choices"][0];
    let finish = choice["finish_reason"].as_str().unwrap_or("");
    let message = &choice["message"];
    let answer = message["content"]
        .as_str()
        .ok_or_else(|| Error::step("模型未返回文本消息"))?;
    let usage = &response["usage"];
    let input = usage["prompt_tokens"].as_u64().unwrap_or(0);
    let output = usage["completion_tokens"].as_u64().unwrap_or(0);
    let cached = usage["prompt_tokens_details"]["cached_tokens"]
        .as_u64()
        .unwrap_or(0);
    let total = usage["total_tokens"]
        .as_u64()
        .unwrap_or(input.saturating_add(output));
    let model = response["model"].as_str().unwrap_or(config.model());
    let invocation = response["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("local-{:032x}", rand::random::<u128>()));
    let (id, fallback) = scenario(runner, p)?;
    let mut result = json!({"isSuccess":true,"model":model,"inputTokens":input,
        "outputTokens":output,"totalTokens":total,"cachedInputTokens":cached,
        "invocationId":invocation,"resolvedUseCaseId":id,"useCaseFallbackUsed":fallback,
        "finishReason":finish});
    if let Some(format) = &task.response_format {
        if !matches!(finish, "stop" | "") {
            return Err(Error::step("结构化响应未正常完成"));
        }
        let data: Value =
            serde_json::from_str(answer).map_err(|_| Error::step("模型未返回有效的 JSON 对象"))?;
        if !data.is_object() {
            return Err(Error::step("模型返回的结果需要是 JSON 对象"));
        }
        if let Some(labels) = &task.labels {
            let key = data["key"]
                .as_str()
                .ok_or_else(|| Error::step("分类结果缺少 key"))?;
            let reason = data["reason"]
                .as_str()
                .ok_or_else(|| Error::step("分类结果缺少 reason"))?;
            let known = canonical(labels, key);
            let selected = known
                .or_else(|| canonical(labels, &p.s("defaultkey", "")))
                .ok_or_else(|| Error::step("未知分类且没有指定默认分类"))?;
            result["categoryKey"] = selected.into();
            result["reason"] = reason.into();
            result["usedDefaultKey"] = known.is_none().into();
        } else if let Some(schema) = format["json_schema"].get("schema") {
            schema::validate(&data, schema)?;
        }
        if runner == "aiextract" {
            result["resultObject"] = data
        }
        result["resultJson"] = answer.into();
    }
    if matches!(runner, "ai" | "aitext" | "aivision") {
        result["result"] = answer.into()
    }
    if runner == "ai" {
        let mut history = task.messages;
        history.push(json!({"role":"assistant","content":answer}));
        result["historyMessages"] = history.into();
        result["rawResponse"] = raw.into();
        result["promptTokens"] = input.into();
        result["completionTokens"] = output.into();
        result["actualModel"] = model.into();
        result["reasoningContent"] = message["reasoning_content"].as_str().unwrap_or("").into();
    }
    let Value::Object(out) = result else {
        unreachable!()
    };
    Ok(out)
}

pub(crate) fn execute(
    runner: &str,
    p: &Params,
    config: Option<&AiConfig>,
    allowed: &[String],
    control: &Control,
) -> Result<Values> {
    control.check()?;
    let config =
        config.ok_or_else(|| Error::new("PERMISSION", "请先由本机宿主配置 AI 模型连接"))?;
    if !allowed.iter().any(|s| s == config.origin()) {
        return Err(Error::new("PERMISSION", "未授权连接指定的模型服务"));
    }
    validate_options(p, config)?;
    scenario(runner, p)?;
    if p.0.values().map(crate::value::size).sum::<usize>() > 18 * 1024 * 1024 {
        return Err(Error::new("LIMIT", "模型输入超过 18 MiB"));
    }
    let task = Task::new(runner, p)?;
    let body = task.body(runner, &config.model, p)?;
    let secs = p.i("expireseconds", 120)?.clamp(1, 300) as u64;
    control.check()?;
    let client = Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .timeout(control.cap(Duration::from_secs(secs)))
        .build()
        .map_err(|_| Error::step("模型客户端初始化失败"))?;
    let mut req = client
        .post(config.endpoint.clone())
        .header(header::CONTENT_TYPE, "application/json")
        .body(body);
    if !config.key.is_empty() {
        let mut bearer = header::HeaderValue::from_str(&format!("Bearer {}", config.key))
            .map_err(|_| invalid("模型凭据格式无效"))?;
        bearer.set_sensitive(true);
        req = req.header(header::AUTHORIZATION, bearer);
    }
    let (status, _, buf) = network::receive(req, false, control).map_err(|e| match e.code {
        "CANCELLED" | "TIMEOUT" | "LIMIT" => e,
        _ => Error::step("模型请求失败，请检查服务状态和网络设置"),
    })?;
    control.check()?;
    if !status.is_success() {
        return Err(Error::step(format!(
            "模型请求失败（HTTP {}）",
            status.as_u16()
        )));
    }
    if buf.len() > 2 * 1024 * 1024 {
        return Err(Error::new("LIMIT", "模型响应超过 2 MiB"));
    }
    let raw = String::from_utf8(buf).map_err(|_| Error::step("模型响应需要 UTF-8"))?;
    complete(task, p, runner, config, raw)
}
