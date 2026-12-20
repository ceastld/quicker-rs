#![cfg(not(target_arch = "wasm32"))]

use quicker_engine::{
    Result, Value, Values,
    images::{self, decode_rgba, rgba_data_url},
};
use serde_json::json;
use std::path::Path;

fn run(op: &str, params: Value, root: Option<&Path>, writable: bool) -> Result<Values> {
    let inputs = params
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.to_lowercase(), v.clone()))
        .collect();
    images::execute(op, &inputs, root, writable)
}
fn memory(op: &str, params: Value) -> Result<Values> {
    run(op, params, None, false)
}
fn sample() -> String {
    rgba_data_url(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 128]).unwrap()
}
fn transform(params: Value) -> (u32, u32, Vec<u8>) {
    let out = memory("imgprocess", params).unwrap();
    decode_rgba(out["result"].as_str().unwrap()).unwrap()
}

#[test]
fn image_values_preserve_bytes_and_check_mime() {
    let source = sample();
    assert!(source.starts_with("data:image/png;base64,"));
    let b64 = memory("imgtobase64", json!({"img":source})).unwrap();
    let data = b64["code"].as_str().unwrap();
    assert!(!data.contains(','));
    let original = memory(
        "imgtobase64",
        json!({"type":"base64ToImg","base64":format!("\r\n{}",data)}),
    )
    .unwrap();
    assert_eq!(original["img"], source);
    let header = memory(
        "imgtobase64",
        json!({"addHeader":true,"img":source.replace("png","jpeg")}),
    )
    .unwrap();
    assert_eq!(header["code"], source);
    let info = memory("imageinfo", json!({"bmpVar":data})).unwrap();
    assert_eq!(
        (info["width"].as_u64(), info["height"].as_u64()),
        (Some(2), Some(1))
    );
    assert_eq!(info["fileTypeFromData"], "PNG");
    assert_eq!(info["isTakenDateTimeEmpty"], true);
    assert_eq!(info["dateTimeOriginal"], "0001-01-01T00:00:00Z");
    assert!(info["exifData"].as_object().unwrap().is_empty());
    assert_eq!(decode_rgba(data).unwrap(), decode_rgba(&source).unwrap());
}

#[test]
fn exif_orientation_swaps_dimensions_only_on_request() {
    use image::{DynamicImage, ImageFormat};
    use std::io::Cursor;
    let mut jpeg = Cursor::new(vec![]);
    DynamicImage::new_rgb8(4, 2)
        .write_to(&mut jpeg, ImageFormat::Jpeg)
        .unwrap();
    // 一个 APP1 段，主 IFD 含 Orientation = 6 与 DateTime。
    let exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\x32\x01\x02\0\x14\0\0\0\x26\0\0\0\0\0\0\x002026:02:03 19:56:33\0";
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1];
    bytes.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    bytes.extend_from_slice(exif);
    bytes.extend_from_slice(&jpeg.get_ref()[2..]);
    let image = images::image_data(&bytes).unwrap();
    let info = memory("imageinfo", json!({"bmpVar":image,"autoRotate":true})).unwrap();
    assert_eq!(info["width"], 2);
    assert_eq!(info["height"], 4);
    assert_eq!(info["rotateDegree"], 90);
    assert_eq!(info["isTakenDateTimeEmpty"], true);
    assert_eq!(info["dateTimeOriginal"], "2026-02-03T19:56:33");
    assert_eq!(info["rawExifData"]["Orientation"], json!([6]));
    assert_eq!(
        memory("imageinfo", json!({"bmpVar":image})).unwrap()["width"],
        4
    );
}

#[test]
fn pixel_processing_preserves_alpha_and_aspect_ratio() {
    let source = sample();
    let (w, h, bytes) = transform(json!({"img":source,"type":"Rotate","rotation":"1"}));
    assert_eq!((w, h), (1, 2));
    assert_eq!(bytes, decode_rgba(&source).unwrap().2);
    let (_, _, inverse) = transform(json!({"img":source,"type":"Invert"}));
    assert_eq!(inverse, [0, 255, 255, 255, 255, 255, 0, 128]);
    let (_, _, gray) = transform(json!({"img":source,"type":"GrayScale"}));
    assert_eq!(gray[0], gray[1]);
    assert_eq!(gray[1], gray[2]);
    assert_eq!(gray[7], 128);
    let (w, h, _) = transform(json!({"img":source,"type":"resize_percent","resizePercent":300}));
    assert_eq!((w, h), (6, 3));
    let (w, h, _) = transform(json!({"img":source,"type":"resize_pixel","maxWidth":100}));
    assert_eq!((w, h), (2, 1));
    let (w, h, _) = transform(json!({"img":source,"type":"resize_pixel","maxWidth":1}));
    assert_eq!((w, h), (1, 1));
}

