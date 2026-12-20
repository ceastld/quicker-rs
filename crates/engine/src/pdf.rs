//! 只处理未加密的本地 PDF。目录检查、写入授权与取消均沿用原生宿主。
use crate::{
    Error, Result, Value, Values, files,
    native::Control,
    runtime::Params,
    value::{boolean, list},
};
use lopdf::{Document, LoadOptions, Object, ObjectId};
use serde_json::json;
use std::{
    collections::HashSet,
    io::Write,
    path::{Path, PathBuf},
};

mod create;
mod info;
mod pages;

const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_OUTPUT: usize = 64 * 1024 * 1024;
const MAX_PAGES: usize = 2000;
const MAX_FILES: usize = 256;
fn limit() -> Error {
    Error::new("LIMIT", "PDF 文件、对象或页数超出限制")
}
fn invalid(_: lopdf::Error) -> Error {
    Error::step("PDF 格式无效，或文件使用了不支持的结构")
}
fn unsupported() -> Error {
    Error::step("不支持受保护的 PDF、密码或权限设置")
}
fn guard(p: &Params) -> Result<()> {
    if ["password", "outputuserpassword", "outputownerpassword"]
        .iter()
        .any(|key| !p.s(key, "").is_empty())
        || p.b("allowunencryptedoutput", false)?
    {
        return Err(unsupported());
    }
    for (k, v) in &p.0 {
        if k.starts_with("permit") && !boolean(v)? {
            return Err(unsupported());
        }
    }
    Ok(())
}

fn inputs(p: &Params, key: &str) -> Result<Vec<String>> {
    let values = list(p.val(key))?;
    if values.is_empty() {
        return Err(Error::step("缺少输入文件"));
    }
    if values.len() > MAX_FILES {
        return Err(limit());
    }
    values
        .into_iter()
        .map(|v| {
            let s = v.as_str().unwrap_or("").trim().trim_matches('"');
            if s.is_empty() {
                return Err(Error::step("文件路径或图片不能为空"));
            }
            Ok(s.to_owned())
        })
        .collect()
}

fn load(root: &Path, path: &str, left: &mut usize, control: &Control) -> Result<Document> {
    control.check()?;
    let bytes = files::read_bytes(root, path, *left as u64)?;
    *left = left.checked_sub(bytes.len()).ok_or_else(limit)?;
    if !bytes.starts_with(b"%PDF-") {
        return Err(Error::step("输入文件没有有效的 PDF 文件头"));
    }
    // 在解析前拒绝带加密声明的输入，解析后再核对文档状态，不接收任何密码。
    if bytes.windows(8).any(|s| s == b"/Encrypt") {
        return Err(unsupported());
    }
    control.check()?;
    let opts = LoadOptions {
        strict: true,
        max_decompressed_size: Some(MAX_INPUT),
        ..Default::default()
    };
    let doc = Document::load_mem_with_options(&bytes, opts).map_err(invalid)?;
    control.check()?;
    if doc.is_encrypted() || doc.was_encrypted() {
        return Err(unsupported());
    }
    if doc.max_id > 1_000_000 || doc.objects.len() > 200_000 {
        return Err(limit());
    }
    Ok(doc)
}
fn ids(doc: &Document) -> Result<Vec<ObjectId>> {
    let pages: Vec<_> = doc.page_iter().take(MAX_PAGES + 1).collect();
    if pages.is_empty() {
        return Err(Error::step("PDF 没有可处理的页面"));
    }
    if pages.len() > MAX_PAGES {
        return Err(limit());
    }
    let tree = doc
        .catalog()
        .and_then(|d| d.get(b"Pages"))
        .and_then(Object::as_reference)
        .map_err(invalid)?;
    let n = doc
        .get_dictionary(tree)
        .and_then(|d| d.get(b"Count"))
        .and_then(Object::as_i64)
        .map_err(invalid)?;
    if n != pages.len() as i64 {
        return Err(Error::step("PDF 页树与声明页数不一致"));
    }
    Ok(pages)
}

