use super::*;
use crate::config::{Config, DEFAULT, Kind, Store};
use serde_json::json;
use std::fs;

fn sample() -> Snapshot {
    let mut items = vec![];
    for (id, action) in [
        (
            "a",
            json!({"OperationType":"Input.SendText","OperationPayload":"{\"Text\":\"hello\"}"}),
        ),
        (
            "b",
            json!({"operationType":"Input.HotKey","operationPayload":{"data":"2|83"}}),
        ),
        (
            "c",
            json!({"operationType":"Basic.Open.Url","operationPayload":{"url":"https://example.invalid/"}}),
        ),
        (
            "d",
            json!({"operationType":"Quicker.LinkAction","operationPayload":{"data":"B"}}),
        ),
        (
            "e",
            json!({"operationType":"Quicker.LinkAction","operationPayload":{"data":"e"}}),
        ),
        (
            "f",
            json!({"operationType":"basic.run.program","operationPayload":{"path":"test.exe","arguments":"--version"}}),
        ),
    ] {
        items.push(Document {
            meta: Meta {
                kind: 1,
                id: id.into(),
                key: format!("1:{id}"),
                title: id.into(),
                etag: "v1".into(),
            },
            content: action.to_string(),
        });
    }
    let scenes=serde_json::from_value(json!([
        {"exe":"common","name":"通用","groups":[],"entries":[{"actionId":"b"},{"actionId":"a"}]},
        {"exe":"test.exe","name":"测试","groups":[{"id":"g","name":"书签"}],"entries":[{"actionId":"b"},{"actionId":"C","groupId":"g","isPinned":true}]}
    ])).unwrap();
    Snapshot {
        items,
        skipped: 0,
        session: None,
        transient: None,
        user: None,
        scope: "account".into(),
        synced_at: "time".into(),
        origin: LOCAL.into(),
        scenes,
    }
}

#[test]
fn projects_scope_pin_group_and_global_order() {
    let lib = Library::compile(&sample());
    assert_eq!(lib.current("TEST.EXE"), [2, 1, 0]);
    assert_eq!(lib.current("other.exe"), [1, 0]);
    assert_eq!(lib.actions[2].context, "测试 · 书签");
    assert_eq!(lib.actions[0].action.as_ref().unwrap().value, "hello");
    assert_eq!(lib.actions[1].action.as_ref().unwrap().value, "Ctrl+S");
    assert_eq!(lib.actions[2].action.as_ref().unwrap().kind, Kind::Open);
    assert_eq!(lib.actions[3].action.as_ref().unwrap().value, "Ctrl+S");
    assert!(lib.actions[4].action.is_none());
    assert!(lib.actions[5].action.is_none());
}

#[test]
fn panel_sections_keep_next_group_order_color_and_account_scope() {
    let mut snap = sample();
    snap.scenes = serde_json::from_value(json!([
        {"exe":"common","name":"通用","groups":[],"entries":[{"actionId":"a"}]},
        {"exe":"test","name":"测试","groups":[
            {"id":"g","name":"收集","markerColor":"#3C8fAB"},{"id":"h","name":"工具"},
            {"id":"empty","name":"空页"}],
        "entries":[{"actionId":"b","groupId":"h"},{"actionId":"a","groupId":"g"},
            {"actionId":"C","groupId":"g","isPinned":true},{"actionId":"d","groupId":"lost"}]}
    ]))
    .unwrap();
    let lib = Library::compile(&snap);
    let pages = lib.sections("TEST.EXE");
    assert_eq!(
        pages.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["收集", "工具", "测试 · 其他", "通用"]
    );
    assert_eq!(pages[0].keys, ["next:account:c", "next:account:a"]);
    assert_eq!(pages[0].color, Some(0x3c8fab));
    assert_eq!(pages[2].keys, ["next:account:d"]);
    assert_eq!(lib.sections("another.exe").len(), 1);
    assert_eq!(lib.current("test.exe"), [2, 1, 0, 3]);
}

