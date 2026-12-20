//! 受限方法表。所有成员均在 Rust 值上计算，不按名称反射或调用外部代码。
use super::*;
use crate::{Values, runtime::Params};

fn offset(v: &Value) -> Result<usize> {
    if !v.is_number() {
        return Err(Error::step("索引或长度必须是整数"));
    }
    usize::try_from(int(v)?).map_err(|_| Error::step("索引或长度超出范围"))
}

// .NET 字符串下标、Length、Substring、IndexOf 使用 UTF-16 码元。
// JSON 无法表示孤立代理项，截断代理对时明确报错。
fn slice(s: &str, start: usize, length: Option<usize>) -> Result<&str> {
    let invalid = || Error::step("子串越界或截断 UTF-16 代理对");
    let end = length
        .map(|n| start.checked_add(n).ok_or_else(invalid))
        .transpose()?;
    let mut units = 0;
    let mut from = None;
    for (i, c) in s.char_indices() {
        if units == start {
            from = Some(i)
        }
        if end == Some(units) {
            return Ok(&s[from.ok_or_else(invalid)?..i]);
        }
        units += c.len_utf16();
    }
    if end.is_some_and(|end| end != units) {
        return Err(invalid());
    }
    if units == start {
        from = Some(s.len())
    }
    Ok(&s[from.ok_or_else(invalid)?..])
}

pub(super) fn index(obj: &Value, key: &Value) -> Result<Value> {
    let missing = || Error::step("索引越界或键不存在");
    match obj {
        Value::Array(items) => items.get(offset(key)?).cloned().ok_or_else(missing),
        Value::String(s) => Ok(slice(s, offset(key)?, Some(1))?.into()),
        Value::Object(map) => map.get(&text(key)).cloned().ok_or_else(missing),
        _ => Err(missing()),
    }
}

fn join(separator: &str, items: &[Value]) -> Result<Value> {
    if items.len() > MAX_ITEMS {
        return Err(too_large());
    }
    let mut out = String::new();
    for (i, item) in items.iter().enumerate() {
        let separator = if i == 0 { "" } else { separator };
        let piece = text(item);
        if out.len() + separator.len() + piece.len() > MAX_TEXT {
            return Err(too_large());
        }
        out.push_str(separator);
        out.push_str(&piece);
    }
    Ok(out.into())
}
fn split(s: &str, separator: &str) -> Result<Value> {
    if s.len() > MAX_TEXT {
        return Err(too_large());
    }
    let mut parts = vec![];
    if separator.is_empty() {
        for c in s.chars() {
            if parts.len() == MAX_ITEMS {
                return Err(too_large());
            }
            parts.push(Value::String(c.to_string()));
        }
    } else {
        for part in s.split(separator) {
            if parts.len() == MAX_ITEMS {
                return Err(too_large());
            }
            parts.push(part.into());
        }
    }
    Ok(Value::Array(parts))
}

fn date(value: &str, property: &str, format: &str) -> Result<Value> {
    let fields = Values::from_iter([
        ("source".into(), "fromVar".into()),
        ("timevar".into(), value.into()),
        ("format".into(), format.into()),
    ]);
    crate::dates::execute("getcurrenttime", &Params(fields))?
        .into_iter()
        .find_map(|(k, v)| k.eq_ignore_ascii_case(property).then_some(v))
        .ok_or_else(|| Error::step("无法读取日期字段"))
}

fn formatted(v: &Value, format: &str) -> Result<Value> {
    if format.is_empty() {
        return Ok(text(v).into());
    }
    if let Some(s) = v.as_str() {
        return date(s, "strValue", format);
    }
    let bad = || Error::step("不支持的数字格式");
    let mut chars = format.chars();
    let kind = chars.next().ok_or_else(bad)?.to_ascii_lowercase();
    let places = if chars.as_str().is_empty() {
        if kind == 'd' { 1 } else { 2 }
    } else {
        chars
            .as_str()
            .parse::<usize>()
            .ok()
            .filter(|&n| n <= 32)
            .ok_or_else(bad)?
    };
    match kind {
        'd' => {
            let n = int(v)?;
            let prefix = if n < 0 { "-" } else { "" };
            Ok(format!("{prefix}{:0places$}", n.unsigned_abs()).into())
        }
        'f' => Ok(format!("{:.*}", places, number(v)?).into()),
        _ => Err(bad()),
    }
}

