use quicker_engine::*;
use serde_json::json;
fn step(op: &str, inputs: Value, outputs: &[&str]) -> Result<Values> {
    let variables = outputs
        .iter()
        .map(|k| json!({"key":k,"type":99,"isOutput":true}))
        .collect::<Vec<_>>();
    let outputs = outputs
        .iter()
        .map(|k| (k.to_string(), Value::from(*k)))
        .collect::<Values>();
    let root = json!({"variables":variables,"steps":[{"stepRunnerKey":format!("sys:{op}"),"inputParams":inputs,"outputParams":outputs}]});
    let mut e = Engine::new();
    e.register("main", Program::compile(&root.to_string())?)?;
    Ok(
        e.run("main", &Options::default(), &mut MemoryHost::default())?
            .outputs,
    )
}

#[test]
fn character_and_numeric_steps() {
    let counts = step(
        "textcounter",
        json!({"content":"中 🦀\n国"}),
        &["line", "char", "visableChar", "cnChar"],
    )
    .unwrap();
    assert_eq!(counts["line"], 2);
    assert_eq!(counts["char"], 6);
    assert_eq!(counts["visableChar"], 4);
    assert_eq!(counts["cnChar"], 2);
    let info = step(
        "charinfo",
        json!({"char":"🦀"}),
        &["unicodeHex", "unicodeNum"],
    )
    .unwrap();
    assert_eq!(info["unicodeHex"], "1F980");
    let n = step(
        "numberprocess",
        json!({"operation":"baseConversion","srcBase":16,"srcNumberStr":"0xCAFE"}),
        &["rtnInteger", "resultHex"],
    )
    .unwrap();
    assert_eq!(n["rtnInteger"], 51966);
    let f = step(
        "numberprocess",
        json!({"srcNumber":-123456.125,"roundingMethod":"Round45"}),
        &["rtnF", "rtnN", "rtnPercent"],
    )
    .unwrap();
    assert_eq!(f["rtnF"], "-123456.13");
    assert_eq!(f["rtnN"], "-123,456.13");
    assert_eq!(f["rtnPercent"], "-12345612.50%");
}
#[test]
fn color_digest_and_random() {
    let c = step(
        "color",
        json!({"colorStr":"rgba(255,0,0,0.5)","format":"HEX_ARGB"}),
        &["A", "R", "textValue"],
    )
    .unwrap();
    assert_eq!(c["A"], 128);
    assert_eq!(c["textValue"], "#80FF0000");
    let sha = step(
        "enc",
        json!({"operation":"hash","hashType":"SHA256","inputContentType":"base64","input":"YWJj"}),
        &["resultLowerHex"],
    )
    .unwrap();
    assert_eq!(
        sha["resultLowerHex"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let id = step("newguid", json!({}), &["output"]).unwrap();
    let s = id["output"].as_str().unwrap();
    assert_eq!(s.len(), 36);
    assert_eq!(&s[14..15], "4");
    assert_eq!(
        step("randomnum", json!({"min":3,"max":4}), &["output"]).unwrap()["output"],
        3
    );
    assert!(step("randomnum", json!({"min":4,"max":4}), &["output"]).is_err());
}

#[test]
fn date_timestamp_and_time_span() {
    let date=step("getcurrenttime",json!({"useUtc":true,"source":"fromString","timeStr":"2024-01-31 20:30:00","format":"yyyy/MM/dd HH:mm:ss.fff","addMonths":1}),&["output","strValue","dayOfYear","timeStamp"]).unwrap();
    assert_eq!(date["strValue"], "2024/02/29 20:30:00.000");
    assert_eq!(date["dayOfYear"], 60);
    let unix = step(
        "getcurrenttime",
        json!({"useUtc":true,"source":"fromUnixTimeStamp","timeStampStr":date["timeStamp"]}),
        &["output"],
    )
    .unwrap();
    assert_eq!(date["output"], unix["output"]);
    let span = step(
        "computetime",
        json!({"type":"timespan","time1":"2024-01-01T00:00:00Z","time2":"2024-01-02T01:02:03Z"}),
        &["totalSeconds", "textValue"],
    )
    .unwrap();
    assert_eq!(span["totalSeconds"].as_f64(), Some(90123.));
    assert_eq!(span["textValue"], "1.01:02:03");
    let mut e = Engine::new();
    e.register(
        "demo",
        Program::compile(include_str!("../../../assets/resident-demo.json")).unwrap(),
    )
    .unwrap();
    let r = e
        .run("demo", &Options::default(), &mut MemoryHost::default())
        .unwrap();
    assert_eq!(r.steps, 2);
    assert_eq!(r.events.len(), 1);
}
#[test]
fn desktop_capabilities_require_a_host() {
    for key in [
        "getwindowtitle",
        "getactiveprocessinfo",
        "getsysinfo",
        "getfolderpath",
        "gentempfilepath",
        "msgbox",
        "playsound",
        "getclipboardfiles",
        "waitclipboardchange",
    ] {
        assert_eq!(step(key, json!({}), &[]).unwrap_err().code, "PERMISSION");
    }
}
