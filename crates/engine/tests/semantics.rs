//! 组合动作的行为回归，输入与输出事件只在进程内传递。
#![cfg(not(target_arch = "wasm32"))]
use quicker_engine::{
    Engine, Event, Host, MemoryHost, Options, Program, Report, Result, Value, Values,
    native::Resources,
};
use serde_json::json;
use std::time::{Duration, Instant};

fn run(program: Value, host: &mut dyn Host) -> Report {
    let mut engine = Engine::new();
    engine
        .register("test", Program::compile(&program.to_string()).unwrap())
        .unwrap();
    engine.check("test", host.native_files()).unwrap();
    let result = engine
        .run(
            "test",
            &Options {
                trace: true,
                ..Default::default()
            },
            host,
        )
        .unwrap();
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);
    result
}

#[test]
fn groups_and_aliases_respect_order_and_branch_conditions() {
    let report = run(
        json!({
            "variables":[{"key":"n","type":12},{"key":"item"},{"key":"message","isOutput":true},{"key":"ok","type":2}],
            "steps":[{"stepRunnerKey":"sys:group","ifSteps":[
                {"stepRunnerKey":"sys:comment","ifSteps":[{"stepRunnerKey":"sys:stop","inputParams":{"return":"wrong"}}]},
                {"stepRunnerKey":"sys:assign","inputParams":{"input":3},"outputParams":{"output":"n"}},
                {"stepRunnerKey":"sys:numcompare","inputParams":{"type":"<","param1":{"varKey":"n"},"param2":"10"},"outputParams":{"value":"ok"}},
                {"stepRunnerKey":"if-only","inputParams":{"condition":{"varKey":"ok"}},"ifSteps":[
                    {"stepRunnerKey":"loop","inputParams":{"input":["A","b","B"]},"outputParams":{"item":"item"},"ifSteps":[
                        {"stepRunnerKey":"sys:strcompare","inputParams":{"type":"=","case":true,"param1":{"varKey":"item"},"param2":"b"},"outputParams":{"value":"ok"}},
                        {"stepRunnerKey":"sys:simpleif","inputParams":{"condition":{"varKey":"ok"}},"ifSteps":[
                            {"stepRunnerKey":"sys:assign","inputParams":{"input":"$$值 {message}{n}{item}"},"outputParams":{"output":"message"}}
                        ]}
                    ]}
                ]},
                {"stepRunnerKey":"sys:strcompare","inputParams":{"type":"endsWith","case":false,"param1":{"varKey":"message"},"param2":"B"},"outputParams":{"value":"ok"}},
                {"stepRunnerKey":"if","inputParams":{"condition":{"varKey":"ok"}},"ifSteps":[
                    {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"message"}}}
                ]}
            ]},{"stepRunnerKey":"sys:stop","inputParams":{"return":"unexpected"}}]
        }),
        &mut MemoryHost::default(),
    );
    assert_eq!(report.outputs["message"], "值 3b");
    assert_eq!(report.return_value, "值 3b");
    assert!(report.events.is_empty());
    assert_eq!(
        report
            .trace
            .iter()
            .filter(|s| s.runner == "sys:simpleif")
            .count(),
        4
    );
    assert_eq!(
        report
            .trace
            .iter()
            .filter(|s| s.runner == "sys:each")
            .count(),
        1
    );
}

#[test]
fn text_pipeline_normalizes_unicode_and_escapes() {
    let mut host = MemoryHost {
        clipboard: Some("  标题=上海\r\n\r\n标题=杭州  ".into()),
        selection: None,
    };
    let report = run(
        json!({
            "variables":[{"key":"raw"},{"key":"items","type":4},{"key":"message","isOutput":true},{"key":"emoji"}],
            "steps":[
                {"stepRunnerKey":"sys:getclipboardtext","inputParams":{"trim":true},"outputParams":{"output":"raw"}},
                {"stepRunnerKey":"sys:strreplace","inputParams":{"input":{"varKey":"raw"},"old":"标题=([^\\r\\n]+)","new":"[$1]","useRegex":true},"outputParams":{"output":"raw"}},
                {"stepRunnerKey":"sys:splitstring","inputParams":{"data":{"varKey":"raw"},"separator":"\\r\\n","escapeSeparator":true,"removeEmpty":true},"outputParams":{"output":"items"}},
                {"stepRunnerKey":"sys:joinlist","inputParams":{"list":{"varKey":"items"},"separator":" / "},"outputParams":{"output":"message"}},
                {"stepRunnerKey":"sys:stringprocess","inputParams":{"data":"A😀Z","method":"substring","start":1,"length":2},"outputParams":{"output":"emoji"}},
                {"stepRunnerKey":"sys:formatstring","inputParams":{"formatString":"{1} {0} · {1}","p0":{"varKey":"message"},"p1":{"varKey":"emoji"}},"outputParams":{"output":"message"}},
                {"stepRunnerKey":"sys:writeclipboard","inputParams":{"type":"text","text":{"varKey":"message"}}}
            ]
        }),
        &mut host,
    );
    assert_eq!(report.variables["items"], json!(["[上海]", "[杭州]"]));
    assert_eq!(report.outputs["message"], "😀 [上海] / [杭州] · 😀");
    assert_eq!(host.clipboard.as_deref(), Some("😀 [上海] / [杭州] · 😀"));
    assert_eq!(
        report.events,
        vec![Event::Clipboard {
            text: "😀 [上海] / [杭州] · 😀".into()
        }]
    );
}