struct Buffer<'a> {
    data: Vec<u8>,
    cap: usize,
    control: &'a Control,
}
impl Write for Buffer<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.control.stopped() || bytes.len() > self.cap - self.data.len() {
            return Err(std::io::Error::other("PDF 输出中止"));
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn save_bytes(mut doc: Document, cap: usize, control: &Control) -> Result<Vec<u8>> {
    control.check()?;
    let mut buf = Buffer {
        data: vec![],
        cap,
        control,
    };
    let saved = doc.save_to(&mut buf);
    control.check()?;
    saved.map_err(|_| Error::new("LIMIT", "PDF 输出超出限制或编码失败"))?;
    Ok(buf.data)
}
fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::step("PDF 文件路径编码无效"))
}
fn exists(root: &Path, path: &Path) -> Result<bool> {
    let args = Values::from_iter([
        ("path".into(), path_text(path)?.into()),
        ("_outputs".into(), json!(["isExists"])),
    ]);
    let info = files::execute(root, false, "checkpathexists", &args)?;
    Ok(info.get("isExists") == Some(&Value::Bool(true)))
}
fn mkdir(root: &Path, path: &Path) -> Result<()> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let args = Values::from_iter([
        ("path".into(), path_text(path)?.into()),
        ("type".into(), "makeDir".into()),
    ]);
    files::execute(root, true, "fileoperation", &args)?;
    Ok(())
}
fn check_new(root: &Path, path: &Path) -> Result<()> {
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
    {
        return Err(Error::step("输出文件需要 .pdf 扩展名"));
    }
    if exists(root, path)? {
        return Err(Error::step("PDF 输出文件已存在，仅允许写入新文件"));
    }
    Ok(())
}
fn split(
    p: &Params,
    root: &Path,
    source: &str,
    doc: &Document,
    ids: &[ObjectId],
    control: &Control,
) -> Result<Values> {
    let input = Path::new(source);
    let stem = path_text(Path::new(
        input
            .file_stem()
            .ok_or_else(|| Error::step("源文件名无效"))?,
    ))?;
    let folder = p.s("outputfolder", "");
    let dir = if folder.trim().is_empty() {
        input.with_file_name(format!("{stem}_pages"))
    } else {
        PathBuf::from(folder.trim().trim_matches('"'))
    };
    let selection = pages::select(&p.s("pages", "all"), ids.len(), false)?;
    if selection.len() > MAX_FILES {
        return Err(limit());
    }
    let width = ids.len().to_string().len().max(3);
    // 一次检查所有目标，避免因后续页重名而提交前几页。
    let mut pending = vec![];
    for n in selection {
        control.check()?;
        let path = dir.join(format!("{stem}_{:0width$}.pdf", n + 1));
        check_new(root, &path)?;
        pending.push((path, ids[n]));
    }
    let mut outputs = vec![];
    let mut left = MAX_OUTPUT;
    for (name, id) in pending {
        control.check()?;
        let mut dst = pages::Output::new();
        dst.copy(doc, &[id], control)?;
        let bytes = save_bytes(dst.finish(), left, control)?;
        left -= bytes.len();
        outputs.push((name, bytes));
    }
    control.check()?;
    mkdir(root, &dir)?;
    let mut paths = vec![];
    for (name, bytes) in outputs {
        control.check()?;
        let path = files::write_new(root, true, path_text(&name)?, &bytes)?;
        paths.push(path_text(&path)?.to_owned());
    }
    Ok(Values::from_iter([
        ("pageCount".into(), paths.len().into()),
        ("resultPaths".into(), paths.into()),
    ]))
}

