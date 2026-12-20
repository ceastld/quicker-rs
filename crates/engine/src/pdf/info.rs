use super::{invalid, pages};
use crate::{Error, Result, Value, Values, native::Control, runtime::Params};
use lopdf::{Dictionary, Document, Object, ObjectId, decode_text_string, text_string};
use serde_json::json;

const FIELDS: [(&str, &str); 8] = [
    ("title", "Title"),
    ("author", "Author"),
    ("subject", "Subject"),
    ("keywords", "Keywords"),
    ("creator", "Creator"),
    ("producer", "Producer"),
    ("creationDate", "CreationDate"),
    ("modificationDate", "ModDate"),
];
fn metadata(doc: &Document) -> Result<Option<&Dictionary>> {
    let Ok(value) = doc.trailer.get(b"Info") else {
        return Ok(None);
    };
    Ok(Some(
        doc.dereference(value)
            .map_err(invalid)?
            .1
            .as_dict()
            .map_err(invalid)?,
    ))
}
fn value(doc: &Document, info: Option<&Dictionary>, field: &str) -> Result<Option<String>> {
    let Some(raw) = info.and_then(|d| d.get(field.as_bytes()).ok()) else {
        return Ok(None);
    };
    let obj = doc.dereference(raw).map_err(invalid)?.1;
    if matches!(obj, Object::Null) {
        return Ok(None);
    }
    let value = decode_text_string(obj).map_err(invalid)?;
    if value.len() > 256 * 1024 {
        return Err(super::limit());
    }
    Ok(Some(value))
}
fn date(s: String) -> String {
    let value = s.trim_start_matches("D:");
    if value.len() < 14 || !value.as_bytes()[..14].iter().all(u8::is_ascii_digit) {
        return s;
    }
    let Ok(time) = chrono::NaiveDateTime::parse_from_str(&value[..14], "%Y%m%d%H%M%S") else {
        return s;
    };
    let zone = value[14..].replace('\'', "");
    let suffix = if zone.len() == 5
        && zone.starts_with(['-', '+'])
        && zone.as_bytes()[1..].iter().all(u8::is_ascii_digit)
    {
        format!("{}:{}", &zone[..3], &zone[3..])
    } else {
        zone
    };
    format!("{}{suffix}", time.format("%Y-%m-%dT%H:%M:%S"))
}
pub(super) fn read(doc: &Document, ids: &[ObjectId], control: &Control) -> Result<Values> {
    let info = metadata(doc)?;
    let mut data = Values::new();
    for (key, field) in FIELDS {
        let raw = value(doc, info, field)?.unwrap_or_default();
        data.insert(
            key.into(),
            if key.ends_with("Date") {
                date(raw)
            } else {
                raw
            }
            .into(),
        );
    }
    let version = doc
        .version
        .replace('.', "")
        .parse::<u32>()
        .unwrap_or_default();
    data.insert("pdfHeaderVersion".into(), version.into());
    data.insert("pageCount".into(), ids.len().into());
    let mut details = Vec::with_capacity(ids.len());
    for (n, &id) in ids.iter().enumerate() {
        control.check()?;
        let (w, h) = pages::dimensions(doc, id)?;
        let degree = pages::angle(doc, id)?;
        details.push(
            json!({"pageNumber":n+1,"widthPoints":w,"heightPoints":h,"rotationDegrees":degree}),
        );
    }
    data.insert("pages".into(), Value::Array(details));
    Ok(Values::from_iter([
        ("pageCount".into(), ids.len().into()),
        ("documentInfo".into(), Value::Object(data)),
    ]))
}

pub(super) fn set(p: &Params, doc: &mut Document) -> Result<()> {
    let key = p.s("infofield", "title");
    let (_, field) = FIELDS[..5]
        .iter()
        .find(|(k, _)| *k == key)
        .ok_or_else(|| Error::step("不支持该 PDF 元数据字段"))?;
    let mut data = metadata(doc)?.cloned().unwrap_or_default();
    let v = p.s("infovalue", "");
    if v.len() > 256 * 1024 {
        return Err(super::limit());
    }
    data.set(*field, text_string(&v));
    if let Ok(id) = doc.trailer.get(b"Info").and_then(Object::as_reference) {
        doc.set_object(id, data);
    } else {
        let id = doc.add_object(data);
        doc.trailer.set("Info", id);
    }
    Ok(())
}
pub(super) fn copy(src: &Document, dst: &mut Document) -> Result<()> {
    let info = metadata(src)?;
    let mut data = Dictionary::new();
    for (_, field) in FIELDS {
        if let Some(s) = value(src, info, field)? {
            data.set(field, text_string(&s));
        }
    }
    if !data.is_empty() {
        let id = dst.add_object(data);
        dst.trailer.set("Info", id);
    }
    Ok(())
}
