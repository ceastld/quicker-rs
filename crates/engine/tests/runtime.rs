use quicker_engine::*;
use serde_json::json;
use std::{sync::atomic::Ordering, time::Duration};
fn program(v: Value) -> Program {
    Program::compile(&v.to_string()).unwrap()
}
fn engine(data: Value) -> Engine {
    let mut e = Engine::new();
    e.register("test", program(data)).unwrap();
    e
}
fn run(e: &Engine) -> Result<Report> {
    e.run("test", &Options::default(), &mut MemoryHost::default())
}

#[test]
fn old_wrappers_and_literal_inputs() {
    let inner = json!({"Variables":[{"Key":"text","IsInput":true},{"Key":"result","IsOutput":true}],
        "Steps":[{"StepRunnerKey":"SYS:ASSIGN","Inputs":{"input.var":"text"},"Outputs":{"output":"result"}}]});
    let e = engine(
        json!({"itemData":{"OperationType":"xAction","OperationPayload":json!({"Data":inner.to_string()}).to_string()}}),
    );
    let mut opts = Options::default();
    opts.inputs.insert("text".into(), "$=1+1".into());
    let r = e.run("test", &opts, &mut MemoryHost::default()).unwrap();
    assert_eq!(r.outputs["result"], "$=1+1");
    opts.inputs.insert("result".into(), "bad".into());
    assert_eq!(
        e.run("test", &opts, &mut MemoryHost::default())
            .unwrap_err()
            .code,
        "INVALID_INPUT"
    );
}

#[test]
fn next_short_keys_and_mixed_case_variable_bindings() {
    let e = engine(
        json!({"Variables":[{"Name":"原文","Default":"next"},{"Key":"结果","IsOutput":true}],
        "Steps":[{"Key":"sys:assign","Inputs":{"input.var":"原文"},"Outputs":{"Output.Var":"结果"}}]}),
    );
    assert!(
        Program::compile(
            r#"{"steps":[{"key":"assign","outputs":{"output.var":"x","output":"y"}}]}"#
        )
        .is_err()
    );
    assert_eq!(run(&e).unwrap().outputs["结果"], "next");
    let e = engine(
        json!({"Variables":[{"Key":"a","Name":"b","DefaultValue":"首选值","Default":"次选值","IsOutput":true}],
        "Steps":[{"StepRunnerKey":"sys:comment","Key":"sys:unknown"}]}),
    );
    assert_eq!(run(&e).unwrap().outputs["a"], "首选值");
}

#[test]
fn reusable_regex_and_events() {
    let mut e = Engine::new();
    e.register(
        "test",
        Program::compile(include_str!("../examples/clean-lines.json")).unwrap(),
    )
    .unwrap();
    let mut h = MemoryHost {
        selection: Some(" 甲 乙 \n\n乙\n 甲 乙 ".into()),
        ..Default::default()
    };
    let opts = Options {
        trace: true,
        ..Default::default()
    };
    let r = e.run("test", &opts, &mut h).unwrap();
    assert_eq!(r.return_value, "甲 乙\r\n乙");
    assert_eq!(r.outputs["行数"], 2);
    assert_eq!(r.trace[5].path, "4.2");
    assert_eq!(h.clipboard.as_deref(), Some("甲 乙\r\n乙"));
    h.selection = Some("  \r\n".into());
    let empty = e.run("test", &opts, &mut h).unwrap();
    assert!(empty.events.is_empty());
    assert_eq!(empty.warnings[0].path, "2");
    assert_eq!(h.clipboard.as_deref(), Some("甲 乙\r\n乙"));
}

#[test]
fn nested_loops_break_continue_and_stop_condition() {
    let e = engine(
        json!({"variables":[{"key":"i","type":12},{"key":"n","type":12},{"key":"x"},{"key":"s"}],"steps":[
            {"stepRunnerKey":"sys:repeat","inputParams":{"count":-1,"repeatDelayMs":0,"startIndex":1,"stopCondition":"$={i} > 3"},"outputParams":{"count":"i"},"ifSteps":[
                {"stepRunnerKey":"sys:if","inputParams":{"condition":"$={i}==2"},"ifSteps":[{"stepRunnerKey":"sys:continue"}]},
                {"stepRunnerKey":"sys:each","inputParams":{"input":["a","b"]},"outputParams":{"count":"n","item":"x"},"ifSteps":[
                    {"stepRunnerKey":"sys:if","inputParams":{"condition":"$={n}>0"},"ifSteps":[{"stepRunnerKey":"sys:break"}]},
                    {"stepRunnerKey":"sys:assign","inputParams":{"input":"$${s}{x}{i}"},"outputParams":{"output":"s"}}
                ]}
            ]},
            {"stepRunnerKey":"sys:stop","inputParams":{"return":"$={s}"}}
        ]}),
    );
    let r = run(&e).unwrap();
    assert_eq!(r.return_value, "a1a3");
    assert_eq!(r.variables["i"], 4);
}

