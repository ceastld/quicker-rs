#![cfg(not(target_arch = "wasm32"))]
//! 用合成数据运行完整的 PDF 动作，不需要外部阅读器或用户文档。
use quicker_engine::{
    Engine, Event, Host, Options, Program, Result, Value, Values, images::rgba_data_url,
    native::Resources,
};
use serde_json::json;
use std::{fs, path::Path, sync::atomic::Ordering};

struct Local(Resources);
impl Host for Local {
    fn native_files(&self) -> bool {
        true
    }
    fn emit(&mut self, _: &Event) -> Result<()> {
        panic!("PDF 测试不应投递系统事件")
    }
    fn desktop(&mut self, op: &str, inputs: &Values) -> Result<Values> {
        assert_eq!(op, "pdf");
        self.0.execute(op, inputs)
    }
}
fn run(root: &Path, inputs: Value, write: bool) -> Result<Values> {
    let mut host = Local(Resources::default());
    host.0.root = Some(root.to_owned());
    host.0.writable = write;
    let mut variables = vec![];
    let mut outputs = Values::new();
    for (key, kind) in [
        ("pageCount", 12),
        ("documentInfo", 10),
        ("resultPath", 0),
        ("resultPaths", 4),
        ("isSuccess", 2),
    ] {
        variables.push(json!({"key":key,"type":kind,"isOutput":true}));
        outputs.insert(key.into(), key.into());
    }
    let data = json!({"variables":variables,"steps":[{"stepRunnerKey":"sys:pdf","inputParams":inputs,"outputParams":outputs}]});
    let mut engine = Engine::new();
    engine.register("test", Program::compile(&data.to_string())?)?;
    engine.check("test", true)?;
    let report = engine.run("test", &Options::default(), &mut host)?;
    assert!(report.warnings.is_empty());
    assert_eq!(report.outputs["isSuccess"], true);
    Ok(report.outputs)
}
fn file(root: &Path, name: &str, count: usize) {
    let params = json!({"operation":"createBlank","blankPageCount":count,"outputPath":name});
    let out = run(root, params, true).unwrap();
    assert_eq!(out["pageCount"], count);
    assert!(fs::read(root.join(name)).unwrap().starts_with(b"%PDF-"));
}
fn info(root: &Path, name: &str) -> Value {
    let report = run(
        root,
        json!({"operation":"readInfo","pdfSource":name}),
        false,
    )
    .unwrap();
    assert_eq!(report["pageCount"], report["documentInfo"]["pageCount"]);
    report["documentInfo"].clone()
}

