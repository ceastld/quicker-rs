use crate::{Error, Result, Value, Values};
pub fn size(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len(),
        Value::Array(a) => a.iter().map(|v| 32 + size(v)).sum(),
        Value::Object(m) => m.iter().map(|(k, v)| 64 + k.len() + size(v)).sum(),
        _ => 8,
    }
}
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_owned(),
        Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join("\r\n"),
        _ => v.to_string(),
    }
}
pub fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
        .ok_or_else(|| Error::step("需要有限数值"))
}
pub fn numeric(n: f64) -> Result<Value> {
    if !n.is_finite() {
        return Err(Error::step("计算结果不是有限数值"));
    }
    if n.fract() == 0. && n.abs() <= 9_007_199_254_740_991.0 {
        Ok(Value::from(n as i64))
    } else {
        Ok(Value::from(n))
    }
}
pub fn int(v: &Value) -> Result<i64> {
    numeric(number(v)?)?
        .as_i64()
        .ok_or_else(|| Error::step("需要安全范围内的整数"))
}
pub fn boolean(v: &Value) -> Result<bool> {
    match text(v).trim().to_ascii_lowercase().as_str() {
        "1" | "true" => Ok(true),
        "0" | "false" | "" => Ok(false),
        _ => Err(Error::step("需要布尔值")),
    }
}
pub fn list(v: Value) -> Result<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a),
        Value::Null => Ok(vec![]),
        Value::String(s) if s.is_empty() => Ok(vec![]),
        Value::String(s) if s.trim_start().starts_with('[') => {
            serde_json::from_str(&s).map_err(|_| Error::step("无效的 JSON 列表"))
        }
        Value::String(s) => Ok(s
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .split('\n')
            .map(Value::from)
            .collect()),
        _ => Err(Error::step("需要列表")),
    }
}
pub fn convert(ty: &str, v: Value) -> Result<Value> {
    let empty = v.is_null() || v == "";
    Ok(match ty {
        "0" | "text" | "9" | "enum" => text(&v).into(),
        "1" | "number" => {
            if empty {
                0.into()
            } else {
                numeric(number(&v)?)?
            }
        }
        "12" | "integer" => {
            if empty {
                0.into()
            } else {
                int(&v)?.into()
            }
        }
        "2" | "boolean" => boolean(&v)?.into(),
        "3" | "image" => match v {
            Value::Null => Value::Null,
            Value::String(_) if empty => Value::Null,
            Value::String(_) => v,
            _ => return Err(Error::step("图片变量需要 data URL 或 Base64 文本")),
        },
        "7" | "keyboard" | "8" | "mouse" | "11" | "form" | "14" | "formfordict" => v,
        "6" | "datetime" => {
            if empty {
                Value::Null
            } else {
                crate::dates::canonical(&text(&v))?.into()
            }
        }
        "4" | "list" => Value::Array(list(v)?),
        "13" | "table" => {
            let a = list(v)?;
            if !a.iter().all(Value::is_object) {
                return Err(Error::step("表格需要对象数组"));
            }
            Value::Array(a)
        }
        "10" | "dict" => {
            if empty {
                Value::Object(Values::new())
            } else if v.is_object() {
                v
            } else {
                Value::Object(serde_json::from_str(&text(&v)).map_err(|_| Error::step("需要词典"))?)
            }
        }
        "98" | "99" | "any" | "object" => v,
        _ => return Err(Error::invalid(format!("尚不支持变量类型 {ty}"))),
    })
}
pub fn read(vars: &Values, param: &str, name: &str) -> Result<Value> {
    if name == "quicker_in_param" {
        return Ok(param.into());
    }
    if let Some(value) = vars.get(name) {
        return Ok(value.clone());
    }
    if let Some((parent, key)) = name.split_once('.')
        && let Some(value) = vars.get(parent).and_then(|d| d.get(key))
    {
        return Ok(value.clone());
    }
    Err(Error::step(format!("未声明的变量 {name}")))
}
pub fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                other => {
                    out.push('\\');
                    out.extend(other);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn replace(s: &str, from: &str, to: &str) -> Result<String> {
    if from.is_empty() {
        return Err(Error::step("查找内容为空"));
    }
    if to.len() > from.len() && s.matches(from).count().saturating_mul(to.len()) > 8 * 1024 * 1024 {
        return Err(Error::new("LIMIT", "替换结果过长"));
    }
    Ok(s.replace(from, to))
}
