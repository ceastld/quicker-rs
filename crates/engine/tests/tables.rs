use quicker_engine::{Engine, MemoryHost, Options, Program, Result, Value, Values};
use serde_json::json;

fn run(table: Value, steps: Vec<Value>) -> Result<Values> {
    let mut vars = vec![json!({"key":"t","type":13,"isOutput":true,"defaultValue":table})];
    let mut outputs = Values::new();
    for name in [
        "rows",
        "columns",
        "firstRow",
        "affectedRowCount",
        "rowCount",
        "csvExportData",
        "jsonExportData",
        "isSuccess",
    ] {
        vars.push(json!({"key":name,"type":99,"isOutput":true}));
        outputs.insert(name.into(), name.into());
    }
    let steps: Vec<_> = steps
        .into_iter()
        .map(|mut p| {
            p["table"] = json!({"varKey":"t"});
            json!({"stepRunnerKey":"sys:tableoperation","inputParams":p,"outputParams":outputs})
        })
        .collect();
    let mut engine = Engine::new();
    engine.register(
        "table",
        Program::compile(&json!({"variables":vars,"steps":steps}).to_string())?,
    )?;
    engine.check("table", false)?;
    Ok(engine
        .run("table", &Options::default(), &mut MemoryHost::default())?
        .outputs)
}

#[test]
fn import_sort_filter_and_project_without_reordering_source() {
    let rows = json!([{"名":"A","数量":2},{"名":"B","数量":5,"含 空格":true},{"名":"C","数量":5}]);
    let out=run(json!([{"旧列":1}]),vec![
        json!({"type":"importJson","dataText":rows.to_string()}),
        json!({"type":"export_text","filterExpression":"数量 >= 5","sort":"数量 DESC, [名] DESC","exportColumns":"名;含 空格"}),
    ]).unwrap();
    assert_eq!(out["t"], rows);
    assert_eq!(out["rowCount"], 3);
    assert_eq!(out["affectedRowCount"], 2);
    assert_eq!(out["firstRow"], json!({"名":"C","含 空格":null}));
    assert_eq!(out["columns"], json!(["名", "含 空格"]));
    assert_eq!(out["csvExportData"], "名,含 空格\r\nC,\r\nB,True");
    let parsed: Value = serde_json::from_str(out["jsonExportData"].as_str().unwrap()).unwrap();
    assert_eq!(out["rows"], parsed);
}

#[test]
fn add_update_delete_and_keep_columns() {
    let out = run(
        json!([{"id":1,"name":"A"},{"id":2,"name":"O'Hara"}]),
        vec![
            json!({"type":"addRow","rowData":{"id":3,"name":"C"}}),
            json!({"type":"update","filterExpression":"name='O''Hara'","rowData":{"ok":true}}),
            json!({"type":"deleteRows","filterExpression":"id<2"}),
            json!({"type":"deleteColumns","deleteColumns":"!id,ok"}),
            json!({"type":"select","filterExpression":"ok = null"}),
        ],
    )
    .unwrap();
    assert_eq!(out["t"], json!([{"id":2,"ok":true},{"id":3}]));
    assert_eq!(out["rows"], json!([{"id":3}]));
    assert_eq!(out["columns"], json!(["id", "ok"]));
    let all = run(
        out["t"].clone(),
        vec![json!({"type":"deleteColumns","deleteColumns":"*"})],
    )
    .unwrap();
    assert_eq!(all["t"], json!([{}, {}]));
    let clear = run(out["t"].clone(), vec![json!({"type":"clear"})]).unwrap();
    assert_eq!(clear["affectedRowCount"], 2);
    assert_eq!(clear["t"], json!([]));
    assert_eq!(clear["rowCount"], 0);
}

#[test]
fn tabular_csv_quotes_unicode_delimiters_and_append() {
    let text = "id\t列名\r\n2\t\"甲\t乙\"\r\n3\t\"A\"\"B\r\nC\"";
    let out=run(json!([{"id":"1","列名":"旧"}]),vec![
        json!({"type":"importCsv","dataText":format!("\u{feff}{text}"),"csvDelimiter":"\\t","clearOldRows":"false"}),
        json!({"type":"export_text","filterExpression":"id>=2","csvDelimiter":"\t"}),
    ]).unwrap();
    assert_eq!(out["rowCount"], 3);
    assert_eq!(out["affectedRowCount"], 2);
    assert_eq!(out["csvExportData"], text);
    assert_eq!(out["rows"][1]["列名"], "A\"B\r\nC");
    let out = run(
        json!([]),
        vec![
            json!({"type":"importCsv","csvDelimiter":"，","dataText":"甲，乙\n一，二\n"}),
            json!({}),
        ],
    )
    .unwrap();
    assert_eq!(out["columns"], json!(["甲", "乙"]));
    assert_eq!(out["firstRow"]["乙"], "二");
}

#[test]
fn invalid_columns_or_malformed_csv_cannot_change_table() {
    let initial = json!([{"id":1}]);
    for csv in [
        "id,id\n1,2",
        "id,\n1,2",
        "col\n\"missing",
        "a,b\n1",
        "a\n\"x\"z",
    ] {
        let out = run(
            initial.clone(),
            vec![json!({"type":"importCsv","dataText":csv,"stopIfFail":false})],
        )
        .unwrap();
        assert_eq!(out["t"], initial);
        assert_eq!(out["isSuccess"], false);
    }
    for params in [
        json!({"type":"select","sort":"bad DESC"}),
        json!({"type":"deleteRows","filterExpression":"id = 1 OR 1 = 1"}),
        json!({"type":"deleteColumns","deleteColumns":"!"}),
        json!({"type":"update","filterExpression":"bad=1","rowData":{"id":3}}),
        json!({"type":"importCsv","dataText":"id","csvDelimiter":"::"}),
        json!({"type":"importJson","dataText":"[1,2]"}),
    ] {
        assert!(run(initial.clone(), vec![params]).is_err());
    }
}
