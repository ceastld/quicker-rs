//! 内存表格按对象数组传递。先在副本上完成操作，成功的变更才通过 @table 写回。
use crate::{
    Error, Result, Value, Values,
    runtime::Params,
    value::{list, size, text},
};
use regex::Regex;
use std::{cmp::Ordering, collections::HashSet, sync::LazyLock};

const MAX_DATA: usize = 32 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 4096;

fn too_large() -> Error {
    Error::new("LIMIT", "表格行列或数据量超出限制")
}
fn validate(rows: &[Value]) -> Result<()> {
    if rows.len() > MAX_ROWS || rows.iter().map(size).sum::<usize>() > MAX_DATA {
        return Err(too_large());
    }
    if !rows.iter().all(Value::is_object) {
        return Err(Error::step("表格需要对象数组"));
    }
    Ok(())
}
fn names(rows: &[Value]) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut keys = vec![];
    for row in rows {
        for k in row.as_object().unwrap().keys() {
            if seen.insert(k) {
                if keys.len() >= MAX_COLUMNS {
                    return Err(too_large());
                }
                keys.push(k.clone());
            }
        }
    }
    Ok(keys)
}
fn check_key(key: &str, columns: &[String]) -> Result<()> {
    if !columns.iter().any(|c| c == key) {
        return Err(Error::step(format!("未知列 {key}")));
    }
    Ok(())
}
fn column_list(input: &str, columns: &[String]) -> Result<Vec<String>> {
    let mut keys = Vec::new();
    for key in input
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        check_key(key, columns)?;
        if keys.len() >= MAX_COLUMNS {
            return Err(too_large());
        }
        keys.push(key.to_owned());
    }
    if keys.is_empty() {
        return Err(Error::step("缺少列名"));
    }
    Ok(keys)
}
fn delimiter(p: &Params) -> Result<char> {
    let value = p.s("csvdelimiter", ",");
    if value == "\\t" {
        return Ok('\t');
    }
    let mut chars = value.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !matches!(c, '"' | '\r' | '\n') => Ok(c),
        _ => Err(Error::step("CSV 分隔符需要一个字符")),
    }
}

fn parse_csv(input: &str, sep: char) -> Result<Vec<Value>> {
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    let mut columns = Vec::<String>::new();
    let mut rows = vec![];
    let mut bytes = 0;
    while chars.peek().is_some() {
        let mut row = Vec::new();
        loop {
            let mut field = String::new();
            if chars.next_if_eq(&'"').is_some() {
                loop {
                    match chars.next() {
                        Some('"') if chars.next_if_eq(&'"').is_some() => field.push('"'),
                        Some('"') => break,
                        Some(c) => field.push(c),
                        None => return Err(Error::step("CSV 引号未闭合")),
                    }
                }
            } else {
                while let Some(c) = chars.next_if(|&c| c != sep && !matches!(c, '\r' | '\n')) {
                    field.push(c);
                }
            }
            row.push(field);
            if row.len() > MAX_COLUMNS {
                return Err(too_large());
            }
            match chars.next() {
                Some(c) if c == sep => continue,
                Some('\r') => {
                    chars.next_if_eq(&'\n');
                    break;
                }
                Some('\n') | None => break,
                _ => return Err(Error::step("CSV 引号后存在多余字符")),
            }
        }
        if columns.is_empty() {
            let mut seen = HashSet::new();
            if row.iter().any(|k| k.is_empty() || !seen.insert(k)) {
                return Err(Error::step("CSV 表头为空或重复"));
            }
            columns = row;
        } else {
            if row.len() != columns.len() {
                return Err(Error::step("CSV 字段数与表头不一致"));
            }
            bytes += columns
                .iter()
                .zip(&row)
                .map(|(k, v)| 64 + k.len() + v.len())
                .sum::<usize>();
            if bytes > MAX_DATA || rows.len() >= MAX_ROWS {
                return Err(too_large());
            }
            rows.push(Value::Object(
                columns
                    .iter()
                    .cloned()
                    .zip(row.into_iter().map(Value::String))
                    .collect(),
            ));
        }
    }
    if columns.is_empty() {
        return Err(Error::step("CSV 缺少表头"));
    }
    Ok(rows)
}

