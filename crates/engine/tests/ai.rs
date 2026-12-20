#![cfg(not(target_arch = "wasm32"))]
use quicker_engine::{
    Engine, Error, Event, Host, Options, Program, Result, Trace, Value, Values, ai::AiConfig,
    native::Resources,
};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::atomic::Ordering,
    thread::{self, JoinHandle},
    time::Duration,
};

const MOCK_KEY: &str = "synthetic-model-token";
fn args(v: Value) -> Values {
    v.as_object().unwrap().clone()
}

#[derive(Default)]
struct TestHost {
    resources: Resources,
    snapshots: Vec<Value>,
}
impl Host for TestHost {
    fn selection(&mut self) -> Result<String> {
        Ok("会议决定由小林在本周五完成原型评审。".into())
    }
    fn desktop(&mut self, runner: &str, p: &Values) -> Result<Values> {
        self.resources.execute(runner, p)
    }
    fn emit(&mut self, _: &Event) -> Result<()> {
        Ok(())
    }
    fn after_step(&mut self, t: &Trace, inputs: &Values, vars: &Values, e: Option<&Error>) {
        self.snapshots.push(json!([t, inputs, vars, e]));
    }
}

fn reply(answer: &str) -> Value {
    json!({"id":"call-42","model":"toy","choices":[{"message":{"role":"assistant","content":answer},"finish_reason":"stop"}],
        "usage":{"prompt_tokens":8,"prompt_tokens_details":{"cached_tokens":3},"completion_tokens":2,"total_tokens":10}})
}
fn local_server(status: &'static str, body: Value) -> (Resources, JoinHandle<Value>) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        socket.local_addr().unwrap()
    );
    let mut resources = Resources::default();
    resources.ai = Some(AiConfig::new(&url, "toy", MOCK_KEY).unwrap());
    resources.allow_origin(&url).unwrap();
    let task = thread::spawn(move || {
        let (mut client, _) = socket.accept().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut input = BufReader::new(&client);
        let mut first = String::new();
        input.read_line(&mut first).unwrap();
        assert_eq!(first, "POST /v1/chat/completions HTTP/1.1\r\n");
        let mut len = None;
        let mut auth = false;
        loop {
            let mut line = String::new();
            assert!(input.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            let (key, value) = line.split_once(':').unwrap();
            match key.to_ascii_lowercase().as_str() {
                "authorization" => auth = value.trim() == format!("Bearer {MOCK_KEY}"),
                "content-length" => len = Some(value.trim().parse::<usize>().unwrap()),
                _ => {}
            }
        }
        assert!(auth);
        let mut content = vec![0; len.unwrap()];
        input.read_exact(&mut content).unwrap();
        assert!(!String::from_utf8_lossy(&content).contains(MOCK_KEY));
        let request = serde_json::from_slice::<Value>(&content).unwrap();
        assert_eq!(request["model"], "toy");
        assert_eq!(request["stream"], false);
        let response = body.to_string();
        write!(client,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).unwrap();
        if status.starts_with("307") {
            socket.set_nonblocking(true).unwrap();
            thread::sleep(Duration::from_millis(80));
            assert!(socket.accept().is_err(), "同源重定向不应产生第二个连接");
        }
        request
    });
    (resources, task)
}
fn invoke(name: &str, p: Value, answer: &str) -> (Values, Value) {
    let (mut res, worker) = local_server("200 OK", reply(answer));
    let output = res.execute(name, &args(p)).unwrap();
    (output, worker.join().unwrap())
}