#[test]
fn multi_step_execution_uses_the_shared_library() {
    let mut data = sample();
    let raw = json!({"operationType":"xAction","operationPayload":{"steps":[
        {"stepRunnerKey":"sys:subprogram","inputParams":{"subProgram":{"value":"%%PROG"}}}
    ]}})
    .to_string();
    data.items[0].content = raw.clone();
    let run = |data: &Snapshot| {
        let library = Library::compile(data);
        let id = library.actions[0].flow.as_deref()?;
        let report = library
            .engine
            .run(
                id,
                &Default::default(),
                &mut quicker_engine::MemoryHost::default(),
            )
            .unwrap();
        Some(report.events)
    };
    assert!(run(&data).is_none());
    let step =
        json!({"stepRunnerKey":"sys:outputtext","inputParams":{"content":{"value":"静态文本"}}});
    data.items.push(Document {
        meta: Meta {
            kind: 2,
            id: "prog".into(),
            title: "test".into(),
            key: "2:prog".into(),
            etag: "v1".into(),
        },
        content: json!({"steps":[step]}).to_string(),
    });
    assert!(
        matches!(&run(&data).unwrap()[0],quicker_engine::Event::Text{text,..} if text=="静态文本")
    );
    assert_eq!(data.source("a"), Some(raw.as_str()));
    data.items.last_mut().unwrap().content = json!({"steps":[step,step]}).to_string();
    assert_eq!(run(&data).unwrap().len(), 2);
    data.items.last_mut().unwrap().content=json!({"steps":[{"stepRunnerKey":"sys:outputtext","inputParams":{"content":{"varKey":"x","value":"fallback"}}}]}).to_string();
    assert!(run(&data).is_none());
}

#[test]
fn rejects_ambiguous_origins() {
    for origin in [
        "http://quicker.alinko.cc",
        "https://quicker.alinko.cc.bad.invalid",
        "http://127.0.0.1:5088/foo",
        "http://127.0.0.1@bad.invalid",
        "http://127.0.0.1:5088?x",
    ] {
        assert!(validate_origin(origin).is_err());
    }
    assert_eq!(validate_origin(LOCAL).unwrap(), LOCAL);
    assert_eq!(validate_origin(WEB).unwrap(), WEB);
}

#[test]
fn protects_local_cache_and_rejects_tampering() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("next.bin");
    let mut data = sample();
    data.session = Some(Credentials {
        cookie: "fake-test-secret".into(),
        tag: "test".into(),
    });
    cache::save(&path, &data).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("fake-test-secret"));
    let cached = load(&path).unwrap().unwrap();
    assert!(cached.connected());
    assert_eq!(cached.items[0].content, data.items[0].content);
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    assert!(load(&path).is_err());
    clear(&path).unwrap();
    assert!(load(&path).unwrap().is_none());
}

#[test]
fn binding_is_scoped_and_reversible() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(dir.path().join("actions.json"));
    store.reload().unwrap();
    let mut data = sample();
    let key = Library::compile(&data).actions[1].key.clone();
    let a = store.config.actions[0].clone();
    store.bind(key.clone(), Some(a.clone())).unwrap();
    data.items[1].meta.title = "改名".into();
    store.reload().unwrap();
    assert_eq!(
        store.config.bindings[&Library::compile(&data).actions[1].key],
        a
    );
    data.scope = "other".into();
    assert!(
        !store
            .config
            .bindings
            .contains_key(&Library::compile(&data).actions[1].key)
    );
    store.bind(key, None).unwrap();
    assert_eq!(store.config, Config::parse(DEFAULT).unwrap());
}

