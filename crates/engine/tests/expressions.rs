use quicker_engine::{Engine, MemoryHost, Options, Program, Result, Value};
use serde_json::json;

// 通过完整的编译、预检和运行路径验证动作正文的 $= 表达式。
fn eval(expr: &str, input: Value) -> Result<Value> {
    let action = json!({
        "variables":[{"key":"v","type":99,"isInput":true}],
        "steps":[{"stepRunnerKey":"sys:stop","inputParams":{"return":format!("$={expr}")}}]
    });
    let mut engine = Engine::new();
    engine.register("test", Program::compile(&action.to_string())?)?;
    engine.check("test", false)?;
    let mut options = Options::default();
    options.inputs.insert("v".into(), input);
    Ok(engine
        .run("test", &options, &mut MemoryHost::default())?
        .return_value)
}

#[test]
fn next_string_collection_and_conversion_methods() {
    let data = json!({"items":["alpha","beta","中文"],"enabled":"1","count":"12"});
    for (expr, expected) in [
        (
            r#"{v}.ContainsKey("items") && Convert.ToBoolean({v}['enabled'])"#,
            json!(true),
        ),
        ("{v}['items'].Contains('pha')", json!(false)),
        ("{v}['items'].Contains('alpha')", json!(true)),
        ("{v}['items'].IndexOf('中文')", json!(2)),
        ("{v}['items'].IndexOf('missing')", json!(-1)),
        (
            "{v}['items'].Skip(1).Take(1).FirstOrDefault()",
            json!("beta"),
        ),
        (
            "{v}['items'].Skip(3).FirstOrDefault() ?? string.Empty",
            json!(""),
        ),
        (
            "string.Join(' | ', {v}['items'])",
            json!("alpha | beta | 中文"),
        ),
        ("String.Join(',', {v}.Keys)", json!("items,enabled,count")),
        ("{v}.Values.Count", json!(3)),
        (
            "{v}.GetValueOrDefault('absent','fallback')",
            json!("fallback"),
        ),
        (
            "Convert.ToInt32({v}['count']) + Convert.ToDouble('.5')",
            json!(12.5),
        ),
        (
            "System.Convert.ToString(false) + Environment.NewLine + String.Empty",
            json!("False\r\n"),
        ),
    ] {
        assert_eq!(eval(expr, data.clone()).unwrap(), expected, "{expr}");
    }
    assert_eq!(
        eval("{v}.Sum() / {v}.Count()", json!([2, 3, 4])).unwrap(),
        3
    );
    assert_eq!(eval("{v}.Contains(2)", json!(["2"])).unwrap(), false);
    assert_eq!(eval("{v}.Contains(2)", json!([2.0])).unwrap(), true);
}

#[test]
fn optional_chains_do_not_read_arguments_indices_or_unselected_branches() {
    for expr in [
        "{v}?.Replace({missing}, 'b').Trim() ?? 'ok'",
        "{v}?[1/0]?.Trim() ?? 'ok'",
        "false && ({missing} > 0) ? 'no' : 'ok'",
        "true || {missing} ? 'ok' : {missing}",
        "null ?? 'ok' ?? {missing}",
        "{v}?.Length == null ? 'ok' : {missing}",
        "string.IsNullOrWhiteSpace({v}) ? 'ok' : {v}.Trim()",
    ] {
        assert_eq!(eval(expr, Value::Null).unwrap(), "ok", "{expr}")
    }
    assert_eq!(
        eval("{v}?.Trim()?.ToUpperInvariant() ?? 'x'", json!(" abc ")).unwrap(),
        "ABC"
    );
    assert_eq!(eval("{v}?['k']?[0] ?? 9", json!({"k":null})).unwrap(), 9);
    assert_eq!(eval("{v} ?? 1", json!(false)).unwrap(), false);
    assert_eq!(eval("{v} ?? 1", json!("")).unwrap(), "");
    for (expr, expected) in [
        ("Convert.ToInt32({v}?.Count)", json!(0)),
        ("Convert.ToDouble({v})", json!(0)),
        ("Convert.ToBoolean({v})", json!(false)),
        ("Convert.ToString({v})", json!("")),
        ("Convert.ToInt32('  ')", json!(0)),
        ("string.IsNullOrEmpty({v})", json!(true)),
        ("string.IsNullOrEmpty(' ')", json!(false)),
    ] {
        assert_eq!(eval(expr, Value::Null).unwrap(), expected, "{expr}");
    }
    for expr in [
        "null.ToString()",
        "(null?.Length).ToString()",
        "false || {missing}",
        "true && {missing}",
        "null ?? {missing}",
    ] {
        assert!(eval(expr, Value::Null).is_err(), "{expr}");
    }
}