fn collection(obj: &Value, name: &str, args: &[Value]) -> Result<Option<Value>> {
    if let Some(map) = obj.as_object() {
        return Ok(Some(match (name, args) {
            ("keys", []) => Value::Array(map.keys().cloned().map(Value::from).collect()),
            ("values", []) => Value::Array(map.values().cloned().collect()),
            ("containskey" | "contains", [v]) => map.contains_key(&text(v)).into(),
            ("containsvalue", [v]) => map.values().any(|item| equal(item, v)).into(),
            ("getvalueordefault", [key] | [key, _]) => map
                .get(&text(key))
                .or_else(|| args.get(1))
                .cloned()
                .unwrap_or_default(),
            _ => return Ok(None),
        }));
    }
    let Some(items) = obj.as_array() else {
        return Ok(None);
    };
    let missing = || Error::step("列表没有匹配项");
    Ok(Some(match (name, args) {
        ("any", []) => Value::Bool(!items.is_empty()),
        ("contains", [v]) => items.iter().any(|item| equal(item, v)).into(),
        ("indexof", [v]) => items
            .iter()
            .position(|item| equal(item, v))
            .map_or((-1).into(), Value::from),
        ("lastindexof", [v]) => items
            .iter()
            .rposition(|item| equal(item, v))
            .map_or((-1).into(), Value::from),
        ("first", []) => items.first().cloned().ok_or_else(missing)?,
        ("last", []) => items.last().cloned().ok_or_else(missing)?,
        ("firstordefault", []) => items.first().cloned().unwrap_or_default(),
        ("lastordefault", []) => items.last().cloned().unwrap_or_default(),
        ("elementat", [v]) => index(obj, v)?,
        ("elementatordefault", [v]) => usize::try_from(int(v)?)
            .ok()
            .and_then(|i| items.get(i))
            .cloned()
            .unwrap_or_default(),
        ("skip" | "take", [v]) => {
            let n = usize::try_from(int(v)?.max(0))
                .unwrap_or(usize::MAX)
                .min(items.len());
            let (head, tail) = items.split_at(n);
            Value::Array(if name == "take" { head } else { tail }.to_vec())
        }
        ("sum" | "average", []) => {
            let mut sum = 0.;
            for item in items {
                sum += number(item)?
            }
            numeric(if name == "sum" {
                sum
            } else {
                sum / items.len() as f64
            })?
        }
        ("tolist" | "toarray", []) => obj.clone(),
        _ => return Ok(None),
    }))
}