#[test]
fn subprograms_and_actions_have_separate_frames() {
    let mut e = engine(
        json!({"variables":[{"key":"n","type":12},{"key":"result"}],"steps":[
            {"stepRunnerKey":"sys:subprogram","inputParams":{"subProgram":"%%double","var:x":9},"outputParams":{"var:y":"n"}},
            {"stepRunnerKey":"sys:runaction","inputParams":{"actionId":"label","inputParam":"$={n}"},"outputParams":{"output":"result"}}
        ]}),
    );
    assert!(e.check("test", false).is_err());
    e.register_library("double",program(json!({"variables":[{"key":"x","type":12,"isInput":true},{"key":"y","type":12,"isOutput":true}],
        "steps":[{"stepRunnerKey":"sys:compute","inputParams":{"expression":"{x}*2","evalVar":true},"outputParams":{"output":"y"}}]}))).unwrap();
    e.register("label",program(json!({"steps":[{"stepRunnerKey":"sys:stop","inputParams":{"return":"$$答案 {quicker_in_param}"}}]}))).unwrap();
    e.check("test", false).unwrap();
    let r = run(&e).unwrap();
    assert_eq!(r.variables["result"], "答案 18");
    assert_eq!(r.variables.len(), 2);
}

#[test]
fn force_stop_exits_parent() {
    let e = engine(
        json!({"subPrograms":[{"id":"p","steps":[{"stepRunnerKey":"sys:stop","inputParams":{"method":"forcestop","return":3}}]}],
        "steps":[{"stepRunnerKey":"sys:subprogram","inputParams":{"subProgram":"p"}},{"stepRunnerKey":"sys:notify"}]}),
    );
    let r = run(&e).unwrap();
    assert_eq!(r.return_value, 3);
    assert!(r.events.is_empty());
}
#[test]
fn state_commits_only_after_success() {
    let e = engine(
        json!({"variables":[{"key":"n","type":12,"saveState":true}],"steps":[
            {"stepRunnerKey":"sys:assign","inputParams":{"input":"$={n}+1"},"outputParams":{"output":"n"}},
            {"stepRunnerKey":"sys:stop","inputParams":{"isError":"$={quicker_in_param}==\"bad\"","return":"$={n}"}}
        ]}),
    );
    assert_eq!(run(&e).unwrap().return_value, 1);
    let opts = Options {
        param: "bad".into(),
        ..Default::default()
    };
    assert_eq!(
        e.run("test", &opts, &mut MemoryHost::default())
            .unwrap_err()
            .code,
        "ACTION_FAILED"
    );
    assert_eq!(run(&e).unwrap().return_value, 2);
}
#[test]
fn limits_are_not_swallowed() {
    let e = engine(
        json!({"steps":[{"stepRunnerKey":"sys:group","inputParams":{"skipErr":true},"ifSteps":[
        {"stepRunnerKey":"sys:repeat","inputParams":{"count":-1,"repeatDelayMs":0}}]}]}),
    );
    let opts = Options {
        max_steps: 12,
        ..Default::default()
    };
    let err = e
        .run("test", &opts, &mut MemoryHost::default())
        .unwrap_err();
    assert_eq!(err.code, "LIMIT");
    assert_eq!(err.path, "1.1");
    opts.cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        e.run("test", &opts, &mut MemoryHost::default())
            .unwrap_err()
            .code,
        "CANCELLED"
    );
    let wait =
        engine(json!({"steps":[{"stepRunnerKey":"sys:delay","inputParams":{"delayMs":1000}}]}));
    let opts = Options {
        timeout: Duration::from_millis(3),
        ..Default::default()
    };
    assert_eq!(
        wait.run("test", &opts, &mut MemoryHost::default())
            .unwrap_err()
            .code,
        "TIMEOUT"
    );
}
#[test]
fn recursive_calls_and_single_instance() {
    let data = json!({"steps":[{"stepRunnerKey":"sys:runaction","inputParams":{"type":"StartCurrentAction"}}]});
    let e = engine(data.clone());
    let opts = Options {
        max_depth: 3,
        ..Default::default()
    };
    assert_eq!(
        e.run("test", &opts, &mut MemoryHost::default())
            .unwrap_err()
            .code,
        "LIMIT"
    );
    let mut single = data;
    single["limitSingleInstance"] = true.into();
    assert_eq!(run(&engine(single)).unwrap_err().code, "ALREADY_RUNNING");
}
#[test]
fn no_partial_unsupported_actions() {
    let err=Program::compile(r#"{"steps":[{"stepRunnerKey":"sys:notify"},{"stepRunnerKey":"sys:if","elseSteps":[{"stepRunnerKey":"sys:csscript"}]}]}"#).unwrap_err();
    assert_eq!(err.code, "UNSUPPORTED_STEP");
    assert_eq!(err.path, "2·否则.1");
    let e = engine(
        json!({"steps":[{"stepRunnerKey":"sys:csscript","disabled":true},
        {"stepRunnerKey":"sys:fileoperation","inputParams":{"type":"enumFiles","path":"."}}]}),
    );
    assert!(e.check("test", false).is_err());
    assert_eq!(run(&e).unwrap_err().code, "PERMISSION");
}
#[test]
fn json_to_list_to_text() {
    let e = engine(
        json!({"variables":[{"key":"xs","type":4},{"key":"s"}],"steps":[
            {"stepRunnerKey":"sys:jsonextract","inputParams":{"data":"{\"xs\":[{\"k\":\"A\"},{\"k\":\"B\"}]}","p0":"$.xs[*].k"},"outputParams":{"v0":"xs"}},
            {"stepRunnerKey":"sys:joinlist","inputParams":{"list":{"varKey":"xs"},"separator":"\\n","escapeSeparator":true},"outputParams":{"output":"s"}}
        ]}),
    );
    assert_eq!(run(&e).unwrap().variables["s"], "A\nB");
}
