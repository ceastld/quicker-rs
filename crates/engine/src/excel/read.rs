use super::*;
use roxmltree::{Document, Node, ParsingOptions};
use std::io::{Cursor, Read};
use zip::ZipArchive;

struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    remaining: usize,
    run: &'a Control,
}
impl Package<'_> {
    fn xml(&mut self, path: &str) -> Result<String> {
        self.run.check()?;
        let file = self.zip.by_name(path).map_err(|_| invalid())?;
        if file.size() > self.remaining as u64 || file.is_symlink() {
            return Err(limit());
        }
        let mut reader = file.take(self.remaining as u64 + 1);
        let mut data = vec![];
        let mut buf = [0; 65536];
        loop {
            self.run.check()?;
            let n = reader.read(&mut buf).map_err(|_| invalid())?;
            if n == 0 {
                break;
            }
            self.remaining = self.remaining.checked_sub(n).ok_or_else(limit)?;
            data.extend_from_slice(&buf[..n]);
        }
        String::from_utf8(data).map_err(|_| invalid())
    }
}

fn parse(s: &str) -> Result<Document<'_>> {
    Document::parse_with_options(
        s,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 750_000,
            ..Default::default()
        },
    )
    .map_err(|_| invalid())
}
fn parts(s: &str) -> Result<HashMap<String, String>> {
    let doc = parse(s)?;
    let mut paths = HashMap::new();
    for item in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Relationship"))
    {
        if item.attribute("TargetMode") == Some("External") {
            continue;
        }
        let kind = item
            .attribute("Type")
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("");
        let key = match kind {
            "worksheet" => format!("sheet:{}", item.attribute("Id").ok_or_else(invalid)?),
            "styles" | "sharedStrings" => kind.to_owned(),
            _ => continue,
        };
        let name = item.attribute("Target").ok_or_else(invalid)?;
        if name.contains(['\\', ':']) || name.split('/').any(|p| p == "..") {
            return Err(invalid());
        }
        let path = if let Some(abs) = name.strip_prefix('/') {
            abs.to_owned()
        } else {
            format!("xl/{}", name.trim_start_matches("./"))
        };
        if paths.insert(key, path).is_some() {
            return Err(invalid());
        }
    }
    Ok(paths)
}

fn rich_text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|c| c.has_tag_name("t") && !c.ancestors().any(|a| a.has_tag_name("rPh")))
        .filter_map(|n| n.text())
        .collect()
}

fn formats(xml: &str) -> Result<Vec<String>> {
    let doc = parse(xml)?;
    let mut custom = HashMap::new();
    let mut formats = vec![];
    for item in doc.descendants().filter(|n| n.has_tag_name("numFmt")) {
        if let (Some(id), Some(code)) = (item.attribute("numFmtId"), item.attribute("formatCode")) {
            if code.len() > 512 {
                return Err(limit());
            }
            custom.insert(id, code);
        }
    }
    if let Some(xfs) = doc.descendants().find(|n| n.has_tag_name("cellXfs")) {
        for xf in xfs.children().filter(|n| n.has_tag_name("xf")) {
            if formats.len() > 65535 {
                return Err(limit());
            }
            let id = xf.attribute("numFmtId").unwrap_or("0");
            let fmt = custom.get(id).copied().unwrap_or(match id {
                "1" => "0",
                "2" => "0.00",
                "3" => "#,##0",
                "4" => "#,##0.00",
                "9" => "0%",
                "10" => "0.00%",
                "14" => "mm-dd-yy",
                "20" => "h:mm",
                "21" => "h:mm:ss",
                "22" => "m/d/yy h:mm",
                _ => "",
            });
            formats.push(fmt.to_owned());
        }
    }
    Ok(formats)
}

