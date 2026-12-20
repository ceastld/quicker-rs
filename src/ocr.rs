//! 仅运行本机 Windows OCR。图像由前一个动作步骤显式传入。
use quicker_engine::{Error, Result, Value, Values, images::decode_rgba};
use serde_json::json;
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};

fn failure(error: windows::core::Error) -> Error {
    Error::step(format!("Windows 文字识别失败：{error}"))
}

struct Apartment;
impl Apartment {
    fn init() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(failure)?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

fn recognizer(requested: &str) -> Result<OcrEngine> {
    let tag = match requested {
        "" => {
            if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
                return Ok(engine);
            }
            let installed = OcrEngine::AvailableRecognizerLanguages().map_err(failure)?;
            if installed.Size().map_err(failure)? == 0 {
                return Err(Error::step(
                    "未安装 Windows OCR 语言包，请先在系统语言设置中安装文字识别组件",
                ));
            }
            return OcrEngine::TryCreateFromLanguage(&installed.GetAt(0).map_err(failure)?)
                .map_err(failure);
        }
        "CHN_ENG" => "zh-Hans",
        "ENG" => "en-US",
        "KOR" => "ko-KR",
        "JAP" => "ja-JP",
        "CHT" => "zh-Hant",
        "ARA" => "ar-SA",
        "LAT" => "la",
        other => other,
    };
    let language = Language::CreateLanguage(&HSTRING::from(tag))
        .map_err(|_| Error::step("OCR 语言标记无效"))?;
    if !OcrEngine::IsLanguageSupported(&language).map_err(failure)? {
        return Err(Error::step(
            "未安装指定的 Windows OCR 语言包，请选择系统可用的语言",
        ));
    }
    OcrEngine::TryCreateFromLanguage(&language).map_err(failure)
}

fn punctuation(text: &str, mode: &str) -> String {
    text.chars()
        .map(|c| match (mode, c) {
            ("sbc", '.') => '。',
            ("sbc", c) if c.is_ascii_punctuation() => {
                char::from_u32(c as u32 + 0xfee0).unwrap_or(c)
            }
            ("dbc", '。') => '.',
            ("dbc", '、') => ',',
            ("dbc", '“' | '”') => '"',
            ("dbc", '‘' | '’') => '\'',
            ("dbc", '！'..='～') if ((c as u32 - 0xfee0) as u8).is_ascii_punctuation() => {
                ((c as u32 - 0xfee0) as u8) as char
            }
            _ => c,
        })
        .collect()
}

fn content(lines: &[String], merge: bool, mode: &str) -> String {
    if !merge {
        return punctuation(&lines.join("\r\n"), mode);
    }
    let mut text = String::new();
    for line in lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(end) = text.chars().next_back() {
            if "。！？!?；;.".contains(end) {
                text.push_str("\r\n");
            } else if end.is_ascii_alphanumeric()
                && line.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                text.push(' ');
            }
        }
        text.push_str(line);
    }
    punctuation(&text, mode)
}