#[test]
fn utf16_offsets_quotes_escapes_and_numeric_formatting() {
    let text = json!("甲😀XYZ😀");
    for (expr, expected) in [
        ("{v}.Length", json!(8)),
        ("{v}.Substring(1,2)", json!("😀")),
        ("{v}.Substring({v}.IndexOf('X'))", json!("XYZ😀")),
        ("{v}[3]", json!("X")),
        ("{v}.LastIndexOf('😀')", json!(6)),
        ("{v}.Substring(8,0)", json!("")),
        ("'ABC'.ToLowerInvariant().Equals('abc')", json!(true)),
        (r#"'it\'s "ok" \u4e2d'"#, json!("it's \"ok\" 中")),
        (
            r#"@"C:\项目\A""B"" ""C""""#,
            json!("C:\\项目\\A\"B\" \"C\""),
        ),
        (r#"String.Join('/', 'a,b,,c'.Split(','))"#, json!("a/b//c")),
        ("'  x  '.Trim().PadLeft(4,'0')", json!("000x")),
        ("'__/abc/..'.Trim('_/.')", json!("abc")),
        ("2. + 1.e2", json!(102)),
        ("(42).ToString('D4')", json!("0042")),
        ("Math.Round(Math.PI, 2).ToString('F2')", json!("3.14")),
        (
            "Math.Ceiling(.5) + Math.Floor(1.9) + Math.Truncate(-2.3) + Math.Sqrt(25)",
            json!(5),
        ),
        ("Math.Round(1.25, 1)", json!(1.2)),
        ("Math.Round(1e300, 15)", json!(1e300)),
    ] {
        assert_eq!(
            eval(expr, text.clone()).unwrap_or_else(|e| panic!("{expr} {e}")),
            expected,
            "{expr}"
        );
    }
    for expr in [
        "{v}.Substring(1,1)",
        "{v}.Substring(2)",
        "{v}[1]",
        "{v}[-1]",
        "{v}['0']",
        "{v}.Substring('0')",
        "{v}.Substring(1,9007199254740991)",
    ] {
        assert!(eval(expr, text.clone()).is_err(), "{expr}");
    }
}

#[test]
fn next_date_expression_matches_time_step() {
    // 使用当地时间输入，测试不依赖系统所在时区。
    let date = json!("2024-02-29 19:02:03");
    assert_eq!(
        eval(r#"{v}.ToString("yyyy/MM/dd")"#, date.clone()).unwrap(),
        "2024/02/29"
    );
    assert_eq!(
        eval(
            "{v}.Year==2024 && {v}.Month==2 && {v}.Hour==19",
            date.clone()
        )
        .unwrap(),
        true
    );
    assert_eq!(eval("{v}.DayOfYear", date).unwrap(), 60);
}

#[test]
fn datetime_output_survives_a_step_boundary() -> Result<()> {
    let action = json!({
        "variables":[{"key":"start","type":6},{"key":"end","type":6}],
        "steps":[
            {"stepRunnerKey":"sys:getcurrenttime","inputParams":{"source":"fromString","timeStr":"2024-02-28 23:15:00"},"outputParams":{"output":"start"}},
            {"stepRunnerKey":"sys:computetime","inputParams":{"type":"endtime","time1":{"varKey":"start"},"addMinutes":60},"outputParams":{"resultTime":"end"}},
            {"stepRunnerKey":"sys:stop","inputParams":{"return":"$={end}.ToString(\"yyyy/MM/dd HH:mm\") + ' #' + {end}.DayOfYear"}}
        ]
    });
    let mut engine = Engine::new();
    engine.register("dates", Program::compile(&action.to_string())?)?;
    engine.check("dates", false)?;
    let report = engine.run("dates", &Options::default(), &mut MemoryHost::default())?;
    assert_eq!(report.return_value, "2024/02/29 00:15 #60");
    Ok(())
}

#[test]
fn unsupported_or_oversized_expressions_fail_without_execution() {
    for expr in [
        "System.Diagnostics.Process.Start('x')",
        "{v}.GetType()",
        "Environment.GetEnvironmentVariable('HOME')",
        "1;2",
        "1/0",
        "Math.Sqrt(-1)",
        "Math.Round(1,16)",
        "1e999",
        "1e+",
        "String.Join(',',1)",
        "Convert.ToInt32(9007199254740991)",
        "'bad\\uD800'",
        "'x",
        "@\"x",
        "null?[",
        "{v}.Substring(1.5)",
        "{v}.Split(',',1)",
        "{v}.Replace('','x')",
        "{v}.ToString('Q')",
    ] {
        assert!(eval(expr, json!("abc")).is_err(), "{expr}");
    }
    for expr in [
        "'x'.PadLeft(20000000)",
        "'x'.PadRight(9007199254740991,'国')",
    ] {
        assert_eq!(eval(expr, Value::Null).unwrap_err().code, "LIMIT")
    }
    assert_eq!(
        eval("{v}.Split(',')", json!(",".repeat(100_000)))
            .unwrap_err()
            .code,
        "LIMIT"
    );
    assert_eq!(
        eval(&format!("'a'{}", ".Trim()".repeat(400)), Value::Null)
            .unwrap_err()
            .code,
        "INVALID_ACTION"
    );
    assert_eq!(
        eval(&format!("'a'{}", ".Trim()".repeat(180)), Value::Null).unwrap(),
        "a"
    );
    assert_eq!(eval("{v}.Trim()", json!(" $=1+1 ")).unwrap(), "$=1+1");
}
