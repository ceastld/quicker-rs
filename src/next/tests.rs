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
    Snapshot{items,skipped:0,session:None,scope:"account".into(),synced_at:"time".into(),origin:LOCAL.into(),scenes:serde_json::from_value(json!([
        {"exe":"common","name":"通用","groups":[],"entries":[{"actionId":"b"},{"actionId":"a"}]},
        {"exe":"test.exe","name":"测试","groups":[{"id":"g","name":"书签"}],"entries":[{"actionId":"b"},{"actionId":"C","groupId":"g","isPinned":true}]}
    ])).unwrap()}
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
fn static_composites_require_a_complete_translation() {
    let mut data = sample();
    let raw = json!({"operationType":"xAction","operationPayload":{"steps":[
        {"stepRunnerKey":"sys:subprogram","inputParams":{"subProgram":{"value":"%%PROG"}}}
    ]}})
    .to_string();
    data.items[0].content = raw.clone();
    let run = |data: &Snapshot| Library::compile(data).actions[0].action.clone();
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
    assert_eq!(run(&data).unwrap().value, "静态文本");
    assert_eq!(data.source("a"), Some(raw.as_str()));
    data.items.last_mut().unwrap().content = json!({"steps":[step,step]}).to_string();
    assert!(run(&data).is_none());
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
        token: token.into(),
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
    let again = pull(&path, login(""), Some(&cached), |_, _| {}).unwrap();
    assert_eq!(again.items.len(), data.items.len());
    forget(&path, Some(&again)).unwrap();
    assert!(!path.exists());
}