#[test]
fn pdf_sequence_merge_split_and_rotation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    file(root, "文档.pdf", 3);
    run(root,json!({"operation":"rotatePages","pdfSource":"文档.pdf","pages":"1,odd,last","pageRotation":"90","outputPath":"旋转.pdf"}),true).unwrap();
    let original = info(root, "文档.pdf");
    assert_eq!(original["pageCount"], 3);
    assert_eq!(original["pages"][0]["rotationDegrees"], 0);
    let rotated = info(root, "旋转.pdf");
    let angles = |data: &Value| {
        data["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["rotationDegrees"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(angles(&rotated), [90, 0, 90]);
    let extracted=run(root,json!({"operation":"keepSequence","pdfSource":"旋转.pdf","pages":"LAST-first,2,even","outputPath":"sub/重排.pdf"}),true).unwrap();
    assert_eq!(extracted["pageCount"], 5);
    assert_eq!(angles(&info(root, "sub/重排.pdf")), [90, 0, 90, 0, 0]);
    let deleted=run(root,json!({"operation":"delete","pdfSource":"sub/重排.pdf","pages":"even,5","outputPath":"保留.pdf"}),true).unwrap();
    assert_eq!(deleted["pageCount"], 2);
    let merged = run(
        root,
        json!({"operation":"merge","pdfSource":"保留.pdf\r\n文档.pdf","outputPath":"合并.pdf"}),
        true,
    )
    .unwrap();
    assert_eq!(merged["pageCount"], 5);
    assert_eq!(angles(&info(root, "合并.pdf")), [90, 90, 0, 0, 0]);
    let split = run(
        root,
        json!({"operation":"split","pdfSource":"合并.pdf","pages":"last,first,1"}),
        true,
    )
    .unwrap();
    assert_eq!(split["pageCount"], 2);
    assert_eq!(
        split["resultPaths"],
        json!([
            root.join("合并_pages").join("合并_001.pdf"),
            root.join("合并_pages").join("合并_005.pdf")
        ])
    );
    for (i, n) in [90, 0].iter().enumerate() {
        let file = split["resultPaths"][i].as_str().unwrap();
        assert_eq!(angles(&info(root, file)), [*n]);
    }
}

#[test]
fn inherited_page_boxes_and_content_are_isolated_after_extraction() {
    use lopdf::{Document, Stream, dictionary};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut pdf = Document::with_version("1.7");
    let parent = pdf.new_object_id();
    let mut kids = vec![];
    for marker in ["first-only", "second-only"] {
        let stream = pdf.add_object(Stream::new(
            dictionary! {},
            format!("% {marker}\n").into_bytes(),
        ));
        let id = pdf.add_object(dictionary! {"Type"=>"Page","Parent"=>parent,"Contents"=>stream});
        kids.push(lopdf::Object::Reference(id));
    }
    pdf.set_object(
        parent,
        dictionary! {"Type"=>"Pages","Count"=>2,"Kids"=>kids,
        "MediaBox"=>vec![0.into(),0.into(),250.into(),400.into()],
        "Resources"=>dictionary!{},"Rotate"=>270},
    );
    let catalog = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>parent});
    pdf.trailer.set("Root", catalog);
    pdf.save(root.join("shared.pdf")).unwrap();
    run(root,json!({"operation":"keepSequence","pdfSource":"shared.pdf","pages":"2,2","outputPath":"selected.pdf"}),true).unwrap();
    let out = info(root, "selected.pdf");
    assert_eq!(out["pages"][0]["rotationDegrees"], 270);
    assert_eq!(out["pages"][1]["widthPoints"].as_f64(), Some(250.));
    let bytes = fs::read(root.join("selected.pdf")).unwrap();
    assert!(
        !bytes
            .windows(b"first-only".len())
            .any(|w| w == b"first-only")
    );
    let copy = Document::load_mem(&bytes).unwrap();
    let pages = copy.get_pages();
    assert_ne!(pages[&1], pages[&2]);
    for page in pages.into_values() {
        assert_eq!(
            copy.get_page_content(page).trim_ascii_end(),
            b"% second-only"
        );
    }
    run(root,json!({"operation":"rotatePages","pdfSource":"shared.pdf","pages":"last","pageRotation":90,"outputPath":"normalized.pdf"}),true).unwrap();
    let rotated = info(root, "normalized.pdf");
    assert_eq!(rotated["pages"][0]["rotationDegrees"], 270);
    assert_eq!(rotated["pages"][1]["rotationDegrees"], 0);
}

#[test]
fn blank_layout_and_unicode_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let made=run(root,json!({"operation":"createBlank","pageSize":"custom","customPageWidthMm":100,"customPageHeightMm":150,"orientation":"landscape"}),true).unwrap();
    let path = Path::new(made["resultPath"].as_str().unwrap());
    assert_eq!(path.parent(), Some(root));
    run(root,json!({"operation":"setInfoField","pdfSource":path,"infoField":"title","infoValue":"版本 ☀️ · 示例","outputPath":"title.pdf"}),true).unwrap();
    run(root,json!({"operation":"setInfoField","pdfSource":"title.pdf","infoField":"author","infoValue":"测试","outputPath":"作者.pdf"}),true).unwrap();
    let doc = info(root, "作者.pdf");
    assert_eq!(doc["title"], "版本 ☀️ · 示例");
    assert_eq!(doc["author"], "测试");
    assert_eq!(doc["pdfHeaderVersion"], 17);
    let page = &doc["pages"][0];
    assert!((page["widthPoints"].as_f64().unwrap() - 150. * 72. / 25.4).abs() < 0.01);
    assert!((page["heightPoints"].as_f64().unwrap() - 100. * 72. / 25.4).abs() < 0.01);
    assert_eq!(info(root, path.to_str().unwrap())["title"], "");
}