fn write_csv(rows: &[Value], columns: &[String], sep: char) -> Result<String> {
    let mut out = String::new();
    for i in 0..=rows.len() {
        if i != 0 {
            out.push_str("\r\n");
        }
        for (j, key) in columns.iter().enumerate() {
            if j != 0 {
                out.push(sep);
            }
            let value;
            let s = if i == 0 {
                key
            } else {
                value = text(&rows[i - 1][key]);
                &value
            };
            if s.contains([sep, '"', '\n', '\r']) {
                out.push('"');
                out.push_str(&s.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(s);
            }
            if out.len() > MAX_DATA {
                return Err(too_large());
            }
        }
    }
    Ok(out)
}

struct Filter {
    key: String,
    op: String,
    expected: Value,
}
impl Filter {
    fn parse(input: &str, columns: &[String]) -> Result<Option<Self>> {
        if input.trim().is_empty() {
            return Ok(None);
        }
        // 只解释单列比较。列名可带方括号，字符串可用两个单引号转义。
        static COMPARISON: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"(?i)^\s*(?:\[([^\]]+)\]|([\p{L}0-9_]+))\s*(<>|!=|<=|>=|=|<|>)\s*('(?:''|[^'])*'|-?[0-9]+(?:\.[0-9]+)?|true|false|null)\s*$"
        ).unwrap()
        });
        let cap = COMPARISON
            .captures(input)
            .ok_or_else(|| Error::step("筛选只支持单列与文本、数值、布尔或 null 比较"))?;
        let key = cap.get(1).or_else(|| cap.get(2)).unwrap().as_str();
        check_key(key, columns)?;
        let raw = &cap[4];
        let expected = if raw.starts_with('\'') {
            Value::String(raw[1..raw.len() - 1].replace("''", "'"))
        } else {
            serde_json::from_str(&raw.to_ascii_lowercase())
                .map_err(|_| Error::step("筛选值无效"))?
        };
        Ok(Some(Self {
            key: key.to_owned(),
            op: cap[3].to_owned(),
            expected,
        }))
    }
    fn matches(&self, row: &Value) -> bool {
        let value = &row[&self.key];
        let ordering = match (&self.expected, value) {
            (Value::Number(n), v) => {
                let actual = v
                    .as_f64()
                    .or_else(|| v.as_str()?.trim().parse::<f64>().ok());
                actual.and_then(|a| a.partial_cmp(&n.as_f64()?))
            }
            (Value::String(b), Value::String(a)) => Some(a.cmp(b)),
            (Value::Bool(b), Value::Bool(a)) => Some(a.cmp(b)),
            (Value::Null, Value::Null) => Some(Ordering::Equal),
            _ => None,
        };
        match self.op.as_str() {
            "=" => ordering == Some(Ordering::Equal),
            "!=" | "<>" => ordering != Some(Ordering::Equal),
            "<" => ordering == Some(Ordering::Less),
            ">" => ordering == Some(Ordering::Greater),
            "<=" => ordering.is_some_and(Ordering::is_le),
            ">=" => ordering.is_some_and(Ordering::is_ge),
            _ => false,
        }
    }
}

fn compare(a: &Value, b: &Value) -> Ordering {
    // 混合类型固定顺序，保证排序比较关系的传递性。
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Null => 0,
            Value::Bool(_) => 1,
            Value::Number(_) => 2,
            Value::String(_) => 3,
            _ => 4,
        }
    }
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a
            .as_f64()
            .partial_cmp(&b.as_f64())
            .unwrap_or(Ordering::Equal),
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        _ => rank(a).cmp(&rank(b)),
    }
}
fn selected(table: &[Value], columns: &[String], p: &Params) -> Result<Vec<usize>> {
    let filter = Filter::parse(&p.s("filterexpression", ""), columns)?;
    let mut indices: Vec<_> = (0..table.len())
        .filter(|&i| filter.as_ref().is_none_or(|f| f.matches(&table[i])))
        .collect();
    let sort = p.s("sort", "");
    if !sort.trim().is_empty() {
        let mut keys = vec![];
        for part in sort.split(',').map(str::trim) {
            let (key, desc) = match part.rsplit_once(char::is_whitespace) {
                Some((s, dir)) if dir.eq_ignore_ascii_case("asc") => (s.trim_end(), false),
                Some((s, dir)) if dir.eq_ignore_ascii_case("desc") => (s.trim_end(), true),
                _ => (part, false),
            };
            let key = key
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or(key);
            check_key(key, columns)?;
            if keys.len() >= 64 {
                return Err(too_large());
            }
            keys.push((key, desc));
        }
        indices.sort_by(|&a, &b| {
            for &(key, desc) in &keys {
                let cmp = compare(&table[a][key], &table[b][key]);
                if !cmp.is_eq() {
                    return if desc { cmp.reverse() } else { cmp };
                }
            }
            Ordering::Equal
        });
    }
    Ok(indices)
}