#[test]
#[ignore = "在 Quicker Next 仓库执行 npm run demo 后运行"]
fn next_demo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("next.bin");
    let login = |token: &str| Login {
        origin: "http://127.0.0.1:5098".into(),
        auth: Auth::Token(token.to_owned().into()),
        remember: true,
    };
    let data = pull(&path, login("one-shot"), None, |_, _| {}).unwrap();
    assert!(data.items.iter().any(|d| d.meta.kind == 2));
    let library = Library::compile(&data);
    assert!(
        library
            .actions
            .iter()
            .any(|a| a.action.as_ref().is_some_and(|a| a.kind == Kind::Text))
    );
    let before = fs::read(&path).unwrap();
    assert!(pull(&path, login("invalid"), Some(&data), |_, _| {}).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    let cached = load(&path).unwrap().unwrap();
    let again = pull(&path, Login::refresh(&cached), Some(&cached), |_, _| {}).unwrap();
    assert_eq!(again.items.len(), data.items.len());
    forget(&path, Some(&again)).unwrap();
    assert!(!path.exists());
}

#[test]
fn old_snapshot_and_temporary_session() {
    let mut snapshot = sample();
    snapshot.transient = Some(Credentials {
        cookie: "temporary-cookie".into(),
        tag: "temporary-tag".into(),
    });
    assert!(snapshot.connected());
    assert!(!snapshot.remembered());
    let raw = serde_json::to_string(&snapshot).unwrap();
    assert!(!raw.contains("temporary-cookie"));
    assert!(!raw.contains("temporary-tag"));
    assert!(!raw.contains("\"user\""));
    let reloaded: Snapshot = serde_json::from_str(&raw).unwrap();
    assert!(!reloaded.connected());
    assert!(reloaded.user.is_none());
    assert_eq!(reloaded.items.len(), snapshot.items.len());
}

#[test]
#[ignore = "只对本机 Quicker Next 内存模拟服务运行"]
fn next_password_demo() {
    // 以下为 Next 的虚构测试账号，仅用于本机模拟服务。
    let login = |password: &str, remember| Login {
        origin: "http://127.0.0.1:5098".into(),
        auth: Auth::Password {
            username: "demo@example.invalid".into(),
            password: password.to_owned().into(),
        },
        remember,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("next.bin");
    let live = pull(&path, login("test-password", false), None, |_, _| {}).unwrap();
    assert!(live.connected());
    assert!(!live.remembered());
    assert_eq!(live.user.as_ref().unwrap().name, "模拟账号");
    assert!(!load(&path).unwrap().unwrap().connected());
    let fresh = pull(&path, Login::refresh(&live), Some(&live), |_, _| {}).unwrap();
    assert!(fresh.connected());
    let saved = pull(&path, login("test-password", true), Some(&fresh), |_, _| {}).unwrap();
    assert!(saved.remembered());
    assert!(
        !serde_json::to_string(&saved)
            .unwrap()
            .contains("test-password")
    );
    assert!(matches!(
        pull(&path, Login::refresh(&live), Some(&live), |_, _| {}),
        Err(Failure::Expired)
    ));
    let prior = fs::read(&path).unwrap();
    assert!(pull(&path, login("wrong", true), Some(&saved), |_, _| {}).is_err());
    assert_eq!(fs::read(&path).unwrap(), prior);
    let restarted = load(&path).unwrap().unwrap();
    let result = pull(
        &path,
        Login::refresh(&restarted),
        Some(&restarted),
        |_, _| {},
    )
    .unwrap();
    http::disconnect(&result);
    assert!(matches!(
        pull(&path, Login::refresh(&result), Some(&result), |_, _| {}),
        Err(Failure::Expired)
    ));
    let offline = load(&path).unwrap().unwrap();
    assert!(!offline.connected());
    assert_eq!(offline.items.len(), result.items.len());
    forget(&path, Some(&offline)).unwrap();
    assert!(!path.exists());
}

#[test]
fn corrupt_action_state_does_not_keep_a_session_alive() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("next.bin");
    let mut snapshot = sample();
    snapshot.expire();
    cache::save(&path, &snapshot).unwrap();
    crate::state_store::clear_next_in(dir.path(), &snapshot.scope).unwrap();
    let file = fs::read_dir(dir.path().join("state-v1"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|s| s == "bin"))
        .unwrap();
    fs::write(file, b"bad-state").unwrap();
    let feedback = forget(&path, Some(&snapshot)).unwrap();
    assert!(!path.exists());
    assert!(feedback.contains("状态未清除"));
}

