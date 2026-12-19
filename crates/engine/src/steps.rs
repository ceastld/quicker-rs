use crate::{
    Error, Event, Result, Value, Values,
    model::Step,
    runtime::{Params, Run},
    value::*,
};
use fancy_regex::{Regex, RegexBuilder};
use std::{collections::HashSet, path::Path};

fn regex(p: &Params, pattern: &str) -> Result<Regex> {
    if pattern.len() > 16384 {
        return Err(Error::new("LIMIT", "正则表达式过长"));
    }
    RegexBuilder::new(pattern)
        .case_insensitive(p.b("ignorecase", false)?)
        .multi_line(p.b("multiline", false)?)
        .dot_matches_new_line(p.b("singleline", false)?)
        .backtrack_limit(200_000)
        .build()
        .map_err(|e| Error::step(format!("正则表达式无效 · {e}")))
}
fn prepared<'a>(step: &'a Step, p: &Params, pattern: &str) -> Result<std::borrow::Cow<'a, Regex>> {
    use std::borrow::Cow;
    if [
        "pattern",
        "old",
        "useregex",
        "escapeold",
        "ignorecase",
        "singleline",
        "multiline",
    ]
    .iter()
    .any(|key| {
        step.args
            .get(*key)
            .is_some_and(|x| !matches!(x, crate::expr::Expr::Const(_)))
    }) {
        return regex(p, pattern).map(Cow::Owned);
    }
    if step.regex.get().is_none() {
        let _ = step.regex.set(regex(p, pattern)?);
    }
    Ok(Cow::Borrowed(step.regex.get().unwrap()))
}
fn extract(run: &Run, step: &Step, p: &Params, out: &mut Values) -> Result<()> {
    if p.b("righttoleft", false)? {
        return Err(Error::step("尚不支持从右向左匹配"));
    }
    let re = prepared(step, p, &p.s("pattern", ""))?;
    let s = p.s("data", "");
    let mode = p.i("getgroup", 0)?;
    let mut found = vec![];
    let mut groups: [Vec<Value>; 5] = Default::default();
    let mut matched = false;
    for row in re.captures_iter(s.as_str()) {
        run.check()?;
        let row = row.map_err(|e| Error::step(e.to_string()))?;
        matched = true;
        if mode == 1 {
            found.extend(
                row.iter()
                    .skip(1)
                    .map(|m| Value::from(m.map_or("", |m| m.as_str()))),
            );
            break;
        }
        if found.len() >= 100_000 {
            return Err(Error::new("LIMIT", "正则匹配项过多"));
        }
        found.push(Value::from(row.get(0).unwrap().as_str()));
        if mode == 2 {
            for (i, group) in groups.iter_mut().enumerate() {
                group.push(row.get(i + 1).map_or("", |m| m.as_str()).into());
            }
        }
    }
    if !matched {
        return Err(Error::step("没有匹配项"));
    }
    for (i, group) in groups.into_iter().enumerate() {
        out.insert(
            format!("match{}", i + 1),
            if mode == 2 {
                Value::Array(group)
            } else {
                found.get(i).cloned().unwrap_or_else(|| "".into())
            },
        );
    }
    out.insert("matches".into(), Value::Array(found));
    Ok(())
}

fn compare(p: &Params, strings: bool) -> Result<bool> {
    let (mut x, mut y) = (p.s("param1", ""), p.s("param2", ""));
    if strings && !p.b("case", false)? {
        x = x.to_lowercase();
        y = y.to_lowercase();
    }
    let ord = if strings {
        x.cmp(&y)
    } else {
        number(&p.val("param1"))?
            .partial_cmp(&number(&p.val("param2"))?)
            .unwrap()
    };
    Ok(match p.s("type", ">").as_str() {
        "=" | "==" => ord.is_eq(),
        "!=" => ord.is_ne(),
        ">" => ord.is_gt(),
        ">=" => ord.is_ge(),
        "<" => ord.is_lt(),
        "<=" => ord.is_le(),
        "contains" => x.contains(&y),
        "startsWith" => x.starts_with(&y),
        "endsWith" => x.ends_with(&y),
        _ => return Err(Error::step("不支持的比较方式")),
    })
}
fn separator(p: &Params) -> Result<String> {
    let s = p.s("separator", ",");
    Ok(if p.b("escapeseparator", false)? {
        unescape(&s)
    } else {
        s
    })
}
fn string_process(p: &Params) -> Result<String> {
    let s = p.s("data", "");
    Ok(match p.s("method", "").as_str() {
        "trim" => s.trim().into(),
        "trimStart" => s.trim_start().into(),
        "trimEnd" => s.trim_end().into(),
        "toUpper" => s.to_uppercase(),
        "toLower" => s.to_lowercase(),
        "removeEmptyLine" => s
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\r\n"),
        "length" => s.encode_utf16().count().to_string(),
        "reverse" => s.chars().rev().collect(),
        _ => return Err(Error::step("不支持的文本处理方式")),
    })
}