pub(super) fn call(obj: Option<Value>, name: &str, args: &[Value]) -> Result<Value> {
    let unsupported = || Error::step(format!("不支持的表达式方法或参数 {name}"));
    if let Some(obj) = obj {
        if args.is_empty() && matches!(name, "length" | "count") {
            return Ok(match &obj {
                Value::Array(a) => a.len(),
                Value::Object(o) => o.len(),
                Value::String(s) => s.encode_utf16().count(),
                _ => return Err(unsupported()),
            }
            .into());
        }
        if let ("equals", [v]) = (name, args) {
            return Ok(equal(&obj, v).into());
        }
        if let ("tostring", [Value::String(fmt)]) = (name, args) {
            return formatted(&obj, fmt);
        }
        if let Some(value) = collection(&obj, name, args)? {
            return Ok(value);
        }
        let s = if let Value::String(s) = obj {
            s
        } else {
            text(&obj)
        };
        return Ok(match (name, args) {
            ("trim", []) => s.trim().into(),
            ("trimstart", []) => s.trim_start().into(),
            ("trimend", []) => s.trim_end().into(),
            ("trim" | "trimstart" | "trimend", [Value::String(chars)]) => {
                if chars.len() > 4096 {
                    return Err(too_large());
                }
                let set = chars.chars().collect::<std::collections::HashSet<char>>();
                let matches = |c| set.contains(&c);
                match name {
                    "trimstart" => s.trim_start_matches(matches),
                    "trimend" => s.trim_end_matches(matches),
                    _ => s.trim_matches(matches),
                }
                .into()
            }
            ("toupper" | "toupperinvariant", []) => s.to_uppercase().into(),
            ("tolower" | "tolowerinvariant", []) => s.to_lowercase().into(),
            ("tostring", []) => s.into(),
            ("contains", [v]) => s.contains(&text(v)).into(),
            ("startswith", [v]) => s.starts_with(&text(v)).into(),
            ("endswith", [v]) => s.ends_with(&text(v)).into(),
            ("indexof" | "lastindexof", [v]) => {
                let needle = text(v);
                let index = if name == "indexof" {
                    s.find(&needle)
                } else {
                    s.rfind(&needle)
                };
                index.map_or((-1).into(), |i| s[..i].encode_utf16().count().into())
            }
            ("replace", [from, to]) => replace(&s, &text(from), &text(to))?.into(),
            ("split", [v]) => split(&s, &text(v))?,
            ("substring", [start] | [start, _]) => {
                slice(&s, offset(start)?, args.get(1).map(offset).transpose()?)?.into()
            }
            ("padleft" | "padright", [width] | [width, _]) => {
                let n = offset(width)?;
                let ch = match args.get(1) {
                    None => " ",
                    Some(Value::String(c)) if c.encode_utf16().count() == 1 => c,
                    _ => return Err(unsupported()),
                };
                let n = n.saturating_sub(s.encode_utf16().count());
                if n > MAX_TEXT || s.len() + n * ch.len() > MAX_TEXT {
                    return Err(too_large());
                }
                let pad = ch.repeat(n);
                if name == "padleft" {
                    (pad + &s).into()
                } else {
                    (s + &pad).into()
                }
            }
            (
                "year" | "month" | "day" | "hour" | "minute" | "second" | "dayofweek" | "dayofyear",
                [],
            ) => date(&s, name, "")?,
            _ => return Err(unsupported()),
        });
    }
    match (name, args) {
        ("convert.toint32" | "convert.todouble", [v])
            if v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()) =>
        {
            Ok(0.into())
        }
        ("int.parse" | "int32.parse", [v]) => Ok(int(v)?.into()),
        ("double.parse" | "convert.todouble", [v]) => numeric(number(v)?),
        ("convert.toint32", [v]) => Ok(i32::try_from(int(v)?)
            .map_err(|_| Error::step("数字超出 Int32 范围"))?
            .into()),
        ("convert.toboolean", [v]) => Ok(boolean(v)?.into()),
        ("convert.tostring", [v]) => Ok(text(v).into()),
        ("string.isnullorempty", [v]) => Ok((v.is_null() || v == "").into()),
        ("string.isnullorwhitespace", [v]) => Ok(text(v).trim().is_empty().into()),
        ("string.equals", [a, b]) => Ok(equal(a, b).into()),
        ("string.join", [sep, Value::Array(items)]) => join(&text(sep), items),
        ("string.concat", [Value::Array(items)]) => join("", items),
        ("string.concat", items) => join("", items),
        ("math.max", [a, b]) => numeric(number(a)?.max(number(b)?)),
        ("math.min", [a, b]) => numeric(number(a)?.min(number(b)?)),
        ("math.pow", [a, b]) => numeric(number(a)?.powf(number(b)?)),
        ("math.abs", [a]) => numeric(number(a)?.abs()),
        ("math.ceiling", [a]) => numeric(number(a)?.ceil()),
        ("math.floor", [a]) => numeric(number(a)?.floor()),
        ("math.sqrt", [a]) => numeric(number(a)?.sqrt()),
        ("math.truncate", [a]) => numeric(number(a)?.trunc()),
        ("math.round", [a]) => numeric(number(a)?.round_ties_even()),
        ("math.round", [a, b]) => {
            let digits = int(b)?;
            if !(0..=15).contains(&digits) {
                return Err(unsupported());
            }
            let scale = 10_f64.powi(digits as i32);
            let x = number(a)?;
            let scaled = x * scale;
            numeric(if scaled.abs() >= 2_f64.powi(52) {
                x
            } else {
                scaled.round_ties_even() / scale
            })
        }
        _ => Err(unsupported()),
    }
}
