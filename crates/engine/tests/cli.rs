use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::tempdir;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_qk-run"))
}

fn report(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failure(output: Output) -> Value {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    serde_json::from_slice(&output.stderr).unwrap()
}

#[test]
fn trace_does_not_pollute_stdout() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/clean-lines.json");
    let output = cli()
        .arg("run")
        .arg(sample)
        .args(["--selection", " 甲\n乙\n甲 ", "--trace"])
        .output()
        .unwrap();
    let trace: Vec<Value> = String::from_utf8_lossy(&output.stderr)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let data = report(output);
    assert_eq!(data["ok"], true);
    assert_eq!(data["returnValue"], "甲\r\n乙");
    assert_eq!(data["outputs"]["行数"], 2);
    assert_eq!(data["steps"], trace.len());
    assert_eq!(trace.len(), 8);
    assert_eq!(trace[4]["path"], "4.1");
    assert_eq!(trace[4]["runner"], "sys:joinlist");
}

#[test]
fn file_enumeration_is_opt_in_and_scoped() {
    let dir = tempdir().unwrap();
    let nested = dir.path().join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("other.txt"), "other").unwrap();
    let visible = dir.path().join("公开.txt");
    fs::write(&visible, "hello").unwrap();
    let action = dir.path().join("action.json");
    let execute = |path: &Path, allowed: Option<&Path>| {
        let source = json!({
            "variables":[{"key":"files","type":4,"isOutput":true}],
            "steps":[{"stepRunnerKey":"sys:fileoperation",
                "inputParams":{"type":"enumFiles","path":path,"searchPattern":"*.txt"},
                "outputParams":{"files":"files"}}]
        });
        fs::write(&action, source.to_string()).unwrap();
        let mut cmd = cli();
        cmd.arg("run").arg(&action);
        if let Some(root) = allowed {
            cmd.arg("--allow-dir").arg(root);
        }
        cmd.output().unwrap()
    };
    assert_eq!(failure(execute(dir.path(), None))["code"], "PERMISSION");
    assert_eq!(
        failure(execute(&nested, Some(dir.path())))["code"],
        "PERMISSION"
    );
    let data = report(execute(dir.path(), Some(dir.path())));
    assert_eq!(data["outputs"]["files"], json!([visible]));
}

#[test]
fn unsupported_step_reports_location_and_fails() {
    let dir = tempdir().unwrap();
    let action = dir.path().join("action.json");
    fs::write(
        &action,
        r#"{"steps":[{"stepRunnerKey":"sys:notify"},{"stepRunnerKey":"sys:csscript"}]}"#,
    )
    .unwrap();
    let error = failure(cli().arg("run").arg(action).output().unwrap());
    assert_eq!(error["code"], "UNSUPPORTED_STEP");
    assert_eq!(error["path"], "2");
}
