use super::*;
use encoding_rs::GBK;
use std::io::Write;

const TEXT_LIMIT: u64 = 16 * 1024 * 1024;

fn invalid() -> Error {
    Error::step("文本编码不受支持，或文件数据与编码不符")
}

fn bom(bytes: &[u8]) -> Option<(&'static str, &[u8])> {
    for (encoding, marker) in [
        ("utf-32", &b"\xff\xfe\0\0"[..]),
        ("utf-32be", b"\0\0\xfe\xff"),
        ("utf-8", b"\xef\xbb\xbf"),
        ("utf-16", b"\xff\xfe"),
        ("utf-16be", b"\xfe\xff"),
    ] {
        if let Some(rest) = bytes.strip_prefix(marker) {
            return Some((encoding, rest));
        }
    }
    None
}

fn decode(bytes: &[u8], encoding: &str) -> Result<String> {
    let (encoding, bytes) = bom(bytes).unwrap_or((encoding, bytes));
    Ok(match encoding {
        "utf-16" | "utf-16le" | "utf-16be" => {
            let (chunks, rest) = bytes.as_chunks::<2>();
            if !rest.is_empty() {
                return Err(invalid());
            }
            let words = chunks.iter().map(|&w| {
                if encoding.ends_with("be") {
                    u16::from_be_bytes(w)
                } else {
                    u16::from_le_bytes(w)
                }
            });
            char::decode_utf16(words)
                .collect::<std::result::Result<String, _>>()
                .map_err(|_| invalid())?
        }
        "utf-32" | "utf-32be" => {
            let (chunks, rest) = bytes.as_chunks::<4>();
            if !rest.is_empty() {
                return Err(invalid());
            }
            chunks
                .iter()
                .map(|&w| {
                    char::from_u32(if encoding.ends_with("be") {
                        u32::from_be_bytes(w)
                    } else {
                        u32::from_le_bytes(w)
                    })
                    .ok_or_else(invalid)
                })
                .collect::<Result<_>>()?
        }
        "auto" | "default" | "gb2312" | "gbk" => {
            if encoding == "auto"
                && let Ok(s) = std::str::from_utf8(bytes)
            {
                return Ok(s.to_owned());
            }
            GBK.decode_without_bom_handling_and_without_replacement(bytes)
                .ok_or_else(invalid)?
                .into_owned()
        }
        "us-ascii" | "ascii" if !bytes.is_ascii() => return Err(invalid()),
        "us-ascii" | "ascii" | "utf-8" | "utf8" | "" => std::str::from_utf8(bytes)
            .map_err(|_| invalid())?
            .to_owned(),
        _ => return Err(invalid()),
    })
}

fn encode(content: &str, encoding: &str, first: bool, utf8_bom: bool) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    match encoding {
        "utf-16" | "utf-16le" | "utf-16be" => {
            for word in first
                .then_some(0xfeff)
                .into_iter()
                .chain(content.encode_utf16())
            {
                bytes.extend(if encoding.ends_with("be") {
                    word.to_be_bytes()
                } else {
                    word.to_le_bytes()
                });
            }
        }
        "utf-32" => {
            for ch in first
                .then_some('\u{feff}')
                .into_iter()
                .chain(content.chars())
            {
                bytes.extend((ch as u32).to_le_bytes());
            }
        }
        "us-ascii" | "ascii" if content.is_ascii() => bytes.extend(content.as_bytes()),
        "default" | "gb2312" | "gbk" => {
            let (encoded, _, lossy) = GBK.encode(content);
            if lossy {
                return Err(invalid());
            }
            return Ok(encoded.into_owned());
        }
        "utf-8" | "utf8" | "" => {
            if first && utf8_bom {
                bytes.extend(b"\xef\xbb\xbf")
            }
            bytes.extend(content.as_bytes());
        }
        _ => return Err(invalid()),
    }
    Ok(bytes)
}

pub(super) fn read(root: &Path, p: &Params) -> Result<Values> {
    let bytes = read_bytes(root, &p.s("path", ""), TEXT_LIMIT)?;
    Ok(match p.s("type", "text").as_str() {
        "text" | "" => Values::from_iter([(
            "txt".into(),
            decode(&bytes, &p.s("encoding", "utf-8").to_ascii_lowercase())?.into(),
        )]),
        "image" => Values::from_iter([("image".into(), crate::images::image_data(&bytes)?.into())]),
        _ => return Err(Error::step("不支持的文件格式")),
    })
}

pub(super) fn write(ws: &Workspace, p: &Params) -> Result<Values> {
    let path = ws.resolve(&p.s("filepath", ""))?;
    let mut content = p.s("content", "");
    if content.len() as u64 > TEXT_LIMIT {
        return Err(limit_err());
    }
    let eol = match p.s("newlinechars", "").to_ascii_lowercase().as_str() {
        "" => None,
        "lf" | "\\n" | "\n" => Some("\n"),
        "cr" | "\\r" | "\r" => Some("\r"),
        "crlf" | "\\r\\n" | "\r\n" => Some("\r\n"),
        _ => return Err(Error::step("未知换行符")),
    };
    if let Some(newline) = eol {
        content = content
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', newline);
    }
    if p.b("addnewline", false)? {
        content.push_str(eol.unwrap_or("\r\n"))
    }
    let existing = inspect(&path)?;
    if existing.is_some() && !p.b("appendmode", false)? {
        return Err(Error::step("文件已存在，禁止覆盖"));
    }
    let first = existing.as_ref().is_none_or(|m| m.len() == 0);
    let encoded = encode(
        &content,
        &p.s("encoding", "utf-8").to_ascii_lowercase(),
        first,
        p.b("addutf8bom", false)?,
    )?;
    if existing.is_some() {
        let mut file = open_file(&path, true)?;
        check_io()?;
        file.write_all(&encoded).map_err(ioerr)?;
        check_io()?;
    } else {
        write_checked(&path, encoded.as_slice())?;
    }
    Ok(Values::new())
}
