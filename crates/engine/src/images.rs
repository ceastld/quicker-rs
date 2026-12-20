//! 图片值在步骤间以 data URL 传递。输入按内容识别格式，图片解码不会读取本地路径或访问网络。
use crate::{
    Error, Result, Value, Values, files,
    value::{boolean, int, number},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage,
    imageops::FilterType,
};
use std::{io::Cursor, path::Path};

mod info;
mod qr;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_EDGE: u32 = 16_384;
const MAX_PIXELS: u32 = 16_777_216;

fn check_size(width: u32, height: u32) -> Result<()> {
    if width == 0
        || height == 0
        || width > MAX_EDGE
        || height > MAX_EDGE
        || width * height > MAX_PIXELS
    {
        return Err(Error::new(
            "LIMIT",
            "图片尺寸无效或超过 16384 边长、16777216 像素的限制",
        ));
    }
    Ok(())
}

fn check_bytes(bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::new("LIMIT", "图片文件超过 16 MiB"));
    }
    Ok(())
}

fn image_error(error: image::ImageError) -> Error {
    Error::step(format!("图片编解码失败 · {error}"))
}

fn decode(bytes: &[u8]) -> Result<(DynamicImage, ImageFormat)> {
    check_bytes(bytes)?;
    let format = image::guess_format(bytes).map_err(image_error)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(image_error)?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    Ok((
        DynamicImage::from_decoder(decoder).map_err(image_error)?,
        format,
    ))
}

fn unpack(input: &str) -> Result<Vec<u8>> {
    let input = input.trim();
    let encoded = if input.starts_with("data:") {
        let (header, data) = input
            .split_once(',')
            .ok_or_else(|| Error::step("图片 data URL 不完整"))?;
        if !header.starts_with("data:image/") || !header.ends_with(";base64") {
            return Err(Error::step("需要 Base64 图片 data URL"));
        }
        data
    } else {
        input
    };
    if encoded.len() > 24 * 1024 * 1024 {
        return Err(Error::new("LIMIT", "图片编码过长"));
    }
    let clean;
    let data = if encoded.as_bytes().iter().any(u8::is_ascii_whitespace) {
        clean = encoded.split_ascii_whitespace().collect::<String>();
        &clean
    } else {
        encoded
    };
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| Error::step("无效的图片 Base64 编码"))?;
    check_bytes(&bytes)?;
    Ok(bytes)
}

fn data_url(bytes: &[u8], format: ImageFormat) -> String {
    let mut code = format!("data:{};base64,", format.to_mime_type());
    STANDARD.encode_string(bytes, &mut code);
    code
}

/// 验证真实格式和尺寸，保留原始图片内容与元数据。
pub fn image_data(bytes: &[u8]) -> Result<String> {
    let (_, format) = decode(bytes)?;
    Ok(data_url(bytes, format))
}

fn encode(image: &DynamicImage, format: ImageFormat, quality: u8) -> Result<Vec<u8>> {
    let mut buffer = Cursor::new(Vec::new());
    if format == ImageFormat::Jpeg {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buffer, quality)
            .encode_image(&image.to_rgb8())
            .map_err(image_error)?;
    } else {
        image.write_to(&mut buffer, format).map_err(image_error)?;
    }
    check_bytes(buffer.get_ref())?;
    Ok(buffer.into_inner())
}

fn png(image: &DynamicImage) -> Result<String> {
    Ok(data_url(
        &encode(image, ImageFormat::Png, 95)?,
        ImageFormat::Png,
    ))
}

/// RGBA8，首行为图片顶端。剪贴板或截图宿主需先转换像素顺序。
pub fn rgba_data_url(width: u32, height: u32, rgba: Vec<u8>) -> Result<String> {
    check_size(width, height)?;
    if rgba.len() != (width * height * 4) as usize {
        return Err(Error::step("图片的 RGBA 数据长度不匹配"));
    }
    let image =
        RgbaImage::from_raw(width, height, rgba).ok_or_else(|| Error::step("图片数据无效"))?;
    png(&DynamicImage::ImageRgba8(image))
}