#[test]
fn nested_next_actions_keep_text_literal_and_resolve_ordinary_actions_before_preflight() {
    use quicker_engine::{Event, MemoryHost, Options};
    let mut data = sample();
    data.items[1].content=json!({"operationType":"Input.SendText","operationPayload":{"text":"$=not_a_function({data})"}}).to_string();
    data.items[3].content =
        json!({"operationType":"Input.SendKeys","operationPayload":{"keys":"^(ab){ENTER 2}"}})
            .to_string();
    let calls=["b","c","d"].map(|id|json!({"stepRunnerKey":"sys:runaction","inputParams":{"type":"StartAction","actionId":id,"wait":true}}));
    data.items[0].content =
        json!({"operationType":"xAction","operationPayload":{"steps":calls}}).to_string();
    let lib = Library::compile(&data);
    assert_eq!(
        lib.actions[0].flow.as_deref(),
        Some("a"),
        "{}",
        lib.actions[0].operation
    );
    let result = lib
        .engine
        .run("a", &Options::default(), &mut MemoryHost::default())
        .unwrap();
    assert!(
        matches!(&result.events[..],[Event::Text{text,..}, Event::OpenUrl{url},Event::SendKeys{keys}] if text=="$=not_a_function({data})"&&url=="https://example.invalid/"&&keys=="^(ab){ENTER 2}")
    );
    assert_eq!(result.steps, 6);
    assert!(lib.actions[4].flow.is_none());
}

#[test]
fn ordinary_input_runs_only_literal_data_with_delays_and_key_options() {
    use quicker_engine::{Event, Host, Options, Trace, Values};
    #[derive(Default)]
    struct Capture(Vec<(String, Values)>);
    impl Host for Capture {
        fn emit(&mut self, _: &Event) -> quicker_engine::Result<()> {
            Ok(())
        }
        fn desktop(&mut self, op: &str, _: &Values) -> quicker_engine::Result<Values> {
            assert_eq!(op, "keyinput");
            Ok(Values::new())
        }
        fn after_step(
            &mut self,
            t: &Trace,
            p: &Values,
            _: &Values,
            _: Option<&quicker_engine::Error>,
        ) {
            self.0.push((t.runner.clone(), p.clone()));
        }
    }
    let mut data = sample();
    let keyboard = json!({"OperationType":"Input.KeyInput","OperationPayload":{
        "ctrlKeys":[17,16],"keys":[75,76],"repeat":2,"interval":4,"holdMs":3
    }});
    let wait = json!({"operationType":"Input.WaitTime","operationPayload":{"delayMs":3}});
    let steps = json!({"baseDelay":2,"Steps":[
        {"OperationType":"Input.SendText","OperationPayload":{"PayloadType":"Input.SendText","Content":"$=fake({x})","Method":"input","AppendReturn":true},"DelayMs":1},
        {"enabled":false,"OperationType":"Script.CSharp","delayMs":999},
        keyboard,wait,
        {"operationType":"Input.HotKey","operationPayload":{"data":"2|65"}},
        {"operationType":"Input.SendKeys","operationPayload":{"data":"^v"}},
        {"operationType":"Input.SendText","operationPayload":{"method":"paste","text":"{literal}"}}
    ]});
    data.items[1].content =
        json!({"OperationType":"Input.MultiStep","OperationPayload":steps.to_string()}).to_string();
    data.items[2].content = keyboard.to_string();
    data.items[5].content = wait.to_string();
    let lib = Library::compile(&data);
    for (i, id) in [(1, "b"), (2, "c"), (3, "b"), (5, "f")] {
        assert_eq!(
            lib.actions[i].flow.as_deref(),
            Some(id),
            "{}",
            lib.actions[i].operation
        );
    }
    let mut host = Capture::default();
    let result = lib
        .engine
        .run(
            "b",
            &Options {
                trace: true,
                ..Default::default()
            },
            &mut host,
        )
        .unwrap();
    assert!(
        matches!(&result.events[..],[Event::Text{text,method},Event::Text{text:end,method:last}] if text=="$=fake({x})"&&method=="input"&&end=="{literal}"&&last=="paste")
    );
    let keys: Vec<_> = host
        .0
        .iter()
        .filter(|(op, _)| op == "sys:keyinput")
        .map(|(_, p)| p)
        .collect();
    assert_eq!(keys.len(), 4);
    assert_eq!(keys[0]["keys"], "Enter");
    assert_eq!(keys[1]["keys"], json!({"CtrlKeys":[17,16],"Keys":[75,76]}));
    assert_eq!(keys[1]["repeat"], 2);
    assert_eq!(keys[1]["holdms"], 3);
    assert_eq!(keys[1]["interval"], 4);
    assert_eq!(keys[2]["keys"], "Ctrl+A");
    assert_eq!(keys[3]["keys"], "Ctrl+v");
    let delays: Vec<_> = host
        .0
        .iter()
        .filter(|(op, _)| op == "sys:delay")
        .map(|(_, p)| p["delayms"].as_i64().unwrap())
        .collect();
    assert_eq!(delays, [1, 2, 2, 3, 2, 2, 2]);
}