fn list_op(p: &Params, out: &mut Values) -> Result<()> {
    let mut items = list(p.val("list"))?;
    let mut result = None;
    let mut mutate = true;
    let key = p.s("type", "none");
    match key.as_str() {
        "distinct" => {
            let mut seen = HashSet::new();
            items.retain(|v| seen.insert(v.to_string()));
            mutate = false;
        }
        "append" => items.push(p.val("item")),
        "reverse" => items.reverse(),
        "clear" => items.clear(),
        "remove" => {
            if let Some(i) = items.iter().position(|v| *v == p.val("item")) {
                items.remove(i);
            }
        }
        "sortAsc" | "sortDesc" => {
            items.sort_by_cached_key(text);
            if key == "sortDesc" {
                items.reverse();
            }
            mutate = false;
        }
        "getAt" | "setAt" | "removeAt" => {
            let pos = p.i("pos", 0)? as usize;
            if pos >= items.len() {
                return Err(Error::step("列表位置越界"));
            }
            match key.as_str() {
                "getAt" => {
                    result = Some(items[pos].clone());
                    mutate = false;
                }
                "setAt" => items[pos] = p.val("item"),
                _ => {
                    items.remove(pos);
                }
            }
        }
        "indexOf" => {
            let at = items
                .iter()
                .position(|v| *v == p.val("item"))
                .map_or(-1, |n| n as i64);
            out.insert("index".into(), at.into());
            mutate = false;
        }
        "none" => mutate = false,
        _ => return Err(Error::step(format!("不支持的列表操作 {key}"))),
    }
    out.insert("length".into(), items.len().into());
    out.insert("isEmpty".into(), items.is_empty().into());
    if mutate {
        out.insert("@list".into(), Value::Array(items.clone()));
    }
    out.insert("value".into(), result.unwrap_or(Value::Array(items)));
    Ok(())
}

fn dict_op(p: &Params, out: &mut Values) -> Result<()> {
    let Value::Object(mut map) = p.val("dict") else {
        return Err(Error::step("需要词典"));
    };
    let key = p.s("key", "");
    let op = p.s("type", "");
    match op.as_str() {
        "set" | "setOriginValue" => {
            map.insert(
                key,
                if op == "set" {
                    p.s("value", "").into()
                } else {
                    p.val("value")
                },
            );
        }
        "get" => {
            out.insert(
                "value".into(),
                map.get(&key)
                    .cloned()
                    .unwrap_or_else(|| p.val("defaultvalue")),
            );
        }
        "clear" => map.clear(),
        "remove" => {
            map.remove(&key);
        }
        "keyList" => {
            out.insert(
                "value".into(),
                Value::Array(map.keys().map(|k| Value::from(k.as_str())).collect()),
            );
        }
        _ => return Err(Error::step("不支持的词典操作")),
    }
    out.insert("@dict".into(), Value::Object(map));
    Ok(())
}

fn select(root: &Value, path: &str) -> Result<Value> {
    let mut many = path.starts_with("list:");
    let path = path.strip_prefix("list:").unwrap_or(path);
    let mut rest = path.strip_prefix('$').unwrap_or(path);
    let mut items = vec![root];
    let invalid = || Error::step(format!("JSON 路径无效或未命中 {path}"));
    while !rest.is_empty() {
        let (key, bracket) = if let Some(part) = rest.strip_prefix('[') {
            let (key, next) = part.split_once(']').ok_or_else(invalid)?;
            rest = next;
            (key, true)
        } else {
            rest = rest.strip_prefix('.').unwrap_or(rest);
            let n = rest.find(['.', '[']).unwrap_or(rest.len());
            let (key, next) = rest.split_at(n);
            rest = next;
            (key, false)
        };
        if key.is_empty() {
            return Err(invalid());
        }
        let mut result = vec![];
        for item in items {
            if bracket && key == "*" {
                many = true;
                match item {
                    Value::Array(a) => result.extend(a),
                    Value::Object(m) => result.extend(m.values()),
                    _ => return Err(invalid()),
                }
            } else if bracket && key.chars().all(|c| c.is_ascii_digit()) {
                result.push(
                    item.get(key.parse::<usize>().map_err(|_| invalid())?)
                        .ok_or_else(invalid)?,
                );
            } else {
                result.push(
                    item.get(key.trim_matches(['\'', '"']))
                        .ok_or_else(invalid)?,
                );
            }
        }
        items = result;
    }
    if many {
        Ok(Value::Array(items.into_iter().cloned().collect()))
    } else {
        items.first().cloned().cloned().ok_or_else(invalid)
    }
}