fn read_bitmap(
    engine: &OcrEngine,
    w: u32,
    h: u32,
    mut pixels: Vec<u8>,
) -> windows::core::Result<(Vec<String>, Value)> {
    // WinRT 接收 BGRA8。先叠加白底，避免透明区域被误识为黑字。
    for px in pixels.chunks_exact_mut(4) {
        let alpha = px[3] as u32;
        for channel in &mut px[..3] {
            *channel = ((*channel as u32 * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
        px.swap(0, 2);
        px[3] = 255;
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels)?;
    drop(pixels);
    let bitmap = SoftwareBitmap::CreateWithAlpha(
        BitmapPixelFormat::Bgra8,
        w as i32,
        h as i32,
        BitmapAlphaMode::Ignore,
    )?;
    bitmap.CopyFromBuffer(&writer.DetachBuffer()?)?;
    let result = engine.RecognizeAsync(&bitmap)?.get()?;
    bitmap.Close()?;
    let mut rows = Vec::new();
    let mut lines = Vec::new();
    let recognized = result.Lines()?;
    for i in 0..recognized.Size()? {
        let row = recognized.GetAt(i)?;
        let text = row.Text()?.to_string();
        let found = row.Words()?;
        let mut words = Vec::new();
        for j in 0..found.Size()? {
            let word = found.GetAt(j)?;
            let rect = word.BoundingRect()?;
            words.push(json!({"text":word.Text()?.to_string(),"boundingRect":{
                "x":rect.X,"y":rect.Y,"width":rect.Width,"height":rect.Height
            }}));
        }
        rows.push(json!({"text":text,"words":words}));
        lines.push(text);
    }
    let raw = json!({
        "language":engine.RecognizerLanguage()?.LanguageTag()?.to_string(),
        "text":result.Text()?.to_string(),
        "textAngle":result.TextAngle().and_then(|a|a.Value()).ok(),
        "lines":rows
    });
    Ok((lines, raw))
}

pub(crate) fn execute(p: &Values) -> Result<Values> {
    let arg = |key: &str| p.get(key).and_then(Value::as_str).unwrap_or("").trim();
    let mode = arg("offlinemode");
    let local = match arg("operation") {
        "WindowsOcr" | "LocalOcr" => true,
        "" | "QuickerServerOcr" => mode == "OfflineOnly",
        _ => false,
    };
    if !local || !matches!(mode, "" | "OfflineOnly" | "Auto") {
        return Err(Error::step(
            "此宿主仅支持本机文字识别，请选择 WindowsOcr 或 LocalOcr。不会发送图片或密钥。",
        ));
    }
    let merge = match arg("mergechapter") {
        "" | "no" => false,
        "merge" => true,
        _ => return Err(Error::step("不支持的 OCR 段落合并方式")),
    };
    let punctuation = arg("punctuationtype");
    if !matches!(punctuation, "" | "no" | "sbc" | "dbc") {
        return Err(Error::step("不支持的 OCR 标点转换方式"));
    }
    let image = arg("imgvar");
    if !image.starts_with("data:image/") {
        return Err(Error::step("请先读取图片或截图，再将图片变量绑定至 OCR"));
    }
    let (w, h, bytes) = decode_rgba(image)?;
    let language = arg("lang").to_owned();
    // 调用者可能在 STA。独立 MTA 中等待异步结果，不在界面线程切换 COM 模式。
    let (lines, raw) = std::thread::Builder::new()
        .name("windows-ocr".into())
        .spawn(move || {
            let _apartment = Apartment::init()?;
            let max = OcrEngine::MaxImageDimension().map_err(failure)?;
            if w > max || h > max {
                return Err(Error::step(format!(
                    "OCR 图片宽高不可超过 {max} 像素，请先缩小图片"
                )));
            }
            read_bitmap(&recognizer(&language)?, w, h, bytes).map_err(failure)
        })
        .map_err(|e| Error::step(e.to_string()))?
        .join()
        .map_err(|_| Error::step("Windows OCR 线程异常退出"))??;
    Ok(Values::from_iter([
        ("isSuccess".into(), true.into()),
        ("content".into(), content(&lines, merge, punctuation).into()),
        ("textList".into(), lines.into()),
        ("rawData".into(), raw.to_string().into()),
        ("rawObject".into(), raw),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::Graphics::Gdi::*;

    fn sample() -> String {
        // 使用独立内存 DC 和 32 位 DIB，不截屏，不访问剪贴板。
        const W: i32 = 720;
        const H: i32 = 128;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as _,
                biWidth: W,
                biHeight: -H,
                biBitCount: 32,
                biPlanes: 1,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let phrase = crate::desktop::wide("HELLO 123456");
        let face = crate::desktop::wide("Arial");
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let font = CreateFontW(
                -70,
                0,
                0,
                0,
                FW_NORMAL as _,
                0,
                0,
                0,
                DEFAULT_CHARSET as _,
                0,
                0,
                0,
                0,
                face.as_ptr(),
            );
            assert!(!bmp.is_null() && !font.is_null() && !bits.is_null());
            let old_bitmap = SelectObject(dc, bmp);
            let old_font = SelectObject(dc, font);
            let len = (W * H * 4) as usize;
            std::ptr::write_bytes(bits.cast::<u8>(), 255, len);
            assert_ne!(
                TextOutW(dc, 30, 24, phrase.as_ptr(), phrase.len() as i32 - 1),
                0
            );
            GdiFlush();
            let mut rgba = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
            SelectObject(dc, old_font);
            SelectObject(dc, old_bitmap);
            DeleteObject(font);
            DeleteObject(bmp);
            DeleteDC(dc);
            for px in rgba.chunks_exact_mut(4) {
                px[3] = 255;
                px.swap(0, 2);
            }
            quicker_engine::images::rgba_data_url(W as u32, H as u32, rgba).unwrap()
        }
    }

    #[test]
    fn recognizes_synthetic_text_with_installed_language() {
        let _apartment = Apartment::init().unwrap();
        let installed = OcrEngine::AvailableRecognizerLanguages().unwrap();
        if installed.Size().unwrap() == 0 {
            eprintln!("本机没有可用的 Windows OCR 语言包，跳过实际识别");
            return;
        }
        let language = if recognizer("ENG").is_ok() { "ENG" } else { "" };
        let args = json!({"operation":"WindowsOcr","imgvar":sample(),"lang":language});
        let out = execute(args.as_object().unwrap()).unwrap();
        assert_eq!(out["isSuccess"], true);
        let raw = &out["rawObject"];
        eprintln!("Windows OCR {} → {}", raw["language"], out["content"]);
        let value = out["content"].as_str().unwrap().replace(' ', "");
        assert!(
            value.contains("123456") || value.contains("HELLO"),
            "{value}"
        );
        assert_eq!(
            serde_json::from_str::<Value>(out["rawData"].as_str().unwrap()).unwrap(),
            *raw
        );
        assert_eq!(raw["lines"][0]["text"], out["textList"][0]);
        assert!(
            raw["lines"][0]["words"][0]["boundingRect"]["width"]
                .as_f64()
                .unwrap()
                > 0.
        );
    }
    #[test]
    fn local_only_no_key_disclosure() {
        for input in [
            json!({"operation":"baidu-basic","offlinemode":"OfflineOnly","apikey":"not-a-credential"}),
            json!({"operation":"WindowsOcr","offlinemode":"OnlineOnly"}),
            json!({"operation":"QuickerServerOcr"}),
            json!({}),
        ] {
            let error = execute(input.as_object().unwrap()).unwrap_err();
            assert!(error.message.contains("仅支持本机"));
            assert!(!error.message.contains("not-a-credential"));
        }
        for input in [
            json!({"operation":"LocalOcr"}),
            json!({"operation":"QuickerServerOcr","offlinemode":"OfflineOnly"}),
        ] {
            let error = execute(input.as_object().unwrap()).unwrap_err();
            assert!(error.message.contains("图片变量"));
        }
    }
    #[test]
    fn merge_and_preserve_original_text() {
        let lines = ["hello", "world!", "第二", "行。"].map(String::from);
        assert_eq!(
            content(&lines, false, "no"),
            "hello\r\nworld!\r\n第二\r\n行。"
        );
        assert_eq!(content(&lines, true, "sbc"), "hello world！\r\n第二行。");
        assert_eq!(content(&lines, true, "dbc"), "hello world!\r\n第二行.");
    }
}
