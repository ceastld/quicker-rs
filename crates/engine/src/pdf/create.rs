use super::{MAX_INPUT, MAX_OUTPUT, MAX_PAGES, inputs, limit, pages::Output};
use crate::{Error, Result, files, images, native::Control, runtime::Params, value::number};
use lopdf::{Document, Stream, dictionary};
use std::path::Path;

const PT_PER_MM: f64 = 72. / 25.4;

fn mm(p: &Params, key: &str, default: f64) -> Result<f64> {
    let n = p.0.get(key).map(number).unwrap_or(Ok(default))?;
    if !(0.0..=5080.).contains(&n) {
        return Err(Error::step("PDF 页面尺寸或页边距无效"));
    }
    Ok(n * PT_PER_MM)
}
fn size(p: &Params, image: Option<(f64, f64)>, margin: f64) -> Result<(f64, f64)> {
    let (mut w, mut h) = match p.s("pagesize", "a4").as_str() {
        "a4" => (210. * PT_PER_MM, 297. * PT_PER_MM),
        "a3" => (297. * PT_PER_MM, 420. * PT_PER_MM),
        "letter" => (612., 792.),
        "custom" => (
            mm(p, "custompagewidthmm", 210.)?,
            mm(p, "custompageheightmm", 297.)?,
        ),
        "image" => {
            let (w, h) = image.ok_or_else(|| Error::step("创建空白页时需要指定纸张尺寸"))?;
            (w + 2. * margin, h + 2. * margin)
        }
        _ => return Err(Error::step("不支持的页面尺寸")),
    };
    if w <= 2. * margin || h <= 2. * margin || w > 14400. || h > 14400. {
        return Err(Error::step("页面边距过大或尺寸无效"));
    }
    let landscape = match p.s("orientation", "auto").as_str() {
        "portrait" => false,
        "landscape" => true,
        "auto" => image.map_or(w > h, |(a, b)| a > b),
        _ => return Err(Error::step("不支持的页面方向")),
    };
    if landscape != (w > h) {
        std::mem::swap(&mut w, &mut h);
    }
    Ok((w, h))
}

fn place(
    p: &Params,
    out: &mut Output,
    url: &str,
    remaining: &mut usize,
    control: &Control,
) -> Result<()> {
    let (width, height, rgba) = images::decode_rgba(url)?;
    let n = width as usize * height as usize * 3;
    *remaining = remaining.checked_sub(n).ok_or_else(limit)?;
    let margin = mm(p, "pagemarginmm", 0.)?;
    // 图片变量不携带统一的 DPI，按 Windows 逻辑像素的 96 DPI 排版。
    let (iw, ih) = (width as f64 * 0.75, height as f64 * 0.75);
    let (w, h) = size(p, Some((iw, ih)), margin)?;
    let (box_w, box_h) = (w - 2. * margin, h - 2. * margin);
    let (sx, sy) = (box_w / iw, box_h / ih);
    let mut scales = match p.s("imagelayout", "contain").as_str() {
        "contain" => (sx.min(sy), sx.min(sy)),
        "cover" => (sx.max(sy), sx.max(sy)),
        "stretch" => (sx, sy),
        _ => return Err(Error::step("未知图片布局")),
    };
    if p.b("preventupscale", false)? {
        scales = (scales.0.min(1.), scales.1.min(1.));
    }
    let (dw, dh) = (iw * scales.0, ih * scales.1);
    let (x, y) = ((w - dw) / 2., (h - dh) / 2.);
    let mut rgb = Vec::with_capacity(n);
    for chunk in rgba.chunks(65536) {
        control.check()?;
        for pixel in chunk.chunks_exact(4) {
            let alpha = u32::from(pixel[3]);
            for &c in &pixel[..3] {
                rgb.push(((u32::from(c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8);
            }
        }
    }
    let mut stream = Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>i64::from(width),"Height"=>i64::from(height),
            "BitsPerComponent"=>8,"ColorSpace"=>"DeviceRGB"
        },
        rgb,
    );
    stream.compress().map_err(|_| Error::step("压缩图片失败"))?;
    control.check()?;
    let object = out.doc.add_object(stream);
    let drawing = format!(
        "q\n{margin:.5} {margin:.5} {box_w:.5} {box_h:.5} re W n\n{dw:.5} 0 0 {dh:.5} {x:.5} {y:.5} cm\n/Im0 Do\nQ\n"
    );
    let contents = out
        .doc
        .add_object(Stream::new(dictionary! {}, drawing.into_bytes()));
    out.push(dictionary! {
        "MediaBox"=>vec![0.into(),0.into(),(w as f32).into(),(h as f32).into()],
        "Resources"=>dictionary!{"XObject"=>dictionary!{"Im0"=>object}},
        "Contents"=>contents
    });
    Ok(())
}
pub(super) fn make(
    p: &Params,
    op: &str,
    root: &Path,
    control: &Control,
) -> Result<(Document, usize)> {
    let mut out = Output::new();
    if op == "createBlank" {
        let count = p.i("blankpagecount", 1)?;
        if !(1..=MAX_PAGES as i64).contains(&count) {
            return Err(limit());
        }
        let (w, h) = size(p, None, 0.)?;
        for _ in 0..count {
            control.check()?;
            out.push(dictionary! {
                "MediaBox"=>vec![0.into(),0.into(),(w as f32).into(),(h as f32).into()],
                "Resources"=>dictionary!{}
            });
        }
        return Ok((out.finish(), count as usize));
    }
    let paths = inputs(p, "imagesource")?;
    let mut budget = MAX_OUTPUT;
    let mut left = MAX_INPUT;
    for input in &paths {
        control.check()?;
        let url;
        let value = if input.starts_with("data:image/") {
            left = left.checked_sub(input.len()).ok_or_else(limit)?;
            input
        } else {
            let bytes = files::read_bytes(root, input, left.min(16 * 1024 * 1024) as u64)?;
            left -= bytes.len();
            url = images::image_data(&bytes)?;
            &url
        };
        place(p, &mut out, value, &mut budget, control)?;
    }
    Ok((out.finish(), paths.len()))
}