fn csv(rows: &[Value]) -> String {
    fn quote(s: &str) -> String {
        if s.contains([',', '\r', '\n', '"']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.into()
        }
    }
    let mut keys = vec![];
    for row in rows {
        if let Some(map) = row.as_object() {
            for k in map.keys() {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
    }
    let mut lines = vec![keys.iter().map(|k| quote(k)).collect::<Vec<_>>().join(",")];
    for row in rows {
        lines.push(
            keys.iter()
                .map(|k| quote(&text(&row[*k])))
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    lines.join("\r\n")
}
pub fn execute(run: &mut Run, step: &Step, p: &Params, param: &str) -> Result<Values> {
    let mut out = Values::new();
    let output = match step.op.as_str() {
        "textcounter" | "charinfo" | "numberprocess" | "color" | "enc" | "newguid"
        | "randomnum" => return crate::data::execute(&step.op, p),
        "getcurrenttime" | "computetime" => return crate::dates::execute(&step.op, p),
        "waitclipboardchange" => {
            let seq = run.host.clipboard_sequence()?;
            let seconds = p.i("maxwaitseconds", 5)?;
            if !(1..=3600).contains(&seconds) {
                return Err(Error::step("等待秒数应为 1 至 3600"));
            }
            for _ in 0..seconds * 50 {
                run.wait(20)?;
                if run.host.clipboard_sequence()? != seq {
                    return Ok(out);
                }
            }
            return Err(Error::step("剪贴板未发生变化"));
        }
        "getwindowtitle"
        | "getactiveprocessinfo"
        | "getsysinfo"
        | "getfolderpath"
        | "gentempfilepath"
        | "msgbox"
        | "playsound"
        | "getclipboardfiles" => {
            let result = run.host.desktop(&step.op, &p.0)?;
            for (key, _) in &step.outputs {
                if !matches!(key.as_str(), "issuccess" | "errormessage")
                    && !result.keys().any(|k| k.eq_ignore_ascii_case(key))
                {
                    return Err(Error::step(format!("此宿主尚未提供输出 {key}")));
                }
            }
            return Ok(result);
        }
        "assign" => Some(p.val("input")),
        "compute" => Some(p.val("expression")),
        "numcompare" | "strcompare" => {
            out.insert("value".into(), compare(p, step.op == "strcompare")?.into());
            None
        }
        "regexextract" => {
            extract(run, step, p, &mut out)?;
            None
        }
        "splitstring" => {
            let data = p.s("data", "");
            let sep = separator(p)?;
            let remove = p.b("removeempty", true)?;
            let items = if data.is_empty() {
                vec![]
            } else if sep.is_empty() {
                vec![data.into()]
            } else {
                data.split(&sep)
                    .filter(|v| !remove || !v.is_empty())
                    .map(Value::from)
                    .collect()
            };
            Some(Value::Array(items))
        }
        "joinlist" => {
            let parts = list(p.val("list"))?;
            let sep = separator(p)?;
            if parts.len().saturating_mul(sep.len()) > 8 * 1024 * 1024 {
                return Err(Error::new("LIMIT", "连接结果过长"));
            }
            Some(parts.iter().map(text).collect::<Vec<_>>().join(&sep).into())
        }
        "strreplace" => {
            let input = p.s("input", "");
            let mut old = p.s("old", "");
            let mut new = p.s("new", "");
            if p.b("escapeold", false)? {
                old = unescape(&old);
            }
            if p.b("replaceescapes", true)? {
                new = unescape(&new);
            }
            if p.s("type", "single") != "single" {
                return Err(Error::step("尚不支持批量替换"));
            }
            let use_regex = p.b("useregex", false)?;
            let result = if use_regex || p.b("ignorecase", false)? {
                let pattern = if use_regex {
                    old
                } else {
                    fancy_regex::escape(&old).into_owned()
                };
                let re = prepared(step, p, &pattern)?;
                let mut result = String::new();
                let mut pos = 0;
                for row in re.captures_iter(input.as_str()) {
                    run.check()?;
                    let row = row.map_err(|e| Error::step(e.to_string()))?;
                    let found = row.get(0).unwrap();
                    result.push_str(&input[pos..found.start()]);
                    if use_regex {
                        row.expand(&new, &mut result);
                    } else {
                        result.push_str(&new);
                    }
                    if result.len() > 8 * 1024 * 1024 {
                        return Err(Error::new("LIMIT", "替换结果过长"));
                    }
                    pos = found.end();
                }
                result.push_str(&input[pos..]);
                result
            } else {
                replace(&input, &old, &new)?
            };
            Some(result.into())
        }
        "stringprocess" => Some(string_process(p)?.into()),
        "formatstring" => {
            let format = p.s("formatstring", "{0}");
            let mut result = String::new();
            let mut rest = format.as_str();
            while let Some((left, tail)) = rest.split_once('{') {
                result.push_str(left);
                let (key, next) = tail
                    .split_once('}')
                    .ok_or_else(|| Error::step("格式串缺少 }"))?;
                if !matches!(key, "0" | "1" | "2" | "3" | "4") {
                    return Err(Error::step("不支持的格式项"));
                }
                result.push_str(&p.s(&format!("p{key}"), ""));
                rest = next;
                if result.len() > 8 * 1024 * 1024 {
                    return Err(Error::new("LIMIT", "格式化结果过长"));
                }
            }
            result.push_str(rest);
            Some(result.into())
        }
        "listoperations" => {
            list_op(p, &mut out)?;
            None
        }
        "jsonextract" => {
            let raw = p.val("data");
            let data = if let Some(s) = raw.as_str() {
                serde_json::from_str(s).map_err(|_| Error::step("无法解析 JSON"))?
            } else {
                raw
            };
            for i in 0..5 {
                let key = format!("v{i}");
                if step.outputs.iter().any(|(k, _)| k == &key) {
                    let path = p.s(&format!("p{i}"), "");
                    if !path.is_empty() {
                        out.insert(key, select(&data, &path)?);
                    }
                }
            }
            out.insert("rootToken".into(), data);
            None
        }
        "dictoperations" => {
            dict_op(p, &mut out)?;
            None
        }
        "getselectedtext" | "getclipboardtext" => {
            if !p
                .s("format", "UnicodeText")
                .eq_ignore_ascii_case("UnicodeText")
            {
                return Err(Error::step("仅支持 UnicodeText"));
            }
            let value = if step.op == "getclipboardtext" {
                run.host.clipboard()?
            } else if p.b("useactionparam", false)? && !param.is_empty() {
                param.into()
            } else {
                run.host.selection()?
            };
            Some(if p.b("trim", false)? {
                value.trim().into()
            } else {
                value.into()
            })
        }
        "writeclipboard" => {
            let text = match p
                .s(
                    "type",
                    if p.0.contains_key("text") {
                        "text"
                    } else {
                        "auto"
                    },
                )
                .as_str()
            {
                "clear" => String::new(),
                "text" => p.s("text", ""),
                "auto" => p.s("input", ""),
                _ => return Err(Error::step("仅支持文本剪贴板")),
            };
            run.emit(Event::Clipboard { text })?;
            None
        }
        "outputtext" => {
            let mut text = p.s("content", "");
            if p.b("appendreturn", false)? {
                text.push('\n');
            }
            run.emit(Event::Text {
                text,
                method: p.s("method", "paste"),
            })?;
            None
        }
        "sendkeys" => {
            run.emit(Event::SendKeys {
                keys: p.s("keys", ""),
            })?;
            None
        }
        "openurl" => {
            run.emit(Event::OpenUrl {
                url: p.s("url", ""),
            })?;
            None
        }
        "notify" => {
            run.emit(Event::Notify {
                title: p.s("title", ""),
                message: p.s("msg", ""),
                level: p.s("type", "Info"),
            })?;
            None
        }
        "log" => {
            run.emit(Event::Log {
                message: p.s("message", ""),
            })?;
            None
        }
        "fileoperation" if p.s("type", "") == "enumFiles" => {
            let files = run
                .host
                .files(&p.s("path", ""), &p.s("searchpattern", "*"))?;
            out.insert("files".into(), files.into());
            None
        }
        "pathextraction" => {
            let raw = p.s("path", "");
            let path = Path::new(&raw);
            out.insert(
                "name".into(),
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
                    .into(),
            );
            out.insert(
                "extension".into(),
                path.extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
                    .into(),
            );
            None
        }
        "checkpathexists" => {
            out = run.host.file_info(&p.s("path", ""))?;
            None
        }
        "tableoperation" => {
            let mut rows = list(p.val("table"))?;
            match p.s("type", "").as_str() {
                "addRow" => {
                    let row = p.val("rowdata");
                    if !row.is_object() {
                        return Err(Error::step("行数据必须是词典"));
                    }
                    rows.push(row);
                    out.insert("@table".into(), Value::Array(rows.clone()));
                }
                "export_text" => {
                    out.insert("csvExportData".into(), csv(&rows).into());
                }
                _ => return Err(Error::step("不支持的表格操作")),
            }
            out.insert("rowCount".into(), rows.len().into());
            None
        }
        _ => {
            return Err(Error::new(
                "UNSUPPORTED_STEP",
                format!("不支持的操作 {}", step.op),
            ));
        }
    };
    if let Some(value) = output {
        out.insert("output".into(), value);
    }
    Ok(out)
}
