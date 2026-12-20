use quicker_engine::{Engine, Error, Event, Host, Options, Program, Report, Result, Values};
use serde_json::{Value, json};
use std::{process::Command, sync::atomic::Ordering, time::Duration};
#[derive(Default)]
struct JsHost;
impl Host for JsHost {
    fn emit(&mut self, _: &Event) -> Result<()> {
        Ok(())
    }
    fn desktop(&mut self, k: &str, _: &Values) -> Result<Values> {
        if k == "jsscript" {
            Ok(Values::new())
        } else {
            Err(Error::step("仅测试 JavaScript"))
        }
    }
}
fn action(s: &str, stop: bool) -> Value {
    json!({
        "variables":[{"key":"who","type":0,"defaultValue":"测试"},{"key":"rows","type":4},{"key":"data","type":10},
            {"key":"n","type":12,"defaultValue":17},{"key":"code","type":12},{"key":"ok","type":2}],
        "steps":[{"stepRunnerKey":"sys:jsscript","inputParams":{"script":s,"stopIfFail":stop},
            "outputParams":{"return":"code","isSuccess":"ok"}}]
    })
}
fn run(action: Value, opts: &Options) -> Result<Report> {
    let mut e = Engine::new();
    e.register("js", Program::compile(&action.to_string())?)?;
    e.run("js", opts, &mut JsHost)
}
#[test]
fn javascript_exec_bridges_variables_without_exposing_system_apis() {
    let opts = Options {
        param: "{中文}';throw Error('not code')".into(),
        ..Default::default()
    };
    let answer=run(action(r#"
        function exec(){
            if(typeof process!='undefined'||typeof fetch!='undefined'||typeof require!='undefined'||typeof std!='undefined') return 9;
            quickerSetVar('who',quickerGetVar('who')+' - '+quickerGetVar('quicker_in_param'));
            quickerSetVar('rows', ['A',2]);
            quickerSetVar('data',{a:{n:9}});
            log('done'); alert('完成'); return 0;
        }
    "#,true),&opts).unwrap();
    assert_eq!(answer.variables["who"], format!("测试 - {}", opts.param));
    assert_eq!(answer.variables["code"], 0);
    assert_eq!(answer.variables["ok"], true);
    assert_eq!(answer.variables["rows"], json!(["A", "2"]));
    assert_eq!(answer.variables["data"], json!({"a":{"n":9}}));
    assert!(matches!(
        &answer.events[..],
        [Event::Log { .. }, Event::Notify { .. }]
    ));
}
#[test]
fn javascript_runtime_is_fresh_and_rejects_clr_and_failed_writes() {
    let o = Options::default();
    let mut v = action("function exec(){quickerSetVar('n',8);return 4}", false);
    let r = run(v.clone(), &o).unwrap();
    assert_eq!(r.variables["n"], 17);
    assert_eq!(r.variables["code"], 4);
    assert_eq!(r.variables["ok"], false);
    v["steps"][0]["inputParams"]["allClr"] = true.into();
    assert_eq!(run(v, &o).unwrap_err().code, "PERMISSION");
    for js in [
        "function exec(){quickerSetVar('bad',2)}",
        "function exec(){quickerSetVar('who','changed');quickerSetVar('n','bad')}",
        "function exec(){return 'x'}",
        "const x=5",
    ] {
        let r = run(action(js, false), &o).unwrap();
        assert_eq!(r.warnings.len(), 1);
        assert_eq!(r.variables["who"], "测试");
        assert_eq!(r.variables["n"], 17);
    }
    let r = run(action("function exec(){globalThis.once=42}", true), &o).unwrap();
    assert_eq!(r.variables["ok"], true);
    assert!(
        run(
            action(
                "function exec(){if(typeof once!='undefined')return 3}",
                true
            ),
            &o
        )
        .is_ok()
    );
}
#[test]
fn javascript_honors_timeouts_and_running_cancellation() {
    let action = action("function exec(){for(;;){}}", false);
    let opts = Options {
        timeout: Duration::from_millis(35),
        ..Default::default()
    };
    assert_eq!(run(action.clone(), &opts).unwrap_err().code, "TIMEOUT");
    let opts = Options::default();
    let stop = opts.cancel.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(25));
        stop.store(true, Ordering::Relaxed);
    });
    let err = run(action, &opts).unwrap_err();
    t.join().unwrap();
    assert_eq!(err.code, "CANCELLED");
}
#[test]
fn cli_requires_explicit_javascript_grant() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("check.json");
    std::fs::write(
        &path,
        action("function exec(){quickerSetVar('n',42)}", true).to_string(),
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_qk-run"));
    cmd.arg("run").arg(&path);
    let fail = cmd.output().unwrap();
    assert!(!fail.status.success());
    assert!(String::from_utf8_lossy(&fail.stderr).contains("PERMISSION"));
    let ok = cmd.arg("--allow-js").output().unwrap();
    assert!(ok.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&ok.stdout).unwrap()["variables"]["n"],
        42
    );
}