#[test]
fn images_and_shared_resources_survive_reordering() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let red = rgba_data_url(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 0]).unwrap();
    let blue = rgba_data_url(1, 1, vec![0, 0, 255, 255]).unwrap();
    run(root,json!({"operation":"imagesToPdf","imageSource":[red,blue],"pageSize":"image","outputPath":"图.pdf"}),true).unwrap();
    run(root,json!({"operation":"keepSequence","pdfSource":"图.pdf","pages":"2,1,2","outputPath":"序列.pdf"}),true).unwrap();
    let read_pixels = |file: &str| {
        let pdf = lopdf::Document::load(root.join(file)).unwrap();
        let mut pixels = vec![];
        for page in pdf.page_iter() {
            let dict = pdf.get_dictionary(page).unwrap();
            let images = dict
                .get(b"Resources")
                .unwrap()
                .as_dict()
                .unwrap()
                .get(b"XObject")
                .unwrap()
                .as_dict()
                .unwrap();
            let id = images.get(b"Im0").unwrap().as_reference().unwrap();
            let stream = pdf.get_object(id).unwrap().as_stream().unwrap();
            let bytes = stream
                .decompressed_content()
                .unwrap_or_else(|_| stream.content.clone());
            pixels.push(bytes);
            let drawing = pdf.get_page_content(page);
            assert!(std::str::from_utf8(&drawing).unwrap().contains("/Im0 Do"));
        }
        pixels
    };
    let source = read_pixels("图.pdf");
    assert_eq!(source, [vec![255, 0, 0, 255, 255, 255], vec![0, 0, 255]]);
    let out = read_pixels("序列.pdf");
    assert_eq!(out, [&source[1], &source[0], &source[1]].map(Clone::clone));
    run(
        root,
        json!({"operation":"merge","pdfSource":["图.pdf","序列.pdf"],"outputPath":"all.pdf"}),
        true,
    )
    .unwrap();
    assert_eq!(read_pixels("all.pdf"), [source, out].concat());
}

#[test]
fn rejects_bad_page_ranges_conflicts_and_invalid_sources_before_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    file(root, "src.pdf", 3);
    let bytes = fs::read(root.join("src.pdf")).unwrap();
    for arg in [
        json!({"operation":"keepSequence","pdfSource":"src.pdf","pages":"0","outputPath":"bad.pdf"}),
        json!({"operation":"delete","pdfSource":"src.pdf","pages":"all","outputPath":"bad.pdf"}),
        json!({"operation":"rotatePages","pdfSource":"src.pdf","pageRotation":45,"outputPath":"bad.pdf"}),
        json!({"operation":"keepSequence","pdfSource":"src.pdf","pages":"4","outputPath":"bad.pdf"}),
        json!({"operation":"merge","pdfSource":["src.pdf","absent.pdf"],"outputPath":"bad.pdf"}),
        json!({"operation":"createBlank","blankPageCount":0,"outputPath":"bad.pdf"}),
        json!({"operation":"createBlank","blankPageCount":100000,"outputPath":"bad.pdf"}),
        json!({"operation":"createBlank","outputPath":"src.pdf","overwrite":true}),
        json!({"operation":"createBlank","outputPath":"bad.txt"}),
        json!({"operation":"setPassword","pdfSource":"src.pdf","outputPath":"bad.pdf"}),
        json!({"operation":"readInfo","pdfSource":"src.pdf","password":"not-accepted"}),
    ] {
        assert!(run(root, arg, true).is_err());
    }
    assert!(!root.join("bad.pdf").exists());
    assert_eq!(fs::read(root.join("src.pdf")).unwrap(), bytes);
    fs::create_dir(root.join("out")).unwrap();
    fs::write(root.join("out/src_002.pdf"), b"existing").unwrap();
    let split = json!({"operation":"split","pdfSource":"src.pdf","outputFolder":"out"});
    assert!(run(root, split, true).is_err());
    assert!(!root.join("out/src_001.pdf").exists());
    assert_eq!(fs::read(root.join("out/src_002.pdf")).unwrap(), b"existing");
    fs::write(root.join("invalid.pdf"), b"this is not a PDF").unwrap();
    assert!(
        run(
            root,
            json!({"operation":"readInfo","pdfSource":"invalid.pdf"}),
            false
        )
        .is_err()
    );
}

#[test]
fn permission_and_cancellation_keep_outputs_out_of_the_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let inputs = json!({"operation":"createBlank","outputPath":"result.pdf"});
    assert_eq!(run(root, inputs, false).unwrap_err().code, "PERMISSION");
    for dest in ["../result.pdf", "OneDrive/result.pdf", "Dropbox/result.pdf"] {
        let args = json!({"operation":"createBlank","outputPath":dest});
        assert_eq!(run(root, args, true).unwrap_err().code, "PERMISSION");
    }
    let p = json!({"operation":"createBlank","outputpath":"result.pdf"});
    let opts = Options::default();
    let mut res = Resources::for_run(&opts);
    res.root = Some(root.to_owned());
    res.writable = true;
    opts.cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        res.execute("pdf", p.as_object().unwrap()).unwrap_err().code,
        "CANCELLED"
    );
    assert!(!root.join("result.pdf").exists());
}
