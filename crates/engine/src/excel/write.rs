use super::*;
use std::{
    fmt::Write as _,
    io::{Cursor, Write},
};
use zip::{ZipWriter, write::SimpleFileOptions};

const SHEET_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPE_NS: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
}

fn styles(formats: &BTreeMap<&str, usize>) -> String {
    let mut s = format!(
        r#"<styleSheet xmlns="{SHEET_NS}"><numFmts count="{}">"#,
        formats.len()
    );
    for (&name, &id) in formats {
        write!(
            s,
            r#"<numFmt numFmtId="{}" formatCode="{}"/>"#,
            id + 163,
            escape(name)
        )
        .unwrap();
    }
    s.push_str(r#"</numFmts><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#);
    write!(
        s,
        r#"<cellXfs count="{}"><xf xfId="0" numFmtId="0" fontId="0" fillId="0" borderId="0"/>"#,
        formats.len() + 1
    )
    .unwrap();
    for i in 0..formats.len() {
        write!(s,r#"<xf xfId="0" numFmtId="{}" fontId="0" fillId="0" borderId="0" applyNumberFormat="1"/>"#,164+i).unwrap();
    }
    s.push_str(r#"</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#);
    s
}

fn sheet_xml(sheet: &Sheet, formats: &BTreeMap<&str, usize>, run: &Control) -> Result<String> {
    let mut s = format!(r#"<worksheet xmlns="{SHEET_NS}">"#);
    if let Some((r, c)) = sheet.freeze {
        let pane = match (r, c) {
            (0, _) => "topRight",
            (_, 0) => "bottomLeft",
            _ => "bottomRight",
        };
        write!(s,r#"<sheetViews><sheetView workbookViewId="0"><pane xSplit="{c}" ySplit="{r}" topLeftCell="{}" activePane="{pane}" state="frozen"/></sheetView></sheetViews>"#,address((r,c))).unwrap();
    }
    s.push_str("<sheetData>");
    let mut prev = None;
    for (&key, cell) in &sheet.cells {
        run.check()?;
        if s.len() > MAX_XML {
            return Err(limit());
        }
        if prev != Some(key.0) {
            if prev.is_some() {
                s.push_str("</row>")
            }
            write!(s, r#"<row r="{}">"#, key.0 + 1).unwrap();
            prev = Some(key.0);
        }
        write!(s, r#"<c r="{}""#, address(key)).unwrap();
        if let Some(&style) = formats.get(cell.format.as_str()) {
            write!(s, r#" s="{style}""#).unwrap()
        }
        let cached = cell.formula.is_some();
        let kind = match &cell.value {
            Value::Bool(_) => "b",
            Value::String(_) if cached => "str",
            Value::String(_) => "inlineStr",
            _ => "n",
        };
        write!(s, r#" t="{kind}">"#).unwrap();
        if let Some(formula) = &cell.formula {
            write!(s, "<f>{}</f>", escape(formula)).unwrap()
        }
        match &cell.value {
            Value::String(v) if !cached => {
                write!(s, r#"<is><t xml:space="preserve">{}</t></is>"#, escape(v)).unwrap()
            }
            Value::String(v) => write!(s, "<v>{}</v>", escape(v)).unwrap(),
            Value::Bool(v) => write!(s, "<v>{}</v>", u8::from(*v)).unwrap(),
            Value::Number(v) => write!(s, "<v>{v}</v>").unwrap(),
            _ => {}
        }
        s.push_str("</c>");
    }
    if prev.is_some() {
        s.push_str("</row>")
    }
    s.push_str("</sheetData>");
    if let Some(filter) = sheet.filter {
        write!(s, r#"<autoFilter ref="{}"/>"#, range_string(filter)).unwrap();
    }
    if !sheet.merges.is_empty() {
        write!(s, r#"<mergeCells count="{}">"#, sheet.merges.len()).unwrap();
        for &range in &sheet.merges {
            write!(s, r#"<mergeCell ref="{}"/>"#, range_string(range)).unwrap()
        }
        s.push_str("</mergeCells>");
    }
    s.push_str("</worksheet>");
    Ok(s)
}

pub(super) fn save(book: &Book, run: &Control) -> Result<Vec<u8>> {
    if book.sheets.is_empty() {
        return Err(Error::step("请先创建工作表"));
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::<u8>::new()));
    let mut total = 0;
    let mut part = |path: &str, xml: &str| -> Result<()> {
        run.check()?;
        total += xml.len();
        if total > MAX_XML {
            return Err(limit());
        }
        zip.start_file(
            path,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .map_err(|_| invalid())?;
        for chunk in xml.as_bytes().chunks(65536) {
            run.check()?;
            zip.write_all(chunk).map_err(|_| invalid())?
        }
        Ok(())
    };
    let mut formats = BTreeMap::new();
    for cell in book.sheets.iter().flat_map(|s| s.cells.values()) {
        if !cell.format.is_empty() && cell.format != "General" {
            let id = formats.len() + 1;
            formats.entry(cell.format.as_str()).or_insert(id);
            if formats.len() > 2048 {
                return Err(limit());
            }
        }
    }
    part(
        "_rels/.rels",
        &format!(
            r#"<Relationships xmlns="{PACKAGE_NS}"><Relationship Id="rId1" Type="{REL_NS}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
        ),
    )?;
    let mut types = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{TYPE_NS}.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="{TYPE_NS}.styles+xml"/>"#
    );
    let mut workbook = format!(r#"<workbook xmlns="{SHEET_NS}" xmlns:r="{REL_NS}"><sheets>"#);
    let mut rels = format!(
        r#"<Relationships xmlns="{PACKAGE_NS}"><Relationship Id="styles" Type="{REL_NS}/styles" Target="styles.xml"/>"#
    );
    for (index, sheet) in book.sheets.iter().enumerate() {
        let n = index + 1;
        let path = format!("worksheets/sheet{n}.xml");
        write!(
            types,
            r#"<Override PartName="/xl/{path}" ContentType="{TYPE_NS}.worksheet+xml"/>"#
        )
        .unwrap();
        write!(
            workbook,
            r#"<sheet name="{}" sheetId="{n}" r:id="rId{n}"/>"#,
            escape(&sheet.name)
        )
        .unwrap();
        write!(
            rels,
            r#"<Relationship Id="rId{n}" Type="{REL_NS}/worksheet" Target="{path}"/>"#
        )
        .unwrap();
        part(&format!("xl/{path}"), &sheet_xml(sheet, &formats, run)?)?;
    }
    workbook.push_str("</sheets>");
    if !book.names.is_empty() {
        workbook.push_str("<definedNames>");
        for (name, formula) in &book.names {
            write!(
                workbook,
                r#"<definedName name="{}">{}</definedName>"#,
                escape(name),
                escape(formula)
            )
            .unwrap()
        }
        workbook.push_str("</definedNames>");
    }
    workbook.push_str(r#"<calcPr fullCalcOnLoad="1"/></workbook>"#);
    types.push_str("</Types>");
    rels.push_str("</Relationships>");
    part("xl/workbook.xml", &workbook)?;
    part("xl/_rels/workbook.xml.rels", &rels)?;
    part("xl/styles.xml", &styles(&formats))?;
    part("[Content_Types].xml", &types)?;
    let bytes = zip.finish().map_err(|_| invalid())?.into_inner();
    if bytes.len() > MAX_FILE {
        return Err(limit());
    }
    Ok(bytes)
}