pub fn decode_rgba(input: &str) -> Result<(u32, u32, Vec<u8>)> {
    let image = decode(&unpack(input)?)?.0;
    Ok((image.width(), image.height(), image.into_rgba8().into_raw()))
}

struct Inputs<'a> {
    values: &'a Values,
    root: Option<&'a Path>,
    writable: bool,
}
impl Inputs<'_> {
    fn s<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.values
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or(default)
    }
    fn flag(&self, key: &str, default: bool) -> Result<bool> {
        self.values.get(key).map(boolean).unwrap_or(Ok(default))
    }
    fn integer(&self, key: &str, default: u32) -> Result<u32> {
        let n = self
            .values
            .get(key)
            .map(int)
            .unwrap_or(Ok(default.into()))?;
        u32::try_from(n).map_err(|_| Error::step(format!("{key} 需要非负整数")))
    }
    fn dir(&self) -> Result<&Path> {
        self.root
            .ok_or_else(|| Error::new("PERMISSION", "图片文件需要授权目录"))
    }
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        files::read_bytes(self.dir()?, path, MAX_BYTES as u64)
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        check_bytes(bytes)?;
        files::write_new(self.dir()?, self.writable, path, bytes)?;
        Ok(())
    }
    // 只有支持文件路径的字段允许间接访问文件。Base64 字母表中不含点号和反斜杠。
    fn image_or_file(&self, key: &str) -> Result<Vec<u8>> {
        let input = self.s(key, "").trim();
        if !input.starts_with("data:") && input.contains(['.', '\\', ':']) {
            self.read(input)
        } else {
            unpack(input)
        }
    }
}

fn write_image(p: &Inputs) -> Result<()> {
    let path = p.s("filepath", "");
    let format = ImageFormat::from_path(path).map_err(|_| Error::step("图片扩展名无效"))?;
    let quality = if format == ImageFormat::Jpeg {
        let q = p.integer("quality", 95)?;
        if !(10..=100).contains(&q) {
            return Err(Error::step("JPEG 质量应为 10 到 100"));
        }
        q as u8
    } else {
        95
    };
    let image = decode(&unpack(p.s("content", ""))?)?.0;
    p.write(path, &encode(&image, format, quality)?)
}

fn generate_icon(p: &Inputs, image: &DynamicImage) -> Result<()> {
    use image::codecs::ico::{IcoEncoder, IcoFrame};
    let path = p.s("iconfilepath", "");
    if ImageFormat::from_path(path).ok() != Some(ImageFormat::Ico) {
        return Err(Error::step("需要 .ico 文件路径"));
    }
    let mut frames = vec![];
    for token in p.s("iconsize", "256,48,32,16").split(',') {
        let side = token
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=256).contains(n))
            .ok_or_else(|| Error::step("图标边长应为 1 到 256"))?;
        if frames.len() >= 16 {
            return Err(Error::new("LIMIT", "一个图标最多包含 16 个尺寸"));
        }
        let edge = image.width().max(image.height());
        let filter = match p.s("iconscaling", "HighQualityBicubic") {
            "NearestNeighbor" => FilterType::Nearest,
            "HighQualityBilinear" => FilterType::Triangle,
            "Lanczos" => FilterType::Lanczos3,
            "Auto" if side.is_multiple_of(edge) => FilterType::Nearest,
            "Auto" if side * 2 < edge => FilterType::Lanczos3,
            "Auto" | "HighQualityBicubic" => FilterType::CatmullRom,
            _ => return Err(Error::step("不支持该图标缩放方式")),
        };
        let scaled = image.resize(side, side, filter).into_rgba8();
        let mut canvas = RgbaImage::new(side, side);
        image::imageops::replace(
            &mut canvas,
            &scaled,
            ((side - scaled.width()) / 2).into(),
            ((side - scaled.height()) / 2).into(),
        );
        frames.push(
            IcoFrame::as_png(&canvas, side, side, image::ExtendedColorType::Rgba8)
                .map_err(image_error)?,
        );
    }
    let mut bytes = Vec::new();
    IcoEncoder::new(&mut bytes)
        .encode_images(&frames)
        .map_err(image_error)?;
    p.write(path, &bytes)
}

