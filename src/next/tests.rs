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