#[test]
fn ordinary_input_rejects_whole_unsafe_or_invalid_sequence_before_execution() {
    use quicker_engine::{Program, Values};
    for disallowed in [
        "run",
        "jsscript",
        "shelloperation",
        "inputscript",
        "sendkeys",
        "runaction",
    ] {
        assert!(Program::literal_inputs("test", vec![(disallowed, Values::new())]).is_err());
    }
    let mut data = sample();
    data.items[0].content=json!({"operationType":"xAction","operationPayload":{"steps":[
        {"stepRunnerKey":"sys:runaction","inputParams":{"type":"StartAction","actionId":"b","wait":true}}
    ]}}).to_string();
    for (kind, payload) in [
        ("Script.CSharp", json!({})),
        ("Basic.Run.Program", json!({"path":"example.exe"})),
        ("Input.SendKeys", json!({"keys":"^v\ninput:test"})),
        ("Input.SendText", json!({"content":"FILE:example.txt"})),
        ("Input.SendText", json!({"content":"{selection}"})),
        ("Input.KeyInput", json!({"keys":[1]})),
        ("Input.KeyInput", json!({"keys":[65],"repeat":1001})),
        ("Input.KeyInput", json!({"keys":[65],"ctrlKeys":[65]})),
        ("Input.WaitTime", json!({"delayMs":-1})),
        (
            "Input.WaitTime",
            json!({"delayMs":1,"payloadType":"Script.CSharp"}),
        ),
    ] {
        data.items[1].content =
            json!({"operationType":"Input.MultiStep","operationPayload":{"steps":[
                {"operationType":"Input.SendText","operationPayload":{"content":"first"}},
                {"operationType":kind,"operationPayload":payload}
            ]}})
            .to_string();
        let lib = Library::compile(&data);
        assert!(
            lib.actions[0].flow.is_none()
                && lib.actions[1].flow.is_none()
                && lib.actions[3].flow.is_none(),
            "{kind}"
        );
        assert!(lib.engine.check("b", true).is_err());
    }
    data.items[1].content = json!({
        "operationType":"Input.MultiStep",
        "operationPayload":{"steps":[]},
        "itemData":{"steps":[{"stepRunnerKey":"sys:comment"}]}
    })
    .to_string();
    assert!(Library::compile(&data).engine.check("b", true).is_err());
}
