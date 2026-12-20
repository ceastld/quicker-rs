//! 重建页树时只导入所选页的绘制内容、页面框和资源，避免把未选择的页面带入输出。
use super::{MAX_OUTPUT, MAX_PAGES, invalid, limit};
use crate::{Error, Result, native::Control};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::collections::HashMap;

pub(super) fn select(raw: &str, count: usize, ordered: bool) -> Result<Vec<usize>> {
    let expression = if raw.trim().is_empty() { "all" } else { raw };
    let mut result = vec![];
    let index = |part: &str| -> Result<usize> {
        match part.trim() {
            "first" => Ok(0),
            "last" => Ok(count - 1),
            n => n
                .parse::<usize>()
                .ok()
                .filter(|i| (1..=count).contains(i))
                .map(|i| i - 1)
                .ok_or_else(|| Error::step(format!("无效页码，范围为 1 到 {count}"))),
        }
    };
    for item in expression
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match item.to_ascii_lowercase().as_str() {
            "all" | "*" => result.extend(0..count),
            "odd" => result.extend((0..count).step_by(2)),
            "even" => result.extend((1..count).step_by(2)),
            s if let Some((from, to)) = s.split_once('-') => {
                let a = index(from)?;
                let b = index(to)?;
                if a <= b {
                    result.extend(a..=b)
                } else {
                    result.extend((b..=a).rev())
                }
            }
            s => result.push(index(s)?),
        }
        if result.len() > MAX_PAGES {
            return Err(limit());
        }
    }
    if result.is_empty() {
        return Err(Error::step("页面表达式未选中任何页面"));
    }
    if !ordered {
        result.sort_unstable();
        result.dedup();
    }
    Ok(result)
}

fn inherited<'a>(doc: &'a Document, mut id: ObjectId, key: &[u8]) -> Result<Option<&'a Object>> {
    for _ in 0..64 {
        let dict = doc.get_dictionary(id).map_err(invalid)?;
        if let Ok(value) = dict.get(key) {
            return Ok(Some(value));
        }
        let Ok(parent) = dict.get(b"Parent") else {
            return Ok(None);
        };
        id = parent.as_reference().map_err(invalid)?;
    }
    Err(Error::step("PDF 页面继承链过深"))
}
pub(super) fn angle(doc: &Document, page: ObjectId) -> Result<i64> {
    let Some(v) = inherited(doc, page, b"Rotate")? else {
        return Ok(0);
    };
    let value = doc
        .dereference(v)
        .map_err(invalid)?
        .1
        .as_i64()
        .map_err(invalid)?;
    Ok(value.rem_euclid(360))
}
pub(super) fn dimensions(doc: &Document, id: ObjectId) -> Result<(f32, f32)> {
    let bad = || Error::step("PDF 页面尺寸无效");
    let value = inherited(doc, id, b"MediaBox")?.ok_or_else(bad)?;
    let rect = doc
        .dereference(value)
        .map_err(invalid)?
        .1
        .as_array()
        .map_err(invalid)?;
    if rect.len() != 4 {
        return Err(bad());
    }
    let point = |i: usize| {
        doc.dereference(&rect[i])
            .and_then(|(_, v)| v.as_float())
            .map_err(invalid)
    };
    let w = (point(2)? - point(0)?).abs();
    let h = (point(3)? - point(1)?).abs();
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return Err(bad());
    }
    Ok((w, h))
}

pub(super) struct Output {
    pub doc: Document,
    parent: ObjectId,
    kids: Vec<Object>,
    budget: usize,
}
impl Output {
    pub fn new() -> Self {
        let mut doc = Document::with_version("1.7");
        let parent = doc.new_object_id();
        Self {
            doc,
            parent,
            kids: vec![],
            budget: MAX_OUTPUT,
        }
    }
    pub fn push(&mut self, mut page: Dictionary) {
        page.set("Type", "Page");
        page.set("Parent", self.parent);
        let id = self.doc.add_object(page);
        self.kids.push(id.into());
    }
    pub fn finish(mut self) -> Document {
        let count = self.kids.len() as i64;
        self.doc.set_object(
            self.parent,
            dictionary! {"Type"=>"Pages","Count"=>count,"Kids"=>self.kids},
        );
        let root = self
            .doc
            .add_object(dictionary! {"Type"=>"Catalog","Pages"=>self.parent});
        self.doc.trailer.set("Root", root);
        self.doc
    }
    pub fn copy(&mut self, source: &Document, pages: &[ObjectId], control: &Control) -> Result<()> {
        let mut import = Import {
            source,
            out: self,
            refs: HashMap::new(),
            control,
        };
        for &id in pages {
            control.check()?;
            dimensions(source, id)?;
            let src = source.get_dictionary(id).map_err(invalid)?;
            let mut page = Dictionary::new();
            for key in ["MediaBox", "Resources", "CropBox", "Rotate"] {
                if let Some(value) = inherited(source, id, key.as_bytes())? {
                    page.set(key, import.object(value, 0)?);
                }
            }
            for key in [
                "Contents", "UserUnit", "Group", "BleedBox", "TrimBox", "ArtBox",
            ] {
                if let Ok(value) = src.get(key.as_bytes()) {
                    page.set(key, import.object(value, 0)?);
                }
            }
            import.out.push(page);
        }
        Ok(())
    }
}

// 每个输入分别维护对象编号映射。重复页独立，字体、图像等共享资源只复制一份。
struct Import<'a> {
    source: &'a Document,
    out: &'a mut Output,
    refs: HashMap<ObjectId, ObjectId>,
    control: &'a Control,
}
impl Import<'_> {
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.out.budget = self.out.budget.checked_sub(bytes).ok_or_else(limit)?;
        Ok(())
    }
    fn dict(&mut self, src: &Dictionary, depth: usize) -> Result<Dictionary> {
        if let Ok(kind) = src.get(b"Type").and_then(Object::as_name)
            && matches!(kind, b"Page" | b"Pages" | b"Catalog")
        {
            return Err(Error::step("PDF 资源中存在对文档或页树的异常引用"));
        }
        let mut dict = Dictionary::new();
        for (key, value) in src.iter() {
            self.charge(key.len())?;
            dict.set(key.clone(), self.object(value, depth + 1)?);
        }
        Ok(dict)
    }
    fn object(&mut self, src: &Object, depth: usize) -> Result<Object> {
        if depth > 64 || self.out.doc.max_id > 200_000 {
            return Err(limit());
        }
        self.charge(48)?;
        match src {
            Object::Reference(old) => {
                self.control.check()?;
                if let Some(id) = self.refs.get(old) {
                    return Ok((*id).into());
                }
                let id = self.out.doc.new_object_id();
                self.refs.insert(*old, id);
                let target = self
                    .source
                    .objects
                    .get(old)
                    .ok_or_else(|| Error::step("PDF 缺少所需资源"))?;
                let copy = self.object(target, depth + 1)?;
                self.out.doc.set_object(id, copy);
                Ok(id.into())
            }
            Object::Array(items) => Ok(Object::Array(
                items
                    .iter()
                    .map(|v| self.object(v, depth + 1))
                    .collect::<Result<_>>()?,
            )),
            Object::Dictionary(dict) => Ok(Object::Dictionary(self.dict(dict, depth)?)),
            Object::Stream(stream) => {
                self.charge(stream.content.len())?;
                let dict = self.dict(&stream.dict, depth)?;
                Ok(Object::Stream(Stream::new(dict, stream.content.clone())))
            }
            Object::String(v, _) | Object::Name(v) => {
                self.charge(v.len())?;
                Ok(src.clone())
            }
            _ => Ok(src.clone()),
        }
    }
}