#[test]
fn dictionary_preserves_types_and_query_encoding() {
    let report = run(
        json!({
            "variables":[{"key":"dict","type":10},{"key":"count","type":99},{"key":"q"},{"key":"again","type":"Dict"}],
            "steps":[
                {"stepRunnerKey":"sys:dictoperations","inputParams":{"type":"setOriginValue","dict":{"varKey":"dict"},"key":"Count","value":42}},
                {"stepRunnerKey":"sys:dictoperations","inputParams":{"type":"get","dict":{"varKey":"dict"},"key":"count","ignoreCase":true},"outputParams":{"value":"count"}},
                {"stepRunnerKey":"sys:dictoperations","inputParams":{"type":"set","dict":{"varKey":"dict"},"key":"city","value":"北京 A&B"}},
                {"stepRunnerKey":"sys:dictoperations","inputParams":{"type":"dictToQueryString","dict":{"varKey":"dict"}},"outputParams":{"value":"q"}},
                {"stepRunnerKey":"sys:dictoperations","inputParams":{"type":"queryStringToDict","queryString":{"varKey":"q"}},"outputParams":{"value":"again"}},
                {"stepRunnerKey":"sys:dictoperations","inputParams":{"type":"remove","key":"Count","dict":{"varKey":"dict"}}}
            ]
        }),
        &mut MemoryHost::default(),
    );
    assert_eq!(report.variables["count"], 42);
    assert_eq!(
        report.variables["q"],
        "Count=42&city=%E5%8C%97%E4%BA%AC+A%26B"
    );
    assert_eq!(
        report.variables["again"],
        json!({"Count":"42","city":"北京 A&B"})
    );
    assert_eq!(report.variables["dict"], json!({"city":"北京 A&B"}));
}

#[derive(Default)]
struct Sink {
    events: Vec<Event>,
    polls: u32,
}
impl Host for Sink {
    fn emit(&mut self, e: &Event) -> Result<()> {
        self.events.push(e.clone());
        Ok(())
    }
    fn clipboard_sequence(&mut self) -> Result<u32> {
        self.polls += 1;
        Ok(if self.polls < 3 { 17 } else { 18 })
    }
}
#[test]
fn event_payloads_and_delivery_order_are_preserved() {
    let mut sink = Sink::default();
    let report = run(
        json!({
            "variables":[{"key":"name","defaultValue":"样例"}],
            "steps":[
                {"stepRunnerKey":"sys:outputtext","inputParams":{"content":"$$正文 {name}","appendReturn":true,"method":"paste"}},
                {"stepRunnerKey":"sys:sendkeys","inputParams":{"keys":"Ctrl+Shift+F"}},
                {"stepRunnerKey":"sys:notify","inputParams":{"title":"提示","msg":"$$已完成 {name}","type":"Warning"}},
                {"stepRunnerKey":"sys:log","inputParams":{"message":"$$检查 {name}"}},
                {"stepRunnerKey":"sys:openurl","inputParams":{"url":"https://example.invalid/sample#part"}}
            ]
        }),
        &mut sink,
    );
    let expected = vec![
        Event::Text {
            text: "正文 样例\n".into(),
            method: "paste".into(),
        },
        Event::SendKeys {
            keys: "Ctrl+Shift+F".into(),
        },
        Event::Notify {
            title: "提示".into(),
            message: "已完成 样例".into(),
            level: "Warning".into(),
        },
        Event::Log {
            message: "检查 样例".into(),
        },
        Event::OpenUrl {
            url: "https://example.invalid/sample#part".into(),
        },
    ];
    assert_eq!(sink.events, expected);
    assert_eq!(report.events, expected);
}

#[test]
fn delay_and_clipboard_sequence_gate_following_steps() {
    let mut sink = Sink::default();
    let start = Instant::now();
    let report = run(
        json!({
            "variables":[{"key":"changed","type":2}],
            "steps":[
                {"stepRunnerKey":"sys:delay","inputParams":{"delayMs":25}},
                {"stepRunnerKey":"sys:waitclipboardchange","inputParams":{"maxWaitSeconds":1},"outputParams":{"isSuccess":"changed"}},
                {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"changed"}}}
            ]
        }),
        &mut sink,
    );
    assert_eq!(sink.polls, 3);
    assert!(start.elapsed() >= Duration::from_millis(65));
    assert_eq!(report.return_value, true);
}

