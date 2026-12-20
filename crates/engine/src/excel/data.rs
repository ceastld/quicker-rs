use super::*;
use crate::value::{convert, text};

type Changes = BTreeMap<Coord, Cell>;

fn mapping(raw: &str, rows: &[Value]) -> Result<Vec<(String, String)>> {
    let mut columns = vec![];
    if raw.trim().is_empty() {
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            for key in row
                .as_object()
                .ok_or_else(|| Error::step("表格的每一行应为对象"))?
                .keys()
            {
                if seen.insert(key) {
                    columns.push((key.clone(), key.clone()))
                }
            }
        }
    } else {
        for field in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
            let (key, title) = field.split_once([':', '=', '\t']).unwrap_or((field, field));
            if !rows.iter().any(|row| row.get(key.trim()).is_some()) {
                return Err(Error::step("字段映射找不到对应列"));
            }
            columns.push((key.trim().to_owned(), title.trim().to_owned()));
        }
    }
    Ok(columns)
}
pub(super) fn table(p: &Params, books: &HashMap<String, Book>, run: &Control) -> Result<Changes> {
    let (row, col) = position(p)?;
    let source =
        p.0.get("sourcedata")
            .ok_or_else(|| Error::step("请指定表格源数据"))?;
    let mut changes = BTreeMap::new();
    if source.is_object() && source.get("book").is_some() {
        let book = books.get(reference(source)?).ok_or_else(missing)?;
        let sheet = book.sheets.get(sheet_id(source)?).ok_or_else(missing)?;
        for (&(r, c), cell) in &sheet.cells {
            run.check()?;
            changes.insert((row + r, col + c), cell.clone());
        }
        return Ok(changes);
    }
    let rows = convert("table", source.clone())?;
    let rows = rows.as_array().ok_or_else(invalid)?;
    let columns = mapping(&p.s("columnmapping", ""), rows)?;
    let title = p.b("writetitlerow", true)?;
    let height = rows.len() + usize::from(title);
    if columns.len() > COLS as usize || height > ROWS as usize || columns.len() * height > MAX_CELLS
    {
        return Err(limit());
    }
    let mut bytes = 0;
    for (c, (key, label)) in columns.into_iter().enumerate() {
        let at = col + c as u32;
        if title {
            changes.insert((row, at), Cell::new(label.into(), "String", "")?);
        }
        for (r, record) in rows.iter().enumerate() {
            run.check()?;
            let cell = Cell::new(record.get(&key).cloned().unwrap_or_default(), "", "")?;
            bytes += cell.cost();
            if bytes > MAX_TEXT {
                return Err(limit());
            }
            changes.insert((row + r as u32 + u32::from(title), at), cell);
        }
    }
    Ok(changes)
}

pub(super) fn replace(sheet: &Sheet, p: &Params, run: &Control) -> Result<Changes> {
    let dict = convert("dict", p.val("replacedict"))?;
    let delimiters = p.s("replaceprefixsuffix", "{{\r\n}}");
    let (start, end) = delimiters
        .split_once('\n')
        .ok_or_else(|| Error::step("请分两行指定占位符前后缀"))?;
    let start = start.trim_end_matches('\r');
    let mut changes = BTreeMap::new();
    let mut bytes = 0;
    let fields = dict
        .as_object()
        .ok_or_else(invalid)?
        .iter()
        .map(|(k, v)| (format!("{start}{k}{end}"), v))
        .collect::<Vec<_>>();
    for (&at, cell) in &sheet.cells {
        if cell.formula.is_some() {
            continue;
        }
        let Some(original) = cell.value.as_str() else {
            continue;
        };
        let mut value = Value::from(original);
        for (placeholder, replacement) in &fields {
            run.check()?;
            if original == placeholder {
                value = (*replacement).clone();
                break;
            }
            if let Some(current) = value.as_str()
                && current.contains(placeholder)
            {
                value = crate::value::replace(current, placeholder, &text(replacement))?.into()
            }
        }
        if value != cell.value {
            let updated = Cell::new(value, "", &cell.format)?;
            bytes += updated.cost();
            if bytes > MAX_TEXT {
                return Err(limit());
            }
            changes.insert(at, updated);
        }
    }
    Ok(changes)
}

pub(super) fn extract(book: &Book, index: usize, p: &Params, run: &Control) -> Result<Values> {
    let mut dict = Values::new();
    let mut budget = MAX_CELLS as u64;
    let mut bytes = 0;
    for line in p
        .s("readdatamap", "")
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        run.check()?;
        let (key, rule) = line
            .split_once([':', '：'])
            .ok_or_else(|| Error::step("每行应为 字段:[表名]A1"))?;
        let key = key.trim();
        if key.is_empty() || dict.contains_key(key) {
            return Err(Error::step("提取字段为空或重复"));
        }
        let rule = rule.trim();
        let (idx, reference) = if let Some(raw) = rule.strip_prefix('[') {
            let (name, rest) = raw
                .split_once(']')
                .ok_or_else(|| Error::step("缺少工作表结束括号"))?;
            (
                book.index(name.trim())
                    .ok_or_else(|| Error::step("指定工作表不存在"))?,
                rest,
            )
        } else {
            (index, rule)
        };
        let sheet = &book.sheets[idx];
        let ((r, c), (end_r, end_c)) = area(reference)?;
        budget = budget
            .checked_sub(u64::from(end_r - r + 1) * u64::from(end_c - c + 1))
            .ok_or_else(limit)?;
        let mut lookup = |key| {
            let v = sheet
                .cells
                .get(&key)
                .map_or(Value::Null, |cell| cell.value.clone());
            bytes += crate::value::size(&v);
            if bytes > MAX_TEXT {
                return Err(limit());
            }
            Ok(v)
        };
        let extracted = if (r, c) == (end_r, end_c) {
            lookup((r, c))?
        } else {
            let mut rows = vec![];
            for row in r..=end_r {
                run.check()?;
                rows.push(Value::Array(
                    (c..=end_c)
                        .map(|col| lookup((row, col)))
                        .collect::<Result<_>>()?,
                ))
            }
            Value::Array(rows)
        };
        dict.insert(key.to_owned(), extracted);
    }
    if dict.is_empty() {
        return Err(Error::step("缺少 readDataMap 提取规则"));
    }
    Ok(Values::from_iter([(
        "dictData".into(),
        Value::Object(dict),
    )]))
}