#[test]
fn actual_action_binds_chat_outputs_without_secret_in_trace() {
    let (resources, worker) = local_server("200 OK", reply("六月"));
    let mut host = TestHost {
        resources,
        ..Default::default()
    };
    let body = json!({"variables":[{"key":"结果"},{"key":"历史","type":99},{"key":"数量","type":12}],"steps":[
        {"stepRunnerKey":"sys:ai","inputParams":{"modelSource":"global","prompt":"本月？","systemPrompt":"只回答月份",
         "maxTokens":16,"historyMessages":[{"role":"user","content":"今天是六月一日"}]},
         "outputParams":{"result":"结果","historyMessages":"历史","totalTokens":"数量"}},
        {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"结果"}}}
    ]});
    let mut engine = Engine::new();
    engine
        .register("demo", Program::compile(&body.to_string()).unwrap())
        .unwrap();
    engine.check("demo", false).unwrap();
    let out = engine
        .run(
            "demo",
            &Options {
                trace: true,
                ..Default::default()
            },
            &mut host,
        )
        .unwrap();
    assert_eq!(out.return_value, "六月");
    assert_eq!(out.variables["数量"], 10);
    assert_eq!(out.variables["历史"][3]["role"], "assistant");
    assert!(!json!([host.snapshots, out]).to_string().contains(MOCK_KEY));
    let body = worker.join().unwrap();
    assert_eq!(body["max_completion_tokens"], 16);
    assert_eq!(body["messages"][2]["content"], "本月？");
}
#[test]
fn task_prompts_and_usage() {
    let (out, body) = invoke(
        "aitext",
        json!({"text":"你好","operation":"translate","targetlanguage":"英文","instructions":"保持语气","usecaseid":"demo"}),
        "hello",
    );
    assert_eq!(out["result"], "hello");
    assert_eq!(out["inputTokens"], 8);
    assert_eq!(out["cachedInputTokens"], 3);
    assert_eq!(out["outputTokens"], 2);
    assert_eq!(out["invocationId"], "call-42");
    assert_eq!(out["resolvedUseCaseId"], "text.general");
    assert_eq!(out["useCaseFallbackUsed"], true);
    assert!(body.get("temperature").is_none());
    let prompt = body["messages"][0]["content"].as_str().unwrap();
    assert!(prompt.contains("英文") && prompt.contains("保持语气"));
    let (_, body) = invoke(
        "aitext",
        json!({"text":"材料","operation":"custom","systemprompt":"自定义","instructions":"不应附加"}),
        "结果",
    );
    assert_eq!(body["messages"][0]["content"], "自定义");
}
#[test]
fn classify_maps_canonical_key_and_explicit_fallback() {
    let base =
        json!({"text":"新订单","categories":{"Order":"订单","Other":"其它"},"defaultkey":"other"});
    let (out, body) = invoke(
        "aiclassify",
        base.clone(),
        r#"{"key":"order","reason":"内容为下单"}"#,
    );
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["max_completion_tokens"], 512);
    assert_eq!(out["categoryKey"], "Order");
    assert_eq!(out["usedDefaultKey"], false);
    let (out, _) = invoke(
        "aiclassify",
        base,
        r#"{"key":"unknown","reason":"无法判断"}"#,
    );
    assert_eq!(out["categoryKey"], "Other");
    assert_eq!(out["usedDefaultKey"], true);
}
#[test]
fn extraction_validates_nested_data_and_rejects_truncated_results() {
    let p = json!({"text":"三项","jsonschema":{"type":"object","properties":{"明细":{"type":"array","items":{"type":"integer"}}},"required":["明细"]}});
    let (out, _) = invoke("aiextract", p.clone(), r#"{"明细":[1,2,3]}"#);
    assert_eq!(out["resultObject"]["明细"], json!([1, 2, 3]));
    for (value, reason) in [
        (r#"{"明细":["abc"]}"#, "stop"),
        ("{}", "stop"),
        ("not json", "stop"),
        (r#"{"明细":[1]}"#, "length"),
    ] {
        let mut response = reply(value);
        response["choices"][0]["finish_reason"] = reason.into();
        let (mut resources, worker) = local_server("200 OK", response);
        assert_eq!(
            resources
                .execute("aiextract", &args(p.clone()))
                .unwrap_err()
                .code,
            "STEP_FAILED"
        );
        worker.join().unwrap();
    }
}
#[test]
fn vision_uses_inline_png() {
    let image = quicker_engine::images::rgba_data_url(2, 2, vec![255; 16]).unwrap();
    let (out, body) = invoke(
        "aivision",
        json!({"image":image,"question":"颜色","contexttext":"左上角"}),
        "白色",
    );
    assert_eq!(out["result"], "白色");
    assert_eq!(out["resolvedUseCaseId"], "image.understanding");
    let parts = &body["messages"][0]["content"];
    assert!(parts[0]["text"].as_str().unwrap().contains("左上角"));
    assert!(
        parts[1]["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
}
#[test]
fn authorization_is_independent_of_action_and_cannot_be_overridden() {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        socket.local_addr().unwrap()
    );
    let mut res = Resources::default();
    let normal = args(json!({"prompt":"测试"}));
    assert_eq!(res.execute("ai", &normal).unwrap_err().code, "PERMISSION");
    res.ai = Some(AiConfig::new(&url, "toy", MOCK_KEY).unwrap());
    assert_eq!(res.execute("ai", &normal).unwrap_err().code, "PERMISSION");
    res.allow_origin(&url).unwrap();
    for input in [
        json!({"prompt":"测试","apiurlformat":"/other"}),
        json!({"prompt":"测试","apikey":"untrusted"}),
        json!({"prompt":"测试","model":"other"}),
        json!({"prompt":"测试","forceproxy":true}),
    ] {
        assert_eq!(
            res.execute("ai", &args(input)).unwrap_err().code,
            "PERMISSION"
        );
    }
    assert!(
        res.execute(
            "aitext",
            &args(json!({"text":"test","usecaseid":"unavailable","missingusecasebehavior":"Fail"}))
        )
        .is_err()
    );
    assert!(
        res.execute(
            "aivision",
            &args(json!({"image":"https://example.invalid/image","question":"?"}))
        )
        .is_err()
    );
    assert!(AiConfig::new("http://example.invalid/v1/chat/completions", "toy", "").is_err());
    assert!(AiConfig::new(&(url + "?key=x"), "toy", "").is_err());
    socket.set_nonblocking(true).unwrap();
    assert!(socket.accept().is_err());
}
#[test]
fn redirects_and_credential_echo_are_never_published() {
    for (status, data) in [
        ("307 Temporary Redirect\r\nLocation: /other", json!({})),
        ("401 Unauthorized", json!({"error":MOCK_KEY})),
        ("200 OK", reply(MOCK_KEY)),
    ] {
        let (mut res, worker) = local_server(status, data);
        let err = res
            .execute("ai", &args(json!({"prompt":"测试"})))
            .unwrap_err();
        assert!(!err.message.contains(MOCK_KEY));
        worker.join().unwrap();
    }
}
#[test]
fn cancellation_interrupts_wait_for_response() {
    let options = Options::default();
    let flag = options.cancel.clone();
    let mut res = Resources::for_run(&options);
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        socket.local_addr().unwrap()
    );
    res.allow_origin(&url).unwrap();
    res.ai = Some(AiConfig::new(&url, "toy", "").unwrap());
    let worker = thread::spawn(move || {
        let (_connection, _) = socket.accept().unwrap();
        flag.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(200));
    });
    let err = res
        .execute("ai", &args(json!({"prompt":"test"})))
        .unwrap_err();
    assert_eq!(err.code, "CANCELLED");
    worker.join().unwrap()
}

/// 鼓励把模型任务和本地表格操作作为同一条动作验收。只使用合成选区与回环服务。
#[test]
fn selected_meeting_text_to_checked_workbook() {
    let mut engine = Engine::new();
    engine
        .register(
            "meeting",
            Program::compile(include_str!(
                "../../../examples/actions/meeting-actions.json"
            ))
            .unwrap(),
        )
        .unwrap();
    engine.check("meeting", true).unwrap();
    for data in [
        json!({"任务列表":[{"任务":"原型评审","负责人":"小林","期限":"本周五"}]}),
        json!({"任务列表":[]}),
        json!({"任务列表":[{"任务":"缺失字段"}]}),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (mut resources, server) = local_server("200 OK", reply(&data.to_string()));
        resources.root = Some(dir.path().into());
        resources.writable = true;
        let mut host = TestHost {
            resources,
            ..Default::default()
        };
        let output = engine.run("meeting", &Options::default(), &mut host);
        let request = server.join().unwrap();
        assert!(request["messages"].to_string().contains("原型评审"));
        let path = dir.path().join("会议待办.xlsx");
        if data["任务列表"][0].get("负责人").is_some() {
            let r = output.unwrap();
            assert_eq!(r.outputs["首项"], data["任务列表"][0]);
            assert_eq!(r.outputs["条目数"], 1);
            assert_eq!(r.return_value, "会议待办.xlsx");
            assert!(path.is_file());
        } else if data["任务列表"].as_array().unwrap().is_empty() {
            assert_eq!(output.unwrap().outputs["条目数"], 0);
            assert!(!path.exists());
        } else {
            assert_eq!(output.unwrap_err().code, "STEP_FAILED");
            assert!(!path.exists());
        }
    }
}
