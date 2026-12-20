//! XSSF 数据读写。工作簿引用仅在当前动作的 Resources 内有效。
//! 只处理表格数据、公式文本、数字格式及部分布局，不运行公式、宏或外部链接。
mod data;
mod model;
mod read;
mod write;
use crate::{Error, Result, Value, Values, files, native::Control, runtime::Params};
use model::*;
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

const MAX_XML: usize = 64 * 1024 * 1024;
const MAX_FILE: usize = 16 * 1024 * 1024;
fn invalid() -> Error {
    Error::step("工作簿格式不受支持或 XLSX 数据损坏")
}
fn limit() -> Error {
    Error::new("LIMIT", "超过工作簿容量上限")
}
fn missing() -> Error {
    Error::step("请传入本次动作创建或打开的工作簿或工作表对象")
}
fn object(v: Value) -> Values {
    let Value::Object(out) = v else {
        unreachable!()
    };
    out
}
fn load(root: Option<&Path>, path: &str, run: &Control) -> Result<Book> {
    run.check()?;
    let root = root.ok_or_else(|| Error::new("PERMISSION", "读取工作簿需要工作区授权"))?;
    let bytes = files::read_bytes(root, path, MAX_FILE as u64)?;
    read::load(&bytes, run)
}

#[derive(Default)]
pub(crate) struct Session {
    books: HashMap<String, Book>,
}

fn reference(v: &Value) -> Result<&str> {
    v.get("book").and_then(Value::as_str).ok_or_else(missing)
}
fn sheet_id(v: &Value) -> Result<usize> {
    v.get("index")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(missing)
}

