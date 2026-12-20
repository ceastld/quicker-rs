#![cfg(not(target_arch = "wasm32"))]
use quicker_engine::{
    Engine, Event, Host, Options, Program, Result, Value, Values, native::Resources,
};
use serde_json::json;
use std::{
    fs,
    io::{Cursor, Read, Write},
    sync::atomic::Ordering,
};
use tempfile::tempdir;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

fn step(r: &mut Resources, args: Value) -> Result<Values> {
    r.execute("excelreadwrite", args.as_object().unwrap())
}
fn get(r: &mut Resources, sheet: &Value, address: &str) -> Values {
    step(
        r,
        json!({"operation":"getCell","worksheet":sheet,"celladdress":address}),
    )
    .unwrap()
}
struct ExcelHost(Resources);
impl Host for ExcelHost {
    fn emit(&mut self, _: &Event) -> Result<()> {
        Ok(())
    }
    fn desktop(&mut self, key: &str, inputs: &Values) -> Result<Values> {
        self.0.execute(key, inputs)
    }
}

#[test]
fn engine_passes_sheet_handles_and_table_data_between_steps() {
    let dir = tempdir().unwrap();
    let mut host = ExcelHost(Resources::default());
    host.0.root = Some(dir.path().to_owned());
    host.0.writable = true;
    let action = json!({"variables":[
        {"key":"wb","type":99},{"key":"ws","type":99},{"key":"loaded","type":99},{"key":"dict","type":10}
    ],"steps":[
        {"stepRunnerKey":"sys:excelreadwrite","inputParams":{"operation":"newWorkbook","fileType":"XSSF"},"outputParams":{"workbook":"wb"}},
        {"stepRunnerKey":"sys:excelreadwrite","inputParams":{"operation":"createSheet","workbook":{"varKey":"wb"},"sheetName":"订单&明细"},"outputParams":{"sheet":"ws"}},
        {"stepRunnerKey":"sys:excelreadwrite","inputParams":{"operation":"setCell","worksheet":{"varKey":"ws"},"cellAddress":"A1","cellType":"String","cellValue":" 汇总 <原始> "}},
        {"stepRunnerKey":"sys:excelreadwrite","inputParams":{"operation":"writeData","worksheet":{"varKey":"ws"},"cellAddress":"B2","sourceData":[{"名称":"甲","数量":2,"入库":true},{"名称":"乙","数量":3,"入库":false}]}},
        {"stepRunnerKey":"sys:excelreadwrite","inputParams":{"operation":"save","workbook":{"varKey":"wb"},"filePath":"report.xlsx"}},
        {"stepRunnerKey":"sys:excelreadwrite","inputParams":{"operation":"load","filePath":"report.xlsx"},"outputParams":{"workbook":"loaded"}},
        {"stepRunnerKey":"sys:excelreadwrite","inputParams":{"operation":"readData","workbook":{"varKey":"loaded"},"readDataMap":"标题:[0]A1\n品名:[订单&明细]B2\n数量:C3\n入库:D4\n空:A7"},"outputParams":{"dictData":"dict"}},
        {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"dict"}}}
    ]});
    let mut engine = Engine::new();
    engine
        .register("test", Program::compile(&action.to_string()).unwrap())
        .unwrap();
    engine.check("test", true).unwrap();
    let report = engine.run("test", &Options::default(), &mut host).unwrap();
    assert_eq!(
        report.return_value,
        json!({"标题":" 汇总 <原始> ","品名":"名称","数量":2,"入库":false,"空":null})
    );
    let data = fs::read(dir.path().join("report.xlsx")).unwrap();
    let mut zip = ZipArchive::new(Cursor::new(data)).unwrap();
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "xl/workbook.xml",
        "xl/_rels/workbook.xml.rels",
        "xl/styles.xml",
        "xl/worksheets/sheet1.xml",
    ] {
        let mut xml = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut xml).unwrap();
        roxmltree::Document::parse(&xml).unwrap();
    }
}

