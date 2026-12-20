#![cfg(not(target_arch = "wasm32"))]
use quicker_engine::{Result, Value, Values, files::execute};
use serde_json::json;
use std::{fs, io::Write, path::Path};
use tempfile::tempdir;

fn run(root: &Path, write: bool, step: &str, p: Value) -> Result<Values> {
    execute(root, write, step, p.as_object().unwrap())
}

#[test]
fn text_encoding_bom_and_append() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for enc in [
        "utf-8", "utf-16", "utf-16BE", "utf-32", "default", "us-ascii",
    ] {
        let name = format!("文件-{enc}.txt");
        let data = if enc == "us-ascii" {
            "abc"
        } else {
            "示例中文"
        };
        let mut p = json!({"filepath":name,"content":format!("{data}\r\nA\rB"),"encoding":enc,"addutf8bom":true,"newlinechars":"LF","addnewline":true});
        assert_eq!(
            run(root, false, "sys:writetextfile", p.clone())
                .unwrap_err()
                .code,
            "PERMISSION"
        );
        assert!(!root.join(&name).exists());
        run(root, true, "sys:writetextfile", p.clone()).unwrap();
        assert!(run(root, true, "writetextfile", p.clone()).is_err());
        p["appendmode"] = json!(true);
        run(root, true, "writetextfile", p).unwrap();
        let read = run(
            root,
            false,
            "readfile",
            json!({"path":name,"encoding":"auto"}),
        )
        .unwrap();
        assert_eq!(read["txt"], format!("{data}\nA\nB\n").repeat(2));
    }
    assert!(
        run(
            root,
            true,
            "writetextfile",
            json!({"filepath":"bad","content":"非 ASCII","encoding":"us-ascii"})
        )
        .is_err()
    );
    assert!(!root.join("bad").exists());
}

#[test]
fn file_info_hashes_and_scope() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.txt"), b"abc").unwrap();
    let info = run(root, false, "checkpathexists", json!({"path":"a.txt"})).unwrap();
    assert_eq!(info["fileLength"], 3);
    assert_eq!(info["isFile"], true);
    assert_eq!(
        info["sha256hash"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(info["md5hash"], "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(info["sha1hash"], "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(info["crc32hash"], "352441c2");
    let missing = run(root, false, "checkpathexists", json!({"path":"missing"})).unwrap();
    assert_eq!(missing["isExists"], false);
    let cheap = run(
        root,
        false,
        "checkpathexists",
        json!({"path":"a.txt","_outputs":["isFile"]}),
    )
    .unwrap();
    assert_eq!(cheap["sha256hash"], "");
    assert_eq!(
        quicker_engine::files::read_bytes(root, "a.txt", 2)
            .unwrap_err()
            .code,
        "LIMIT"
    );
    assert!(quicker_engine::files::write_new(root, true, "a.txt", b"overwrite").is_err());
}

#[test]
fn enumerate_copy_rename_and_count() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let op = |p| run(root, true, "fileoperation", p).unwrap();
    op(json!({"type":"makeDir","path":"a/b"}));
    op(json!({"type":"createFile","path":"a/b/.env"}));
    fs::write(root.join("a/A.txt"), b"one").unwrap();
    fs::write(root.join("a/b/B.csv"), b"two").unwrap();
    let files =
        op(json!({"type":"enumFiles","path":"a","isall":true,"searchpattern":".TXT;?.csv"}));
    assert_eq!(
        files["files"],
        json!([
            root.join("a").join("A.txt"),
            root.join("a").join("b").join("B.csv")
        ])
    );
    let dirs = op(json!({"type":"enumDirs","path":"a","searchpattern":"regex:^b$"}));
    assert_eq!(dirs["files"], json!([root.join("a").join("b")]));
    let info = run(root, false, "checkpathexists", json!({"path":"a"})).unwrap();
    assert_eq!(info["fileCount"], 3);
    assert_eq!(info["totalLength"], 6);
    op(json!({"type":"copyInto","path":"a","dstpath":"clone"}));
    op(json!({"type":"rename","path":"clone/a/b/B.csv","dstpath":"C.txt"}));
    op(json!({"type":"moveInto","path":"clone/a/b/C.txt","dstpath":"export"}));
    assert_eq!(fs::read(root.join("export/C.txt")).unwrap(), b"two");
    assert_eq!(fs::read(root.join("a/b/B.csv")).unwrap(), b"two");
    for p in [
        json!({"type":"copyTo","path":"a/A.txt","dstpath":"a/b/B.csv","overwrite":true}),
        json!({"type":"deleteFile","path":"a/A.txt"}),
        json!({"type":"moveFile","path":"a/A.txt","dstpath":"a/b/B.csv","overwrite":true}),
        json!({"type":"copyInto","path":"a","dstpath":"a/sub"}),
    ] {
        assert!(run(root, true, "fileoperation", p).is_err());
    }
    assert_eq!(fs::read(root.join("a/A.txt")).unwrap(), b"one");
    assert_eq!(fs::read(root.join("a/b/B.csv")).unwrap(), b"two");
}

#[test]
fn pure_path_operations() {
    let root = Path::new("");
    let info = run(
        root,
        false,
        "pathextraction",
        json!({"path":"docs/report.tar.gz","operation":"changeExt","newextension":"txt"}),
    )
    .unwrap();
    assert_eq!(info["name"], "report.tar.gz");
    assert_eq!(info["nameNoExt"], "report.tar");
    assert_eq!(info["ext"], ".gz");
    assert_eq!(info["path"], "docs");
    assert_eq!(
        info["resultPath"],
        json!(Path::new("docs").join("report.tar.txt"))
    );
    let combined = run(
        root,
        false,
        "pathextraction",
        json!({"path":"a","operation":"combine","path2":"b","path4":"d"}),
    )
    .unwrap();
    assert_eq!(
        combined["resultPath"],
        json!(Path::new("a").join("b").join("d"))
    );
    assert!(
        run(
            root,
            false,
            "pathextraction",
            json!({"path":"f","operation":"changeName","newfilename":"../escape"})
        )
        .is_err()
    );
}

#[test]
fn zip_roundtrip_empty_subdirectory_and_no_overwrite() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("资料/空")).unwrap();
    fs::write(root.join("资料/数据.txt"), b"abc").unwrap();
    let pack = json!({"type":"Zip","sourcepath":"资料","targetzipfile":".","keepbasefolder":true,"comment":"备注"});
    assert_eq!(
        run(root, false, "zip", pack.clone()).unwrap_err().code,
        "PERMISSION"
    );
    let zip = run(root, true, "zip", pack.clone()).unwrap();
    assert_eq!(zip["resultPath"], json!(root.join("资料.zip")));
    assert!(run(root, true, "zip", pack).is_err());
    let unzip = json!({"type":"Unzip","sourcezipfile":zip["resultPath"],"outputpath":"out","overwrite":true});
    run(root, true, "zip", unzip.clone()).unwrap();
    assert!(root.join("out/资料/空").is_dir());
    assert_eq!(fs::read(root.join("out/资料/数据.txt")).unwrap(), b"abc");
    fs::write(root.join("out/资料/数据.txt"), b"changed").unwrap();
    assert!(run(root, true, "zip", unzip).is_err());
    assert_eq!(
        fs::read(root.join("out/资料/数据.txt")).unwrap(),
        b"changed"
    );
}

