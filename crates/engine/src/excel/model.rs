use super::*;
use crate::value::{boolean, number, numeric, text};

pub(super) type Coord = (u32, u32);
pub(super) type Area = (Coord, Coord);
pub(super) const ROWS: u32 = 1_048_576;
pub(super) const COLS: u32 = 16_384;
pub(super) const MAX_CELLS: usize = 100_000;
pub(super) const MAX_TEXT: usize = 16 * 1024 * 1024;

pub(super) fn address((row, col): Coord) -> String {
    let mut letters = String::new();
    let mut n = col + 1;
    while n > 0 {
        n -= 1;
        letters.insert(0, (b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    format!("{letters}{}", row + 1)
}
pub(super) fn coord(s: &str) -> Result<Coord> {
    let bad = || Error::step("无效的 Excel 单元格地址");
    let s = s.trim().trim_start_matches('$');
    let split = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    if !(1..=3).contains(&split) {
        return Err(bad());
    }
    let col = s.as_bytes()[..split].iter().fold(0u32, |col, c| {
        col * 26 + u32::from(c.to_ascii_uppercase() - b'A' + 1)
    });
    let row = s[split..]
        .trim_start_matches('$')
        .parse::<u32>()
        .map_err(|_| bad())?;
    if !(1..=ROWS).contains(&row) || col > COLS {
        return Err(bad());
    }
    Ok((row - 1, col - 1))
}

pub(super) fn position(p: &Params) -> Result<Coord> {
    let raw = p.s("celladdress", "");
    if !raw.is_empty() {
        return coord(&raw);
    }
    let (r, c) = (p.i("rowindex", 0)?, p.i("cellindex", 0)?);
    if !(0..ROWS as i64).contains(&r) || !(0..COLS as i64).contains(&c) {
        return Err(Error::step("行列序号超出工作表范围"));
    }
    Ok((r as u32, c as u32))
}

pub(super) fn area(raw: &str) -> Result<Area> {
    let (a, b) = if let Some((a, b)) = raw.split_once(':') {
        (coord(a)?, coord(b)?)
    } else if raw.contains(',') {
        let nums = raw
            .split(',')
            .map(|s| s.trim().parse::<u32>())
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| invalid())?;
        let [r0, r1, c0, c1] = nums.as_slice() else {
            return Err(invalid());
        };
        ((*r0, *c0), (*r1, *c1))
    } else {
        let one = coord(raw)?;
        (one, one)
    };
    if a.0 > b.0 || a.1 > b.1 || b.0 >= ROWS || b.1 >= COLS {
        return Err(Error::step("无效的单元格范围"));
    }
    Ok((a, b))
}
pub(super) fn range_string((from, to): Area) -> String {
    format!("{}:{}", address(from), address(to))
}

#[derive(Default, Clone)]
pub(super) struct Cell {
    pub value: Value,
    pub formula: Option<String>,
    pub format: String,
}
impl Cell {
    pub fn new(value: Value, kind: &str, format: &str) -> Result<Self> {
        let mut formula = None;
        let value = match kind {
            "Blank" => Value::Null,
            "String" => text(&value).into(),
            "Boolean" => boolean(&value)?.into(),
            "Numeric" => numeric(number(&value)?)?,
            "Formula" => {
                let expression = text(&value);
                let expr = expression.strip_prefix('=').unwrap_or(&expression);
                if expr.trim().is_empty() || expr.encode_utf16().count() > 8192 {
                    return Err(Error::step("无效的公式"));
                }
                formula = Some(expr.to_owned());
                Value::Null
            }
            "" if value.is_array() || value.is_object() => text(&value).into(),
            "" => value,
            _ => return Err(Error::step("未知单元格类型")),
        };
        let cell = Self {
            value,
            formula,
            format: format.into(),
        };
        cell.validate()?;
        Ok(cell)
    }
    pub fn validate(&self) -> Result<()> {
        for s in [
            self.value.as_str().unwrap_or(""),
            self.formula.as_deref().unwrap_or(""),
            &self.format,
        ] {
            if s.encode_utf16().count() > 32767
                || s.chars().any(|c| {
                    matches!(c, '\u{fffe}' | '\u{ffff}')
                        || c < ' ' && !matches!(c, '\t' | '\n' | '\r')
                })
            {
                return Err(Error::step("单元格文本过长或含非法 XML 字符"));
            }
        }
        if self.format.len() > 512 {
            return Err(limit());
        }
        Ok(())
    }
    pub fn cost(&self) -> usize {
        crate::value::size(&self.value)
            + self.formula.as_ref().map_or(0, String::len)
            + self.format.len()
    }
    pub fn output(&self, at: Coord) -> Values {
        let kind = if self.formula.is_some() {
            "Formula"
        } else {
            match self.value {
                Value::Null => "Blank",
                Value::Number(_) => "Numeric",
                Value::Bool(_) => "Boolean",
                _ => "String",
            }
        };
        let displayed = if self.value.is_null() {
            self.formula.clone().unwrap_or_default()
        } else {
            text(&self.value)
        };
        object(
            json!({"cellAddress":address(at),"hasValue":kind!="Blank","cellType":kind,
            "cellValue":self.value,"cellTextValue":displayed,"cellFormula":self.formula.as_deref().unwrap_or(""),
            "cellDataFormatString":if self.format.is_empty(){"General"}else{&self.format}}),
        )
    }
}
#[derive(Default)]
pub(super) struct Sheet {
    pub name: String,
    pub cells: BTreeMap<Coord, Cell>,
    pub merges: Vec<Area>,
    pub filter: Option<Area>,
    pub freeze: Option<Coord>,
}
impl Sheet {
    pub fn info(&self, row: Option<u32>) -> Values {
        let mut cols = self
            .cells
            .keys()
            .filter(|(r, _)| row.is_none_or(|n| *r == n))
            .map(|(_, c)| *c as i32);
        let first = cols.clone().min().unwrap_or(-1);
        let last = cols.next_back().unwrap_or(-1);
        let max = cols.max().unwrap_or(-1).max(last);
        object(json!({"firstRow":self.cells.keys().next().map_or(0,|p|p.0),
            "lastRow":self.cells.keys().next_back().map_or(0,|p|p.0),"firstCellNum":first,
            "lastCellNum":if row.is_none(){max}else{last},"maxColumnNum":max}))
    }
}
#[derive(Default)]
pub(super) struct Book {
    pub sheets: Vec<Sheet>,
    pub names: BTreeMap<String, String>,
    pub count: usize,
    pub bytes: usize,
}
impl Book {
    pub fn index(&self, selector: &str) -> Option<usize> {
        let i = if selector.is_empty() {
            Some(0)
        } else {
            selector.parse::<usize>().ok()
        };
        i.filter(|&idx| idx < self.sheets.len())
            .or_else(|| self.by_name(selector))
    }
    pub fn by_name(&self, name: &str) -> Option<usize> {
        let key = name.to_lowercase();
        self.sheets
            .iter()
            .position(|s| s.name.to_lowercase() == key)
    }
    pub fn create(&mut self, name: &str) -> Result<usize> {
        if self.sheets.len() >= 128 {
            return Err(limit());
        }
        let index = self.sheets.len();
        let name = if name.is_empty() {
            (1..)
                .map(|i| format!("Sheet{i}"))
                .find(|s| self.by_name(s).is_none())
                .unwrap()
        } else {
            name.to_owned()
        };
        if name.trim().is_empty()
            || name.encode_utf16().count() > 31
            || name.contains([':', '\\', '/', '?', '*', '[', ']'])
            || name.starts_with('\'')
            || name.ends_with('\'')
            || name.chars().any(char::is_control)
            || self.by_name(&name).is_some()
        {
            return Err(Error::step("工作表名称无效或重复"));
        }
        self.sheets.push(Sheet {
            name,
            ..Default::default()
        });
        Ok(index)
    }
    pub fn update(&mut self, i: usize, changes: BTreeMap<Coord, Cell>) -> Result<()> {
        let sheet = &mut self.sheets[i];
        let mut count = self.count;
        let mut bytes = self.bytes;
        for (&key, cell) in &changes {
            if key.0 >= ROWS || key.1 >= COLS {
                return Err(Error::step("数据超出工作表范围"));
            }
            if let Some(prev) = sheet.cells.get(&key) {
                bytes -= prev.cost()
            } else {
                count += 1
            }
            bytes += cell.cost();
        }
        if count > MAX_CELLS || bytes > MAX_TEXT {
            return Err(limit());
        }
        self.count = count;
        self.bytes = bytes;
        sheet.cells.extend(changes);
        Ok(())
    }
    pub fn info(&self, id: &str, sheet: Option<usize>) -> Values {
        let mut out = object(
            json!({"workbook":{"book":id},"numberOfSheets":self.sheets.len(),
            "worksheetNameList":self.sheets.iter().map(|s|&s.name).collect::<Vec<_>>(),
            "names":json!(self.names).to_string()}),
        );
        if let Some(i) = sheet {
            out.insert("sheet".into(), json!({"book":id,"index":i}));
            out.extend(self.sheets[i].info(None));
        }
        out
    }
}
