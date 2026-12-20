use super::{Inputs, decode, unpack};
use crate::{Error, Result, Value, Values, files};
use chrono::{DateTime, NaiveDateTime, Utc};
use exif::{In, Tag};
use image::GenericImageView;
use std::io::Cursor;

fn date(exif: &exif::Exif, tag: Tag) -> Option<String> {
    let exif::Value::Ascii(fields) = &exif.get_field(tag, In::PRIMARY)?.value else {
        return None;
    };
    let text = std::str::from_utf8(fields.first()?).ok()?.trim();
    let local = NaiveDateTime::parse_from_str(text, "%Y:%m:%d %H:%M:%S").ok()?;
    Some(local.format("%Y-%m-%dT%H:%M:%S").to_string())
}

fn fallback(p: &Inputs, path: Option<&str>) -> Result<String> {
    let min = "0001-01-01T00:00:00Z".to_string();
    let Some(path) = path else { return Ok(min) };
    let file = files::metadata(p.dir()?, path)?;
    let time = match p.s("missingexifdatefallback", "creationTime") {
        "creationTime" => file.created(),
        "lastWriteTime" | "modifiedTime" => file.modified(),
        "minValue" | "minTime" | "none" => return Ok(min),
        _ => return Err(Error::step("未知的图片日期回退方式")),
    };
    Ok(time
        .map(|t| DateTime::<Utc>::from(t).to_rfc3339())
        .unwrap_or(min))
}

fn raw_value(value: &exif::Value) -> Value {
    match value {
        exif::Value::Byte(v) => v.clone().into(),
        exif::Value::Ascii(v) => v
            .iter()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect::<Vec<_>>()
            .into(),
        exif::Value::Short(v) => v.clone().into(),
        exif::Value::Long(v) => v.clone().into(),
        exif::Value::SShort(v) => v.clone().into(),
        exif::Value::SLong(v) => v.clone().into(),
        exif::Value::Rational(v) => v
            .iter()
            .map(|r| [r.num, r.denom])
            .collect::<Vec<_>>()
            .into(),
        exif::Value::SRational(v) => v
            .iter()
            .map(|r| [r.num, r.denom])
            .collect::<Vec<_>>()
            .into(),
        exif::Value::Undefined(v, _) => v.clone().into(),
        _ => format!("{value:?}").into(),
    }
}

pub(super) fn read(p: &Inputs) -> Result<Values> {
    let (bytes, path) = match p.s("sourcetype", "var") {
        "var" => (unpack(p.s("bmpvar", ""))?, None),
        "file" => {
            let path = p.s("bmpfile", "");
            (p.read(path)?, Some(path))
        }
        _ => return Err(Error::step("图片来源应为变量或文件")),
    };
    let (image, format) = decode(&bytes)?;
    let (mut width, mut height) = image.dimensions();
    let mut degree = 0;
    let mut taken = None;
    let mut other = None;
    let mut data = Values::new();
    let mut raw = Values::new();
    if let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(&bytes)) {
        let orientation = exif
            .get_field(Tag::Orientation, In::PRIMARY)
            .and_then(|f| f.value.get_uint(0));
        degree = match orientation {
            Some(3 | 4) => 180,
            Some(6 | 7) => 90,
            Some(5 | 8) => 270,
            _ => 0,
        };
        if degree % 180 != 0 && p.flag("autorotate", false)? {
            std::mem::swap(&mut width, &mut height);
        }
        taken = date(&exif, Tag::DateTimeOriginal);
        other = date(&exif, Tag::DateTime);
        let mut total = 0;
        for field in exif.fields().filter(|f| f.ifd_num == In::PRIMARY) {
            // 避免将大型厂商私有二进制数据展开为数百万个 JSON 值。
            if let exif::Value::Undefined(v, _) = &field.value
                && v.len() > 64 * 1024
            {
                continue;
            }
            let text = field.display_value().with_unit(&exif).to_string();
            let value = raw_value(&field.value);
            total += text.len() + crate::value::size(&value);
            if total > 8 * 1024 * 1024 {
                return Err(Error::new("LIMIT", "图片元数据过大"));
            }
            data.insert(field.tag.to_string(), text.into());
            raw.insert(field.tag.to_string(), value);
        }
    }
    let missing = taken.is_none();
    let timestamp = match taken.or(other) {
        Some(t) => t,
        None => fallback(p, path)?,
    };
    Ok(Values::from_iter([
        ("width".into(), width.into()),
        ("height".into(), height.into()),
        ("rotateDegree".into(), degree.into()),
        ("dateTimeOriginal".into(), timestamp.into()),
        ("isTakenDateTimeEmpty".into(), missing.into()),
        ("exifData".into(), Value::Object(data)),
        ("rawExifData".into(), Value::Object(raw)),
        (
            "fileTypeFromData".into(),
            format!("{format:?}").to_uppercase().into(),
        ),
    ]))
}