#[test]
fn qr_unicode_roundtrip_with_quiet_zone_and_logo() {
    for params in [
        json!({"code":"你好，Rust！🦀"}),
        json!({"code":"https://example.org/123456789","icon":sample(),"darkColor":"#FF002244","pixelsPerModule":9}),
    ] {
        let qr = memory("createqrcode", params.clone()).unwrap();
        let svg = qr["svg"].as_str().unwrap();
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
        assert!(qr["ascii"].as_str().unwrap().contains("██"));
        let found = memory("readqrcode", json!({"img":qr["img"]})).unwrap();
        assert_eq!(found["code"], params["code"]);
        assert_eq!(found["codeList"], json!([params["code"]]));
        assert_eq!(found["barcodFormat"], "QR_CODE");
    }
    let compact = memory(
        "createqrcode",
        json!({"code":"1","drawQuietZones":false,"pixelsPerModule":2}),
    )
    .unwrap();
    assert_eq!(decode_rgba(compact["img"].as_str().unwrap()).unwrap().0, 42);
}

#[test]
fn images_use_the_authorized_directory_and_never_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let root = Some(dir.path());
    let source = sample();
    let params = json!({"content":source,"filePath":"原图.png"});
    assert_eq!(
        memory("writeimagefile", params.clone()).unwrap_err().code,
        "PERMISSION"
    );
    assert_eq!(
        run("writeimagefile", params.clone(), root, false)
            .unwrap_err()
            .code,
        "PERMISSION"
    );
    run("writeimagefile", params.clone(), root, true).unwrap();
    assert!(run("writeimagefile", params, root, true).is_err());
    for file in ["../bad.png", "OneDrive/bad.png", "Dropbox/bad.png"] {
        assert_eq!(
            run(
                "writeimagefile",
                json!({"content":source,"filePath":file}),
                root,
                true
            )
            .unwrap_err()
            .code,
            "PERMISSION"
        );
    }
    let original = run(
        "imgtobase64",
        json!({"img":"原图.png","addHeader":true}),
        root,
        false,
    )
    .unwrap();
    assert_eq!(original["code"], source);
    run(
        "writeimagefile",
        json!({"content":source,"filePath":"转换.jpg","quality":"90"}),
        root,
        true,
    )
    .unwrap();
    let info = run(
        "imageinfo",
        json!({"sourceType":"file","bmpFile":"转换.jpg","missingExifDateFallback":"lastWriteTime"}),
        root,
        false,
    )
    .unwrap();
    assert_eq!(info["fileTypeFromData"], "JPEG");
    assert_ne!(info["dateTimeOriginal"], "0001-01-01T00:00:00Z");
    run(
        "imgprocess",
        json!({"type":"GenerateIco","img":source,"iconFilePath":"icon.ico","iconSize":"16,32,64"}),
        root,
        true,
    )
    .unwrap();
    let ico = run(
        "imageinfo",
        json!({"sourceType":"file","bmpFile":"icon.ico"}),
        root,
        false,
    )
    .unwrap();
    assert_eq!(ico["fileTypeFromData"], "ICO");
    assert_eq!(ico["width"], 64);
}

#[test]
fn reject_oversized_malformed_and_unsupported_inputs() {
    assert!(decode_rgba("data:image/png;base64,ABCD").is_err());
    assert!(decode_rgba("data:text/plain;base64,YQ==").is_err());
    assert!(rgba_data_url(2, 2, vec![0; 17]).is_err());
    assert_eq!(
        rgba_data_url(10_000, 10_000, vec![]).unwrap_err().code,
        "LIMIT"
    );
    assert!(memory("imgprocess", json!({"img":sample(),"resizePercent":"1e20"})).is_err());
    assert!(memory("imgprocess", json!({"img":sample(),"type":"Filters"})).is_err());
    assert!(memory("readqrcode", json!({"img":sample(),"tryNetwork":true})).is_err());
    assert!(
        memory(
            "createqrcode",
            json!({"code":"test","saveToPdfPath":"a.pdf"})
        )
        .is_err()
    );
    assert!(
        memory(
            "createqrcode",
            json!({"code":"test","pixelsPerModule":u32::MAX})
        )
        .is_err()
    );
    assert!(memory("createqrcode", json!({"code":"test","pixelsPerModule":0})).is_err());
}
