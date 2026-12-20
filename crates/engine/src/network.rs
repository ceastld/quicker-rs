//! HTTP 和 HTML 步骤。授权以 URL 来源（协议、主机、端口）为单位。
use crate::native::Control;
use crate::{Error, Result, Value, Values, files, runtime::Params};
use reqwest::{Client, Method, Url, header, redirect::Policy};
use serde_json::json;
use std::{path::Path, time::Duration};

pub fn origin(raw: &str) -> Result<String> {
    let url = Url::parse(raw).map_err(|_| Error::step("无效的 HTTP 网址"))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::step("需要不包含凭据的 HTTP(S) 网址"));
    }
    Ok(url.origin().ascii_serialization())
}
fn invalid(reason: &str) -> Error {
    Error::new("INVALID_INPUT", reason)
}
fn object(v: Value) -> Values {
    let Value::Object(v) = v else { unreachable!() };
    v
}
pub(crate) fn pairs(v: &Value, sep: char) -> Result<Values> {
    if v.is_object() {
        return Ok(v.as_object().unwrap().clone());
    }
    let s = v.as_str().unwrap_or_default().trim();
    if s.starts_with('{') {
        return serde_json::from_str(s).map_err(|_| invalid("需要 JSON 对象"));
    }
    s.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (k, v) = line
                .split_once(sep)
                .ok_or_else(|| invalid("键值对格式错误"))?;
            Ok((k.trim().into(), v.trim().into()))
        })
        .collect()
}
pub(crate) fn receive(
    req: reqwest::RequestBuilder,
    download: bool,
    control: &Control,
) -> Result<(reqwest::StatusCode, header::HeaderMap, Vec<u8>)> {
    // 已在异步运行时内的宿主不得嵌套 block_on。作用域线程随请求返回并回收。
    if tokio::runtime::Handle::try_current().is_ok() {
        return std::thread::scope(|scope| {
            scope
                .spawn(move || receive(req, download, control))
                .join()
                .map_err(|_| Error::step("网络请求线程异常退出"))?
        });
    }
    // 取消时丢弃尚未完成的请求。无需后台下载线程，避免动作返回后继续写入目标。
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::step("无法初始化网络运行环境"))?;
    let result = runtime.block_on(async {
        let read = async {
            control.check()?;
            let mut resp = req
                .send()
                .await
                .map_err(|e| Error::step(format!("请求失败 · {}", e.without_url())))?;
            control.check()?;
            let status = resp.status();
            if download && !status.is_success() {
                return Err(Error::step(format!("下载失败 · {status}")));
            }
            let mut data = Vec::new();
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|_| Error::step("读取响应失败"))?
            {
                control.check()?;
                if data.len() + chunk.len() > 16 * 1024 * 1024 {
                    return Err(Error::new("LIMIT", "响应超过 16 MiB"));
                }
                data.extend_from_slice(&chunk);
            }
            control.check()?;
            Ok((status, resp.headers().clone(), data))
        };
        let mut read = std::pin::pin!(read);
        loop {
            control.check()?;
            if let Ok(result) =
                tokio::time::timeout(control.cap(Duration::from_millis(30)), read.as_mut()).await
            {
                control.check()?;
                break result;
            }
        }
    });
    runtime.shutdown_background();
    result
}
pub fn request(
    p: &Params,
    download: bool,
    allowed: &[String],
    root: Option<&Path>,
    write: bool,
    control: &Control,
) -> Result<Values> {
    let raw = p.s("url", "");
    let source = origin(&raw)?;
    if !allowed.contains(&source) {
        return Err(Error::new("PERMISSION", format!("未授权联网来源 {source}")));
    }
    if p.b("skipcertverify", false)? || p.b("usesse", false)? || p.b("forceproxy", false)? {
        return Err(invalid("不支持忽略证书、指定代理或 SSE"));
    }
    let secs = p.i("expireseconds", 15)?.clamp(1, 60);
    let run = control.clone();
    let policy = if p.b("noautoredirect", false)? {
        Policy::none()
    } else {
        Policy::custom(move |a| {
            if run.stopped() {
                return a.stop();
            }
            if a.previous().len() >= 5
                || a.url().origin().ascii_serialization() != source
                || !a.url().username().is_empty()
                || a.url().password().is_some()
            {
                a.error("重定向超出授权范围")
            } else {
                a.follow()
            }
        })
    };
    control.check()?;
    let client = Client::builder()
        .redirect(policy)
        .timeout(control.cap(Duration::from_secs(secs as u64)))
        .build()
        .map_err(|_| Error::step("无法初始化 HTTP 客户端"))?;
    let method = if download {
        Method::GET
    } else {
        let name = p.s("method", "GET").to_ascii_uppercase();
        if !matches!(
            name.as_str(),
            "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
        ) {
            return Err(invalid("未知请求方法"));
        }
        Method::from_bytes(name.as_bytes()).map_err(|_| invalid("请求方法无效"))?
    };
    let with_body = method != Method::GET && method != Method::HEAD;
    let output = if download {
        "File".to_owned()
    } else {
        p.s("resulttype", "Text")
    };
    if !matches!(output.as_str(), "Text" | "Image" | "File") {
        return Err(invalid("不支持的响应类型"));
    }
    if output == "File" && (!write || root.is_none()) {
        return Err(Error::new("PERMISSION", "保存响应需要授权可写目录"));
    }
    let mut headers = header::HeaderMap::new();
    for (key, value) in pairs(&p.val("header"), ':')? {
        let name = header::HeaderName::try_from(key).map_err(|_| invalid("请求头名称无效"))?;
        if matches!(
            name,
            header::HOST
                | header::CONTENT_LENGTH
                | header::TRANSFER_ENCODING
                | header::PROXY_AUTHORIZATION
        ) {
            return Err(invalid("无法自定义传输相关请求头"));
        }
        headers.insert(
            name,
            header::HeaderValue::try_from(crate::value::text(&value))
                .map_err(|_| invalid("请求头内容无效"))?,
        );
    }
    let explicit_content_type = headers.contains_key(header::CONTENT_TYPE);
    let mut req = client
        .request(method, &raw)
        .header(header::USER_AGENT, p.s("ua", "Quicker-RS"))
        .headers(headers);
    let cookie = p.s("cookie", "");
    if !cookie.is_empty() {
        req = req.header(header::COOKIE, cookie)
    }
    if with_body {
        let body = p.val("body");
        let text = crate::value::text(&body);
        let (bytes, ct) = match p.s("bodytype", "JSON").as_str() {
            "JSON" => (text.into_bytes(), "application/json"),
            "Text" => (text.into_bytes(), "text/plain; charset=utf-8"),
            "FORM" => {
                let mut form = reqwest::Url::parse("http://localhost/").unwrap();
                for (key, v) in pairs(&body, '=')? {
                    form.query_pairs_mut()
                        .append_pair(&key, &crate::value::text(&v));
                }
                (
                    form.query().unwrap_or("").as_bytes().to_owned(),
                    "application/x-www-form-urlencoded",
                )
            }
            _ => return Err(invalid("请求体仅支持 Text、JSON 和 FORM")),
        };
        let content_type = p.s("contenttype", "");
        req = req.body(bytes);
        if !explicit_content_type {
            req = req.header(
                header::CONTENT_TYPE,
                if content_type.is_empty() {
                    ct
                } else {
                    &content_type
                },
            );
        }
    }
    control.check()?;
    let (status, headers, buf) = receive(req, download, control)?;
    control.check()?;
    let field = |name: &str| {
        headers
            .get(name)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
    };
    let content = match output.as_str() {
        "File" => {
            let url = Url::parse(&raw).unwrap();
            let name = p.s("savename", "");
            let name = if name.is_empty() {
                url.path_segments()
                    .and_then(|mut s| s.next_back())
                    .filter(|k| !k.is_empty())
                    .unwrap_or("download.bin")
            } else {
                &name
            };
            if name.contains(['/', '\\', ':', '\0']) || matches!(name, "." | "..") {
                return Err(invalid("文件名不能包含目录"));
            }
            let dir = p.s("savepath", "");
            let folder = Path::new(&dir);
            let root = root.unwrap();
            let mut candidate = folder.join(name);
            if p.b("autorename", false)? {
                let stem = Path::new(name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy();
                let suffix = Path::new(name)
                    .extension()
                    .map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
                for i in 1..=1000 {
                    control.check()?;
                    if files::metadata(root, &candidate.to_string_lossy()).is_err() {
                        break;
                    }
                    candidate = folder.join(format!("{stem}_{i}{suffix}"));
                }
            }
            control.check()?;
            let path = files::write_new(root, write, &candidate.to_string_lossy(), &buf)?;
            control.check()?;
            if download {
                return Ok(object(
                    json!({"savedPath":path,"downloadSize":buf.len().to_string(),"eTag":field("etag"),"contentMd5":field("content-md5")}),
                ));
            }
            path.to_string_lossy().into_owned()
        }
        "Image" => crate::images::image_data(&buf)?,
        _ => {
            let charset = field("content-type")
                .split(';')
                .find_map(|part| {
                    let (k, v) = part.trim().split_once('=')?;
                    (k.eq_ignore_ascii_case("charset")).then(|| v.trim_matches('"'))
                })
                .unwrap_or("utf-8");
            let enc =
                encoding_rs::Encoding::for_label(charset.as_bytes()).unwrap_or(encoding_rs::UTF_8);
            enc.decode(&buf).0.into_owned()
        }
    };
    let mut cookies = Values::new();
    for raw in headers.get_all(header::SET_COOKIE) {
        if let Some((name, value)) = raw
            .to_str()
            .ok()
            .and_then(|v| v.split(';').next()?.split_once('='))
        {
            cookies.insert(name.into(), value.into());
        }
    }
    let headers: Values = headers
        .iter()
        .map(|(name, v)| (name.to_string(), v.to_str().unwrap_or_default().into()))
        .collect();
    let mut out = object(
        json!({"statusCode":status.as_u16(),"respHeaders":headers,"respCookies":cookies,"isSuccess":status.is_success()}),
    );
    out.insert(
        if output == "Image" {
            "imgResult"
        } else {
            "content"
        }
        .into(),
        content.into(),
    );
    Ok(out)
}

// 把常见的 XPath 子集转换为 CSS 选择器。对复杂表达式显式报错，防止静默误选。
fn selector(raw: &str) -> Result<scraper::Selector> {
    let css = if raw.starts_with('/') || raw.starts_with(".//") {
        let mut x = raw
            .trim_start_matches('.')
            .trim_start_matches('/')
            .replace("//", " ")
            .replace('/', " > ")
            .replace("[@", "[");
        let nth = regex::Regex::new(r"\[(\d+)\]").unwrap();
        x = nth.replace_all(&x, ":nth-of-type($1)").into_owned();
        x
    } else {
        raw.to_string()
    };
    scraper::Selector::parse(&css).map_err(|_| invalid("选择器无效。支持 CSS 或简单 XPath"))
}
pub fn extract(p: &Params) -> Result<Values> {
    use scraper::Html;
    let raw = p.s("source", "");
    if raw.len() > 4 * 1024 * 1024 {
        return Err(Error::new("LIMIT", "HTML 超出 4 MiB"));
    }
    let doc = Html::parse_document(&raw);
    let xpath = p.s("xpath", "");
    let path = if xpath.is_empty() { "body" } else { &xpath };
    let mut values = vec![];
    let all = p.s("selecttarget", "single") == "all";
    let kind = p.s("returntype", "InnerHtml");
    let mut total = 0;
    let query = selector(path)?;
    for node in doc.select(&query) {
        let val = match p.s("operation", "extractText").as_str() {
            "extractTable" => {
                let tr = selector("tr")?;
                let cell = selector("th, td")?;
                let mut rows = node.select(&tr).map(|r| {
                    r.select(&cell)
                        .map(|td| td.text().collect::<String>().trim().to_owned())
                        .collect::<Vec<_>>()
                });
                let names = rows.next().unwrap_or_default();
                Value::Array(
                    rows.map(|r| {
                        Value::Object(
                            names
                                .iter()
                                .cloned()
                                .zip(r.into_iter().map(Value::from))
                                .collect(),
                        )
                    })
                    .collect(),
                )
            }
            "extractText" => Value::String(match kind.as_str() {
                "InnerHtml" => node.inner_html(),
                "OuterHtml" => node.html(),
                "InnerText" => node.text().collect(),
                "Attribute" => node
                    .value()
                    .attr(&p.s("attribute", ""))
                    .unwrap_or_default()
                    .to_owned(),
                _ => return Err(invalid("不支持该 HTML 返回方式")),
            }),
            _ => return Err(invalid("不支持该 HTML 操作")),
        };
        total += crate::value::size(&val);
        if total > 8 * 1024 * 1024 || values.len() >= 10000 {
            return Err(Error::new("LIMIT", "HTML 输出过大"));
        }
        values.push(val);
        if !all {
            break;
        }
    }
    if values.is_empty() {
        return Err(Error::step("没有匹配的 HTML 元素"));
    }
    let result = if all {
        Value::Array(values)
    } else {
        values.remove(0)
    };
    Ok(object(json!({"value":result})))
}