fn cell(node: Node<'_, '_>, strings: &[String], formats: &[String]) -> Result<Cell> {
    let v = node
        .children()
        .find(|n| n.has_tag_name("v"))
        .and_then(|n| n.text());
    let formula = node
        .children()
        .find(|n| n.has_tag_name("f"))
        .and_then(|n| n.text())
        .map(str::to_owned);
    let value = match (node.attribute("t").unwrap_or("n"), v) {
        ("inlineStr", _) => Value::String(rich_text(node)),
        (_, None) => Value::Null,
        ("s", Some(id)) => Value::String(
            strings
                .get(id.parse::<usize>().map_err(|_| invalid())?)
                .ok_or_else(invalid)?
                .clone(),
        ),
        ("b", Some(x)) => crate::value::boolean(&json!(x))?.into(),
        ("n", Some(x)) => crate::value::numeric(x.parse().map_err(|_| invalid())?)?,
        ("str" | "e" | "d", Some(x)) => x.into(),
        _ => return Err(invalid()),
    };
    let style = node
        .attribute("s")
        .unwrap_or("0")
        .parse::<usize>()
        .map_err(|_| invalid())?;
    let c = Cell {
        value,
        formula,
        format: formats.get(style).cloned().unwrap_or_default(),
    };
    c.validate()?;
    Ok(c)
}
fn read_sheet(
    book: &mut Book,
    index: usize,
    xml: &str,
    strings: &[String],
    formats: &[String],
    run: &Control,
) -> Result<()> {
    let doc = parse(xml)?;
    let root = doc.root_element();
    if !root.has_tag_name("worksheet") {
        return Err(invalid());
    }
    let sheet = &mut book.sheets[index];
    let mut next_row = 0;
    for node in root.descendants().filter(Node::is_element) {
        run.check()?;
        if node.has_tag_name("row") {
            let r = match node.attribute("r") {
                None => next_row,
                Some(raw) => raw
                    .parse::<u32>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .ok_or_else(invalid)?,
            };
            if r >= ROWS {
                return Err(invalid());
            }
            next_row = r + 1;
            let mut next_col = 0;
            for item in node.children().filter(|c| c.has_tag_name("c")) {
                let key = if let Some(s) = item.attribute("r") {
                    coord(s)?
                } else {
                    (r, next_col)
                };
                if key.0 != r || key.1 >= COLS {
                    return Err(invalid());
                }
                next_col = key.1 + 1;
                let value = cell(item, strings, formats)?;
                book.count += 1;
                book.bytes += value.cost();
                if book.count > MAX_CELLS || book.bytes > MAX_TEXT {
                    return Err(limit());
                }
                if sheet.cells.insert(key, value).is_some() {
                    return Err(invalid());
                }
            }
        } else if node.has_tag_name("mergeCell") {
            if sheet.merges.len() >= MAX_CELLS {
                return Err(limit());
            }
            sheet
                .merges
                .push(area(node.attribute("ref").ok_or_else(invalid)?)?);
        } else if node.has_tag_name("autoFilter") {
            sheet.filter = node.attribute("ref").map(area).transpose()?;
        } else if node.has_tag_name("pane") && node.attribute("state") == Some("frozen") {
            let split = |name| {
                node.attribute(name)
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            let pos = (split("ySplit"), split("xSplit"));
            if pos.0 < ROWS && pos.1 < COLS {
                sheet.freeze = Some(pos)
            }
        }
    }
    Ok(())
}

pub(super) fn load(bytes: &[u8], run: &Control) -> Result<Book> {
    let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if zip.len() > 4096 {
        return Err(limit());
    }
    let mut package = Package {
        zip,
        remaining: MAX_XML,
        run,
    };
    let parts = parts(&package.xml("xl/_rels/workbook.xml.rels")?)?;
    let data = package.xml("xl/workbook.xml")?;
    let doc = parse(&data)?;
    let mut strings = vec![];
    if let Some(path) = parts.get("sharedStrings") {
        let data = package.xml(path)?;
        let text = parse(&data)?;
        for item in text
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("si"))
        {
            if strings.len() >= MAX_CELLS {
                return Err(limit());
            }
            strings.push(rich_text(item))
        }
    }
    let styles = match parts.get("styles") {
        Some(path) => formats(&package.xml(path)?)?,
        None => vec![],
    };
    let mut book = Book::default();
    for sheet in doc.descendants().filter(|n| n.has_tag_name("sheet")) {
        let id = sheet
            .attributes()
            .find(|a| a.name() == "id")
            .ok_or_else(invalid)?
            .value();
        let idx = book.create(sheet.attribute("name").ok_or_else(invalid)?)?;
        let path = parts.get(&format!("sheet:{id}")).ok_or_else(invalid)?;
        read_sheet(&mut book, idx, &package.xml(path)?, &strings, &styles, run)?;
    }
    for item in doc.descendants().filter(|n| n.has_tag_name("definedName")) {
        if item.has_attribute("localSheetId") {
            continue;
        }
        if let (Some(name), Some(value)) = (item.attribute("name"), item.text()) {
            if book.names.len() >= 2048 || value.len() > 8192 {
                return Err(limit());
            }
            book.names.insert(name.to_owned(), value.to_owned());
        }
    }
    if book.sheets.is_empty() {
        return Err(invalid());
    }
    Ok(book)
}