#[test]
fn zip_rejects_unsafe_entries_before_writing() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for malicious in [
        "../escaped",
        "a/../../escaped",
        "..\\escaped",
        "C:/outside",
        "CON.txt",
        "b:stream",
        "OneDrive/x",
        "SAFE.TXT",
    ] {
        let file = fs::File::create(root.join("bad.zip")).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        for name in ["safe.txt", malicious] {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"entry").unwrap();
        }
        writer.finish().unwrap();
        let p = json!({"type":"Unzip","sourcezipfile":"bad.zip","outputpath":"out"});
        assert!(run(root, true, "zip", p).is_err(), "{malicious}");
        assert!(!root.join("out").exists());
        assert!(!root.join("escaped").exists());
    }
}

#[test]
fn sandbox_rejects_link_cloud_device_and_escape() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("inside");
    fs::create_dir(&root).unwrap();
    let outside = dir.path().join("private.txt");
    fs::write(&outside, b"private").unwrap();
    fs::hard_link(&outside, root.join("linked.txt")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path(), root.join("link")).unwrap();
    #[cfg(windows)]
    let _ = std::os::windows::fs::symlink_dir(dir.path(), root.join("link"));
    for path in [
        "../private.txt",
        "linked.txt",
        "OneDrive/file",
        "Dropbox/a",
        "iCloud Drive/b",
        "x.txt:stream",
        "NUL.txt",
        outside.to_str().unwrap(),
    ] {
        assert_eq!(
            run(&root, false, "readfile", json!({"path":path}))
                .unwrap_err()
                .code,
            "PERMISSION",
            "{path}"
        );
        assert!(
            run(
                &root,
                true,
                "writetextfile",
                json!({"filepath":path,"appendmode":true,"content":"x"})
            )
            .is_err()
        );
    }
    if root.join("link").is_symlink() {
        assert_eq!(
            run(&root, false, "readfile", json!({"path":"link/private.txt"}))
                .unwrap_err()
                .code,
            "PERMISSION"
        );
        assert!(
            run(
                &root.join("link"),
                false,
                "readfile",
                json!({"path":"private.txt"})
            )
            .is_err()
        );
    }
    assert_eq!(fs::read(outside).unwrap(), b"private");
}

#[test]
fn watch_waits_for_creation_and_times_out() {
    use std::{thread, time::Duration};
    let dir = tempdir().unwrap();
    let root = dir.path();
    let path = root.join("new.txt");
    thread::scope(|s| {
        s.spawn(|| {
            thread::sleep(Duration::from_millis(250));
            fs::write(&path, b"created").unwrap();
        });
        let changed = run(
            root,
            false,
            "filesystemwatch",
            json!({"path":".","waitseconds":3,"filter":"*.txt"}),
        )
        .unwrap();
        assert_eq!(changed["changedType"], "Created");
        assert_eq!(changed["fullPath"], json!(path));
    });
    assert_eq!(
        run(
            root,
            false,
            "filesystemwatch",
            json!({"path":".","waitseconds":0.01})
        )
        .unwrap_err()
        .code,
        "TIMEOUT"
    );
}