fn row_data(p: &Params) -> Result<Values> {
    match p.val("rowdata") {
        Value::Object(fields) => Ok(fields),
        Value::String(s) => serde_json::from_str(&s).map_err(|_| Error::step("行数据必须是词典")),
        _ => Err(Error::step("行数据必须是词典")),
    }
}

pub(crate) fn execute(p: &Params) -> Result<Values> {
    let mut table = list(p.val("table"))?;
    validate(&table)?;
    let operation = p.s("type", "info");
    let mut columns = names(&table)?;
    let mut out = Values::new();
    let mut rows = vec![];
    let mut changed = true;
    let affected;
    match operation.as_str() {
        "importCsv" | "importJson" => {
            let input = p.s("datatext", "");
            if input.len() > MAX_DATA {
                return Err(too_large());
            }
            rows = if operation == "importCsv" {
                parse_csv(&input, delimiter(p)?)?
            } else {
                serde_json::from_str(input.trim_start_matches('\u{feff}'))
                    .map_err(|_| Error::step("表格 JSON 需要对象数组"))?
            };
            validate(&rows)?;
            if p.b("clearoldrows", true)? {
                table.clear();
            }
            affected = rows.len();
            table.extend_from_slice(&rows);
        }
        "addRow" => {
            let row = Value::Object(row_data(p)?);
            table.push(row.clone());
            rows.push(row);
            affected = 1;
        }
        "clear" => {
            affected = table.len();
            table.clear();
        }
        "deleteColumns" => {
            let input = p.s("deletecolumns", "");
            let spec = input.trim();
            let keep = spec.starts_with('!');
            let keys = if spec == "*" {
                columns.clone()
            } else {
                column_list(spec.strip_prefix('!').unwrap_or(spec), &columns)?
            };
            let keys: HashSet<_> = keys.into_iter().collect();
            for row in &mut table {
                row.as_object_mut()
                    .unwrap()
                    .retain(|name, _| keys.contains(name) == keep);
            }
            affected = table.len();
        }
        "info" | "select" | "update" | "deleteRows" | "export_text" => {
            let indices = selected(&table, &columns, p)?;
            affected = indices.len();
            changed = matches!(operation.as_str(), "update" | "deleteRows");
            if operation == "update" {
                let updates = row_data(p)?;
                let bytes = updates
                    .iter()
                    .map(|(k, v)| 64 + k.len() + size(v))
                    .sum::<usize>();
                if bytes.saturating_mul(affected) > MAX_DATA {
                    return Err(too_large());
                }
                for &i in &indices {
                    table[i].as_object_mut().unwrap().extend(updates.clone());
                }
                validate(&table)?;
            }
            if operation == "export_text" {
                let wanted = p.s("exportcolumns", "");
                if !wanted.trim().is_empty() {
                    columns = column_list(&wanted, &columns)?;
                }
                let row_cost = columns.iter().map(|c| 64 + c.len()).sum::<usize>();
                if row_cost.saturating_mul(affected) > MAX_DATA {
                    return Err(too_large());
                }
                rows = indices
                    .iter()
                    .map(|&i| {
                        Value::Object(
                            columns
                                .iter()
                                .map(|k| (k.clone(), table[i][k].clone()))
                                .collect(),
                        )
                    })
                    .collect();
                out.insert(
                    "csvExportData".into(),
                    write_csv(&rows, &columns, delimiter(p)?)?.into(),
                );
                out.insert(
                    "jsonExportData".into(),
                    serde_json::to_string(&rows)
                        .map_err(|_| Error::step("JSON 导出失败"))?
                        .into(),
                );
            } else {
                rows = indices.iter().map(|&i| table[i].clone()).collect();
                if operation == "deleteRows" {
                    let mut remove = vec![false; table.len()];
                    for i in indices {
                        remove[i] = true;
                    }
                    let mut flags = remove.into_iter();
                    table.retain(|_| !flags.next().unwrap());
                }
            }
        }
        _ => return Err(Error::step(format!("不支持的表格操作 {operation}"))),
    }
    out.insert("rowCount".into(), table.len().into());
    if changed {
        validate(&table)?;
        columns = names(&table)?;
        out.insert("@table".into(), Value::Array(table));
    }
    out.insert("affectedRowCount".into(), affected.into());
    out.insert("firstRow".into(), rows.first().cloned().unwrap_or_default());
    out.insert("rows".into(), Value::Array(rows));
    out.insert("columns".into(), columns.into());
    Ok(out)
}