#[test]
fn selection_sparse_addresses_formulas_and_layout_roundtrip() {
    let dir = tempdir().unwrap();
    let mut r = Resources::default();
    let first = step(
        &mut r,
        json!({"operation":"newWorkbook","sheetname":"第一表"}),
    )
    .unwrap();
    let wb = &first["workbook"];
    let second=step(&mut r,json!({"operation":"getSheet","workbook":wb,"sheetindex":"第二表","createsheetifnotexist":true})).unwrap();
    assert_eq!(second["numberOfSheets"], 2);
    let ws = &second["sheet"];
    step(&mut r,json!({"operation":"setCell","worksheet":ws,"rowindex":2,"cellindex":26,"celltype":"Numeric","cellvalue":"17.5","dataformat":"0.00"})).unwrap();
    step(&mut r,json!({"operation":"setCell","worksheet":ws,"celladdress":"ab3","celltype":"Formula","cellvalue":"=AA3*2"})).unwrap();
    step(&mut r,json!({"operation":"setCell","worksheet":ws,"celladdress":"AC3","celltype":"String","cellvalue":"=literal"})).unwrap();
    step(
        &mut r,
        json!({"operation":"setCell","worksheet":ws,"celladdress":"AD3","celltype":"Blank"}),
    )
    .unwrap();
    let row = step(
        &mut r,
        json!({"operation":"getRow","worksheet":ws,"rowindex":2}),
    )
    .unwrap();
    assert_eq!(row["firstCellNum"], 26);
    assert_eq!(row["lastCellNum"], 29);
    assert!(
        !get(&mut r, &first["sheet"], "AA3")["hasValue"]
            .as_bool()
            .unwrap()
    );
    for (op, range) in [("mergeCells", "0,0,0,2"), ("autoFilter", "AA3:AD4")] {
        step(
            &mut r,
            json!({"operation":op,"worksheet":ws,"cellrange":range}),
        )
        .unwrap();
    }
    assert!(
        step(
            &mut r,
            json!({"operation":"mergeCells","worksheet":ws,"cellrange":"B1:D1"})
        )
        .is_err()
    );
    step(
        &mut r,
        json!({"operation":"freezePane","worksheet":ws,"rowindex":1}),
    )
    .unwrap();
    r.root = Some(dir.path().to_owned());
    r.writable = true;
    step(
        &mut r,
        json!({"operation":"save","workbook":wb,"filepath":"test.xlsx"}),
    )
    .unwrap();
    let loaded = step(&mut r, json!({"operation":"load","filepath":"test.xlsx"})).unwrap();
    assert_eq!(loaded["worksheetNameList"], json!(["第一表", "第二表"]));
    let sheet = step(
        &mut r,
        json!({"operation":"getSheet","workbook":loaded["workbook"],"sheetindex":"1"}),
    )
    .unwrap();
    assert_eq!(sheet["firstRow"], 2);
    assert_eq!(sheet["maxColumnNum"], 29);
    let active = &sheet["sheet"];
    let num = get(&mut r, active, "$AA$3");
    assert_eq!(num["cellValue"], 17.5);
    assert_eq!(num["cellDataFormatString"], "0.00");
    assert_eq!(get(&mut r, active, "AB3")["cellFormula"], "AA3*2");
    assert_eq!(get(&mut r, active, "AC3")["cellType"], "String");
    assert_eq!(get(&mut r, active, "AD3")["hasValue"], false);
    assert_eq!(
        step(
            &mut r,
            json!({"operation":"getCellByValue","worksheet":active,"cellvalue":"=literal"})
        )
        .unwrap()["cellAddressList"],
        json!(["AC3"])
    );
    let mut xml = String::new();
    ZipArchive::new(fs::File::open(dir.path().join("test.xlsx")).unwrap())
        .unwrap()
        .by_name("xl/worksheets/sheet2.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    for tag in [
        r#"mergeCell ref="A1:C1""#,
        r#"autoFilter ref="AA3:AD4""#,
        r#"state="frozen""#,
    ] {
        assert!(xml.contains(tag))
    }
}

