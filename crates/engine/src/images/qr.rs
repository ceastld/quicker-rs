use super::{Inputs, check_size, decode, png, unpack};
use crate::{Error, Result, Values};
use image::{
    DynamicImage, Rgba, RgbaImage,
    imageops::{self, FilterType},
};
use qrcode::{Color, EcLevel, QrCode};
use std::fmt::Write;

fn color(input: &str) -> Result<Rgba<u8>> {
    let hex = input.trim().trim_start_matches('#');
    let value =
        u32::from_str_radix(hex, 16).map_err(|_| Error::step("颜色需要 #AARRGGBB 或 #RRGGBB"))?;
    let [a, r, g, b] = value.to_be_bytes();
    match hex.len() {
        6 => Ok(Rgba([r, g, b, 255])),
        8 => Ok(Rgba([r, g, b, a])),
        _ => Err(Error::step("颜色需要 #AARRGGBB 或 #RRGGBB")),
    }
}

fn fill(Rgba([r, g, b, a]): Rgba<u8>) -> String {
    format!(
        r##"fill="#{r:02x}{g:02x}{b:02x}" fill-opacity="{:.4}""##,
        f32::from(a) / 255.
    )
}

fn add_icon(p: &Inputs, image: &mut RgbaImage, svg: &mut String, light: Rgba<u8>) -> Result<()> {
    let percent = p.integer("iconpercent", 15)?;
    let border = p.integer("iconborderwidth", 6)?.max(1);
    let size = image.width();
    if !(1..=30).contains(&percent) || border > size / 4 {
        return Err(Error::step("图标应占 1% 到 30%，边框过宽也会影响扫码"));
    }
    let side = (size * percent / 100).max(1);
    let span = side + 2 * border;
    if span > size / 3 {
        return Err(Error::step("图标连同边框不得超过二维码边长的三分之一"));
    }
    let icon = decode(&p.image_or_file("icon")?)?
        .0
        .resize(side, side, FilterType::Lanczos3);
    let left = (size - span) / 2;
    let x = (size - icon.width()) / 2;
    let y = (size - icon.height()) / 2;
    imageops::replace(
        image,
        &RgbaImage::from_pixel(span, span, light),
        left.into(),
        left.into(),
    );
    imageops::overlay(image, &icon, x.into(), y.into());
    write!(svg,r#"<rect x="{left}" y="{left}" width="{span}" height="{span}" {}/><image x="{x}" y="{y}" width="{}" height="{}" href="{}"/>"#,fill(light),icon.width(),icon.height(),png(&icon)?).unwrap();
    Ok(())
}

pub(super) fn create(p: &Inputs) -> Result<Values> {
    if !p.s("savetopdfpath", "").is_empty() {
        return Err(Error::step("暂不支持导出二维码 PDF"));
    }
    let text = p.s("code", "");
    if text.is_empty() || text.len() > 7089 {
        return Err(Error::step("二维码内容为空或超长"));
    }
    let has_icon = !p.s("icon", "").trim().is_empty();
    let qr = QrCode::with_error_correction_level(
        text.as_bytes(),
        if has_icon { EcLevel::H } else { EcLevel::M },
    )
    .map_err(|_| Error::step("内容超出二维码容量"))?;
    let dark = color(p.s("darkcolor", "#FF000000"))?;
    let light = color(p.s("lightcolor", "#FFFFFFFF"))?;
    let margin = if p.flag("drawquietzones", true)? {
        4
    } else {
        0
    };
    let width = qr.width() as u32;
    let grid = width + margin * 2;
    let scale = p.integer("pixelspermodule", 4)?;
    let size = grid
        .checked_mul(scale)
        .ok_or_else(|| Error::new("LIMIT", "二维码尺寸过大"))?;
    check_size(size, size)?;
    let mut image = RgbaImage::from_pixel(size, size, light);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {size} {size}" shape-rendering="crispEdges"><rect width="{size}" height="{size}" {}/><path {} transform="scale({scale})" d=""#,
        fill(light),
        fill(dark)
    );
    let mut ascii = String::new();
    let block = RgbaImage::from_pixel(scale, scale, dark);
    for y in 0..grid {
        if y > 0 {
            ascii.push_str("\r\n");
        }
        for x in 0..grid {
            if (margin..margin + width).contains(&x)
                && (margin..margin + width).contains(&y)
                && qr[((x - margin) as usize, (y - margin) as usize)] == Color::Dark
            {
                imageops::replace(&mut image, &block, (x * scale).into(), (y * scale).into());
                write!(svg, "M{x} {y}h1v1h-1z").unwrap();
                ascii.push_str("██");
            } else {
                ascii.push_str("  ");
            }
        }
    }
    svg.push_str("\"/>");
    if has_icon {
        add_icon(p, &mut image, &mut svg, light)?;
    }
    svg.push_str("</svg>");
    let img = png(&DynamicImage::ImageRgba8(image))?;
    Ok(Values::from_iter([
        ("img".into(), img.into()),
        ("svg".into(), svg.into()),
        ("ascii".into(), ascii.into()),
    ]))
}

pub(super) fn read(p: &Inputs) -> Result<Values> {
    let image = decode(&unpack(p.s("img", ""))?)?.0;
    if image.width() < 21 || image.height() < 21 {
        return Err(Error::step("图片太小，无法识别二维码"));
    }
    let mut prepared = rqrr::PreparedImage::prepare(image.into_luma8());
    let grids = prepared.detect_grids();
    let codes: Vec<_> = grids
        .iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, text)| text))
        .collect();
    let Some(first) = codes.first() else {
        return Err(Error::step(if p.flag("trynetwork", false)? {
            "未识别到二维码，未启用在线识别"
        } else {
            "未识别到二维码"
        }));
    };
    // barcodFormat 是动作目录使用的原始字段名。
    Ok(Values::from_iter([
        ("code".into(), first.clone().into()),
        ("codeList".into(), codes.into()),
        ("barcodFormat".into(), "QR_CODE".into()),
    ]))
}