fn process(p: &Inputs) -> Result<DynamicImage> {
    let mut image = decode(&unpack(p.s("img", ""))?)?.0;
    let (width, height) = image.dimensions();
    Ok(match p.s("type", "resize_percent") {
        "Clone" => image,
        "GrayScale" => image.grayscale(),
        "Invert" => {
            image.invert();
            image
        }
        "Rotate" => {
            let rotation = p.integer("rotation", 0)?;
            let rotated = match rotation {
                0 | 4 => image,
                1 | 5 | 90 => image.rotate90(),
                2 | 6 | 180 => image.rotate180(),
                3 | 7 | 270 => image.rotate270(),
                _ => return Err(Error::step("不支持该旋转方式")),
            };
            if (4..=7).contains(&rotation) {
                rotated.fliph()
            } else {
                rotated
            }
        }
        "resize_percent" => {
            let ratio = p
                .values
                .get("resizepercent")
                .map(number)
                .unwrap_or(Ok(50.))?
                / 100.;
            if ratio <= 0. {
                return Err(Error::step("缩放比例需大于 0"));
            }
            let scale = |v| ((v as f64 * ratio).round() as u32).max(1);
            let (w, h) = (scale(width), scale(height));
            check_size(w, h)?;
            image.resize_exact(w, h, FilterType::Lanczos3)
        }
        "resize_pixel" => {
            let w = p.integer("maxwidth", 0)?;
            let h = p.integer("maxheight", 0)?;
            if w == 0 && h == 0 {
                return Err(Error::step("需要指定最大宽度或高度"));
            }
            let cap = |max: u32, original| {
                if max == 0 {
                    original
                } else {
                    max.min(original)
                }
            };
            image.resize(cap(w, width), cap(h, height), FilterType::Lanczos3)
        }
        "GenerateIco" => {
            generate_icon(p, &image)?;
            image
        }
        _ => return Err(Error::step("不支持该图片处理方式")),
    })
}

/// 使用已转为小写的参数名。文件读写仅通过引擎指定的授权目录。
pub fn execute(
    runner: &str,
    inputs: &Values,
    root: Option<&Path>,
    writable: bool,
) -> Result<Values> {
    let p = Inputs {
        values: inputs,
        root,
        writable,
    };
    match runner {
        "imageinfo" => info::read(&p),
        "imgtobase64" => match p.s("type", "imgToBase64") {
            "imgToBase64" => {
                let bytes = p.image_or_file("img")?;
                let (_, format) = decode(&bytes)?;
                let code = if p.flag("addheader", false)? {
                    data_url(&bytes, format)
                } else {
                    STANDARD.encode(bytes)
                };
                Ok(Values::from_iter([("code".into(), code.into())]))
            }
            "base64ToImg" => {
                let image = image_data(&unpack(p.s("base64", ""))?)?;
                Ok(Values::from_iter([("img".into(), image.into())]))
            }
            _ => Err(Error::step("未知图片编码转换类型")),
        },
        "imgprocess" => {
            let image = process(&p)?;
            Ok(Values::from_iter([("result".into(), png(&image)?.into())]))
        }
        "createqrcode" => qr::create(&p),
        "readqrcode" => qr::read(&p),
        "writeimagefile" => {
            write_image(&p)?;
            Ok(Values::new())
        }
        _ => Err(Error::step("未知图片模块")),
    }
}