#[test]
fn action_and_global_state_are_isolated_and_resettable() {
    let mut engine = Engine::new();
    let mut host = MemoryHost::default();
    for name in ["alpha", "beta"] {
        let main = json!({"id":name,"variables":[{"key":"local","type":99},{"key":"shared","type":99},{"key":"found","type":2}],
        "steps":[
            {"stepRunnerKey":"sys:if","inputParams":{"condition":"$={quicker_in_param} == \"set\""},"ifSteps":[
                {"stepRunnerKey":"sys:statestorage","inputParams":{"type":"saveActionState","key":"k","value":123}},
                {"stepRunnerKey":"sys:statestorage","inputParams":{"type":"saveGlobalState","key":"k","value":"共享"}}
            ]},
            {"stepRunnerKey":"sys:if","inputParams":{"condition":"$={quicker_in_param} == \"clear\""},"ifSteps":[
                {"stepRunnerKey":"sys:statestorage","inputParams":{"type":"saveActionState","key":"k","value":"*NULL*"}}
            ]},
            {"stepRunnerKey":"sys:statestorage","inputParams":{"type":"readActionState","key":"k","defaultValue":"missing"},"outputParams":{"value":"local","isSuccess":"found"}},
            {"stepRunnerKey":"sys:statestorage","inputParams":{"type":"readGlobalState","key":"k"},"outputParams":{"value":"shared"}}
        ]});
        engine
            .register(name, Program::compile(&main.to_string()).unwrap())
            .unwrap();
    }
    let mut invoke = |name: &str, command: &str| {
        engine
            .run(
                name,
                &Options {
                    param: command.into(),
                    ..Default::default()
                },
                &mut host,
            )
            .unwrap()
            .variables
    };
    let saved = invoke("alpha", "set");
    assert_eq!(saved["local"], 123);
    assert_eq!(saved["found"], true);
    let other = invoke("beta", "");
    assert_eq!(other["shared"], "共享");
    assert_eq!(other["local"], "missing");
    assert_eq!(other["found"], false);
    assert_eq!(invoke("alpha", "")["local"], 123);
    assert_eq!(invoke("alpha", "clear")["local"], "missing");
    assert_eq!(invoke("alpha", "")["found"], false);
}

struct Local(Resources);
impl Host for Local {
    fn native_files(&self) -> bool {
        true
    }
    fn emit(&mut self, _: &Event) -> Result<()> {
        panic!("不得产生系统事件")
    }
    fn desktop(&mut self, op: &str, inputs: &Values) -> Result<Values> {
        assert!(matches!(
            op,
            "dependencycheck"
                | "createqrcode"
                | "readqrcode"
                | "imgprocess"
                | "writeimagefile"
                | "readfile"
                | "imageinfo"
        ));
        self.0.execute(op, inputs)
    }
}
#[test]
fn authorized_local_dependency_and_image_roundtrip() {
    let workspace = tempfile::tempdir().unwrap();
    let package = workspace.path().join("tools").join("v1");
    std::fs::create_dir_all(&package).unwrap();
    let mut host = Local(Resources::default());
    host.0.root = Some(workspace.path().to_owned());
    host.0.writable = true;
    let report = run(
        json!({
            "variables":[{"key":"dir"},{"key":"img","type":3},{"key":"copy","type":"Image"},{"key":"code"},{"key":"format"}],
            "steps":[
                {"stepRunnerKey":"sys:dependencycheck","inputParams":{"packageName":"tools","packageVersion":"v1"},"outputParams":{"packagePath":"dir"}},
                {"stepRunnerKey":"sys:createqrcode","inputParams":{"code":"自建样例"},"outputParams":{"img":"img"}},
                {"stepRunnerKey":"sys:imgprocess","inputParams":{"type":"Rotate","rotation":1,"img":{"varKey":"img"}},"outputParams":{"result":"img"}},
                {"stepRunnerKey":"sys:writeimagefile","inputParams":{"content":{"varKey":"img"},"filePath":"generated.png"}},
                {"stepRunnerKey":"sys:readfile","inputParams":{"path":"generated.png","type":"image"},"outputParams":{"image":"copy"}},
                {"stepRunnerKey":"sys:imageinfo","inputParams":{"bmpVar":{"varKey":"copy"}},"outputParams":{"fileTypeFromData":"format"}},
                {"stepRunnerKey":"sys:readqrcode","inputParams":{"img":{"varKey":"copy"}},"outputParams":{"code":"code"}}
            ]
        }),
        &mut host,
    );
    assert_eq!(report.variables["dir"], package.to_string_lossy().as_ref());
    assert_eq!(report.variables["format"], "PNG");
    assert_eq!(report.variables["code"], "自建样例");
    assert_eq!(report.variables["img"], report.variables["copy"]);
    let bytes = std::fs::read(workspace.path().join("generated.png")).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
}