impl Session {
    fn register(&mut self, book: Book) -> Result<Values> {
        if self.books.len() >= 8 {
            return Err(limit());
        }
        let id = format!("{:032x}", rand::random::<u128>());
        let out = book.info(&id, (!book.sheets.is_empty()).then_some(0));
        self.books.insert(id, book);
        Ok(out)
    }
    pub(crate) fn execute(
        &mut self,
        p: &Params,
        root: Option<&Path>,
        writable: bool,
        run: &Control,
    ) -> Result<Values> {
        run.check()?;
        let op = p.s("operation", "");
        let ty = p.s("filetype", "XSSF");
        if !ty.is_empty() && !ty.eq_ignore_ascii_case("XSSF") {
            return Err(Error::step("仅支持 XSSF 工作簿 (.xlsx)"));
        }
        let path = p.s("filepath", "");
        if matches!(op.as_str(), "save" | "load" | "readData")
            && !path.is_empty()
            && !path.to_ascii_lowercase().ends_with(".xlsx")
        {
            return Err(Error::step("请选择 .xlsx 工作簿"));
        }
        let name = p.s("sheetname", "");
        match op.as_str() {
            "newWorkbook" => {
                let mut book = Book::default();
                if !name.is_empty() {
                    book.create(&name)?;
                }
                let names = p.s("names", "");
                if !names.is_empty() {
                    book.names = serde_json::from_str(&names)
                        .map_err(|_| Error::step("名称数据应为名称和引用组成的 JSON 对象"))?;
                    if book.names.len() > 2048
                        || book.names.iter().any(|(k, v)| {
                            k.len() > 255
                                || v.len() > 8192
                                || k.chars().chain(v.chars()).any(char::is_control)
                        })
                    {
                        return Err(invalid());
                    }
                }
                return self.register(book);
            }
            "load" => return self.register(load(root, &path, run)?),
            "readData" if !path.is_empty() => {
                return data::extract(&load(root, &path, run)?, 0, p, run);
            }
            _ => {}
        }
        let sheet = p.0.get("worksheet").filter(|v| !v.is_null() && *v != "");
        let handle =
            p.0.get("workbook")
                .filter(|v| !v.is_null() && *v != "")
                .or(sheet)
                .ok_or_else(missing)?;
        let id = reference(handle)?;
        if let Some(s) = sheet
            && reference(s)? != id
        {
            return Err(missing());
        }
        let book = self.books.get(id).ok_or_else(missing)?;
        if op == "save" {
            let root = root
                .filter(|_| writable)
                .ok_or_else(|| Error::new("PERMISSION", "保存工作簿需要工作区写入授权"))?;
            let bytes = write::save(book, run)?;
            run.check()?;
            files::write_new(root, true, &path, &bytes)?;
            return Ok(Values::new());
        }
        let selector = p.s("sheetindex", "");
        let found = if let Some(s) = sheet {
            Some(sheet_id(s)?).filter(|&i| i < book.sheets.len())
        } else if !name.is_empty() {
            book.by_name(&name)
        } else {
            book.index(&selector)
        };
        if matches!(op.as_str(), "createSheet" | "getSheet") {
            let book = self.books.get_mut(id).ok_or_else(missing)?;
            let index = if op == "createSheet" {
                book.create(&name)?
            } else if let Some(i) = found {
                i
            } else if p.b("createsheetifnotexist", false)? {
                let title = if !name.is_empty() {
                    &name
                } else if let Ok(i) = selector.parse::<usize>() {
                    if i != book.sheets.len() {
                        return Err(Error::step("仅可按连续序号创建工作表"));
                    }
                    ""
                } else {
                    &selector
                };
                book.create(title)?
            } else {
                return Err(Error::step("工作表不存在"));
            };
            return Ok(book.info(id, Some(index)));
        }
        let index = found.ok_or_else(|| Error::step("工作表不存在"))?;
        let ws = &book.sheets[index];
        let mut out = Values::new();
        let changes = match op.as_str() {
            "readData" => return data::extract(book, index, p, run),
            "getRow" => return Ok(ws.info(Some(position(p)?.0))),
            "getCell" => {
                let at = position(p)?;
                return Ok(ws.cells.get(&at).unwrap_or(&Cell::default()).output(at));
            }
            "getCellByValue" => {
                let value = p.s("cellvalue", "");
                let addresses: Vec<_> = ws
                    .cells
                    .iter()
                    .filter(|(_, c)| crate::value::text(&c.value) == value)
                    .map(|(&key, _)| address(key))
                    .collect();
                return Ok(object(
                    json!({"hasValue":!addresses.is_empty(),"cellAddress":addresses.first(),"cellAddressList":addresses}),
                ));
            }
            "setCell" => {
                if !p.s("celllink", "").is_empty() {
                    return Err(Error::step("暂不支持单元格超链接"));
                }
                let at = position(p)?;
                let format = p.s("dataformat", "");
                let cell = Cell::new(p.val("cellvalue"), &p.s("celltype", ""), &format)?;
                out = cell.output(at);
                BTreeMap::from([(at, cell)])
            }
            "writeData" => data::table(p, &self.books, run)?,
            "batchReplace" => data::replace(ws, p, run)?,
            "mergeCells" | "autoFilter" | "freezePane" => {
                let ws = &mut self.books.get_mut(id).ok_or_else(missing)?.sheets[index];
                if op == "freezePane" {
                    let at = position(p)?;
                    ws.freeze = (at != (0, 0)).then_some(at);
                } else {
                    let bounds = area(&p.s("cellrange", ""))?;
                    if op == "autoFilter" {
                        ws.filter = Some(bounds)
                    } else {
                        let (a, b) = bounds;
                        if a == b
                            || ws
                                .merges
                                .iter()
                                .any(|&(c, d)| a.0 <= d.0 && a.1 <= d.1 && b.0 >= c.0 && b.1 >= c.1)
                        {
                            return Err(Error::step("合并区域无效或重叠"));
                        }
                        if ws.merges.len() >= MAX_CELLS {
                            return Err(limit());
                        }
                        ws.merges.push(bounds);
                    }
                }
                return Ok(out);
            }
            _ => return Err(Error::step(format!("尚不支持 Excel 操作 {op}"))),
        };
        run.check()?;
        let book = self.books.get_mut(id).ok_or_else(missing)?;
        book.update(index, changes)?;
        Ok(out)
    }
}