fn transform(p: &Params, op: &str, root: &Path, control: &Control) -> Result<(Document, usize)> {
    if matches!(op, "createBlank" | "imagesToPdf") {
        return create::make(p, op, root, control);
    }
    let sources = inputs(p, "pdfsource")?;
    let mut left = MAX_INPUT;
    if op == "merge" {
        let mut count = 0;
        let mut dst = pages::Output::new();
        for file in sources {
            let src = load(root, &file, &mut left, control)?;
            let ids = ids(&src)?;
            if count == 0 {
                info::copy(&src, &mut dst.doc)?;
            }
            count += ids.len();
            if count > MAX_PAGES {
                return Err(limit());
            }
            dst.copy(&src, &ids, control)?;
        }
        return Ok((dst.finish(), count));
    }
    if sources.len() != 1 {
        return Err(Error::step("此操作只支持一个输入 PDF"));
    }
    let mut source = load(root, &sources[0], &mut left, control)?;
    let pages = ids(&source)?;
    if op == "setInfoField" {
        info::set(p, &mut source)?;
        return Ok((source, pages.len()));
    }
    let mut choice = pages::select(&p.s("pages", "all"), pages.len(), op == "keepSequence")?;
    if op == "rotatePages" {
        let angle = p.i("pagerotation", 90)?;
        if !matches!(angle, 90 | 180 | 270) {
            return Err(Error::step("旋转角度应为 90、180 或 270"));
        }
        for n in choice {
            control.check()?;
            let page = pages[n];
            let degree = pages::angle(&source, page)?;
            source
                .get_dictionary_mut(page)
                .map_err(invalid)?
                .set("Rotate", (degree + angle) % 360);
        }
        return Ok((source, pages.len()));
    }
    if op == "delete" {
        let removed: HashSet<_> = choice.into_iter().collect();
        choice = (0..pages.len()).filter(|n| !removed.contains(n)).collect();
        if choice.is_empty() {
            return Err(Error::step("不能删除整个文档的全部页面"));
        }
    }
    let chosen: Vec<_> = choice.into_iter().map(|n| pages[n]).collect();
    let mut dst = pages::Output::new();
    info::copy(&source, &mut dst.doc)?;
    dst.copy(&source, &chosen, control)?;
    Ok((dst.finish(), chosen.len()))
}

/// 所有输出均在指定目录内新建，绝不覆盖源文件或同名文件。
pub(crate) fn execute(
    p: &Params,
    root: Option<&Path>,
    writable: bool,
    control: &Control,
) -> Result<Values> {
    control.check()?;
    guard(p)?;
    let op = p.s("operation", "merge");
    match op.as_str() {
        "readInfo" | "merge" | "split" | "keepSequence" | "delete" | "rotatePages"
        | "createBlank" | "imagesToPdf" | "setInfoField" => {}
        "setPassword" | "removePassword" | "setPermissions" => return Err(unsupported()),
        _ => return Err(Error::step("不支持该 PDF 操作")),
    }
    let root = root.ok_or_else(|| Error::new("PERMISSION", "PDF 文件需要授权工作目录"))?;
    if op != "readInfo" && !writable {
        return Err(Error::new("PERMISSION", "未授权写入 PDF 文件"));
    }
    if matches!(op.as_str(), "readInfo" | "split") {
        let paths = inputs(p, "pdfsource")?;
        if paths.len() != 1 {
            return Err(Error::step("此操作只支持一个输入 PDF"));
        }
        let mut limit = MAX_INPUT;
        let doc = load(root, &paths[0], &mut limit, control)?;
        let ids = ids(&doc)?;
        if op == "readInfo" {
            return info::read(&doc, &ids, control);
        }
        return split(p, root, &paths[0], &doc, &ids, control);
    }
    let name = p.s("outputpath", "");
    let path = if name.trim().is_empty() && matches!(op.as_str(), "createBlank" | "imagesToPdf") {
        PathBuf::from(format!("quicker-{:032x}.pdf", rand::random::<u128>()))
    } else {
        PathBuf::from(name.trim().trim_matches('"'))
    };
    check_new(root, &path)?;
    let (doc, count) = transform(p, &op, root, control)?;
    let bytes = save_bytes(doc, MAX_OUTPUT, control)?;
    if let Some(dir) = path.parent() {
        mkdir(root, dir)?;
    }
    control.check()?;
    let result = files::write_new(root, writable, path_text(&path)?, &bytes)?;
    Ok(Values::from_iter([
        ("pageCount".into(), count.into()),
        ("resultPath".into(), path_text(&result)?.into()),
    ]))
}