#[test]
fn reads_shared_strings_cached_formulas_and_custom_names() {
    let dir = tempdir().unwrap();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, xml) in [
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId9" Type="urn:test/worksheet" Target="/xl/worksheets/custom.xml"/><Relationship Id="rId7" Type="urn:test/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="urn:test"><sheets><sheet name="Data" r:id="rId9"/></sheets><definedNames><definedName name="MyTotal">Data!$C$5</definedName></definedNames></workbook>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><r><t>中文</t></r><r><t>&amp;英文</t></r></si></sst>"#,
        ),
        (
            "xl/worksheets/custom.xml",
            r#"<worksheet><sheetData><row r="5"><c r="B5" t="s"><v>0</v></c><c r="C5"><f>1+2</f><v>3</v></c></row></sheetData></worksheet>"#,
        ),
    ] {
        zip.start_file(path, SimpleFileOptions::default()).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    fs::write(
        dir.path().join("input.xlsx"),
        zip.finish().unwrap().into_inner(),
    )
    .unwrap();
    let mut r = Resources::default();
    r.root = Some(dir.path().to_owned());
    let result = step(
        &mut r,
        json!({"operation":"readData","filepath":"input.xlsx","readdatamap":"cells:[Data]B5:C5"}),
    )
    .unwrap();
    assert_eq!(result["dictData"]["cells"], json!([["中文&英文", 3]]));
    let loaded = step(&mut r, json!({"operation":"load","filepath":"input.xlsx"})).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(loaded["names"].as_str().unwrap()).unwrap()["MyTotal"],
        "Data!$C$5"
    );
}

#[test]
fn authorization_cancellation_and_workbook_references_are_scoped() {
    let profile = tempdir().unwrap();
    let opts = Options::default();
    let mut r = Resources::for_run(&opts);
    let b = step(
        &mut r,
        json!({"operation":"newWorkbook","sheetname":"Data"}),
    )
    .unwrap();
    let save = json!({"operation":"save","workbook":b["workbook"],"filepath":"data.xlsx"});
    assert_eq!(
        Resources::excel_access(save.as_object().unwrap()),
        (true, true)
    );
    assert_eq!(step(&mut r, save.clone()).unwrap_err().code, "PERMISSION");
    r.root = Some(profile.path().to_owned());
    assert_eq!(step(&mut r, save.clone()).unwrap_err().code, "PERMISSION");
    r.writable = true;
    let mut escape = save.clone();
    escape["filepath"] = json!("../forbidden.xlsx");
    assert_eq!(step(&mut r, escape).unwrap_err().code, "PERMISSION");
    assert!(
        step(
            &mut Resources::default(),
            json!({"operation":"getSheet","workbook":b["workbook"]})
        )
        .is_err()
    );
    assert!(
        step(
            &mut r,
            json!({"operation":"getCell","worksheet":b["sheet"],"celladdress":"XFE1"})
        )
        .is_err()
    );
    fs::write(profile.path().join("data.xlsx"), b"old").unwrap();
    assert!(step(&mut r, save.clone()).is_err());
    assert_eq!(fs::read(profile.path().join("data.xlsx")).unwrap(), b"old");
    assert!(step(&mut r, json!({"operation":"load","filepath":"data.xlsx"})).is_err());
    opts.cancel.store(true, Ordering::Relaxed);
    let mut stopped = save;
    stopped["filepath"] = json!("aborted.xlsx");
    assert_eq!(step(&mut r, stopped).unwrap_err().code, "CANCELLED");
    assert!(!profile.path().join("aborted.xlsx").exists());
}

#[test]
fn mapped_rows_templates_and_copy_by_sheet() {
    let mut r = Resources::default();
    let book = step(
        &mut r,
        json!({"operation":"newWorkbook","sheetname":"template"}),
    )
    .unwrap();
    let source = &book["sheet"];
    step(&mut r,json!({"operation":"writeData","worksheet":source,"sourcedata":[{"id":1,"title":"{{name}}"}],"columnmapping":"title:标题\nid:编号"})).unwrap();
    step(
        &mut r,
        json!({"operation":"batchReplace","worksheet":source,"replacedict":{"name":"样本"}}),
    )
    .unwrap();
    let other = step(
        &mut r,
        json!({"operation":"createSheet","workbook":book["workbook"],"sheetname":"clone"}),
    )
    .unwrap();
    let target = &other["sheet"];
    step(
        &mut r,
        json!({"operation":"writeData","worksheet":target,"sourcedata":source,"celladdress":"B2"}),
    )
    .unwrap();
    assert_eq!(get(&mut r, target, "B2")["cellValue"], "标题");
    assert_eq!(get(&mut r, target, "B3")["cellValue"], "样本");
    assert_eq!(get(&mut r, target, "C3")["cellValue"], 1);
}
