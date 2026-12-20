//! 只向本次测试启动的隐藏窗口发消息，不向用户桌面合成键鼠事件。
use quicker_windows::{
    desktop::wide,
    next::{self, Auth, Login},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    process::{Child, Command},
    thread,
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};
struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}
fn wait(mut condition: impl FnMut() -> bool) {
    for _ in 0..150 {
        if condition() {
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
    panic!("等待执行器响应超时");
}
fn control(hwnd: HWND, id: i32) -> String {
    let mut buf = [0; 512];
    let n = unsafe {
        SendMessageW(
            GetDlgItem(hwnd, id),
            WM_GETTEXT,
            buf.len(),
            buf.as_mut_ptr() as _,
        )
    } as usize;
    String::from_utf16_lossy(&buf[..n])
}
fn expect(hwnd: HWND, text: &str) {
    let mut last = String::new();
    for _ in 0..150 {
        last = control(hwnd, 416);
        if last.contains(text) {
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
    panic!("预期 {text}，实际 {last}");
}
fn run(use_next: bool) {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("next.bin");
    let config = dir.path().join("triggers.json");
    let profile = dir.path().canonicalize().unwrap();
    let tag = format!(
        "{:x}",
        Sha256::digest(profile.to_string_lossy().to_lowercase())
    );
    let name = wide(&format!("Quicker RS · 常驻执行器   [{}]", &tag[..6]));
    let mut search = String::new();
    let mut steps = 3;
    if use_next {
        let snapshot = next::pull(
            &cache,
            Login {
                origin: "http://127.0.0.1:5098".into(),
                auth: Auth::Token("one-shot".to_owned().into()),
                remember: false,
            },
            None,
            |_, _| {},
        )
        .unwrap();
        let lib = next::Library::compile(&snapshot);
        verify_next_examples(&lib);
        let chrome = lib.sections("CHROME.EXE");
        let other = lib.sections("editor.exe");
        assert_eq!(chrome.len(), 2);
        assert_eq!(other.len(), 1);
        assert_eq!(chrome[0].name, "浏览器工具");
        assert_eq!(chrome[0].color, Some(0x16a486));
        assert_eq!(chrome[0].keys.len(), 1);
        assert_eq!(chrome[1].keys, other[0].keys);
        assert_eq!(chrome[1].keys.len(), 2);
        assert_eq!(chrome[0].keys[0], chrome[1].keys[0]);
        assert_eq!(lib.current("chrome.exe").len(), 2);
        let item = lib
            .actions
            .iter()
            .find(|a| a.flow.as_deref() == Some("32c42e87-58cb-49df-a85e-93f716504b07"))
            .unwrap_or_else(|| {
                panic!(
                    "示例中没有组合动作 {:?}",
                    lib.actions.iter().map(|a| &a.operation).collect::<Vec<_>>()
                )
            });
        let result = lib
            .engine
            .run(
                item.flow.as_ref().unwrap(),
                &Default::default(),
                &mut quicker_engine::MemoryHost::default(),
            )
            .unwrap();
        assert!(result.events.is_empty(), "只用没有桌面操作的模拟动作");
        steps = result.steps;
        search = item.key.rsplit(':').next().unwrap().to_owned();
        next::end_temporary_session(&snapshot);
    }
    fs::write(&config, r#"{"bindings":[]}"#).unwrap();
    let exe = env!("CARGO_BIN_EXE_quicker-daemon");
    let mut child = Owned(
        Command::new(exe)
            .arg("--profile")
            .arg(&profile)
            .spawn()
            .unwrap(),
    );
    unsafe {
        let mut hwnd = std::ptr::null_mut();
        wait(|| {
            hwnd = FindWindowW(w!("#32770"), name.as_ptr());
            !hwnd.is_null() && !GetDlgItem(hwnd, 416).is_null() && !control(hwnd, 416).is_empty()
        });
        let mut pid = 0;
        assert_eq!(IsWindowVisible(hwnd), 0, "默认启动不应弹出管理窗口");
        GetWindowThreadProcessId(hwnd, &mut pid);
        assert_eq!(pid, child.0.id());
        let post = |id| assert_ne!(PostMessageW(hwnd, WM_COMMAND, id, 0), 0);
        if !use_next {
            let file = dir.path().join("safe.json");
            fs::write(&file,r#"{"steps":[{"stepRunnerKey":"sys:comment"},{"stepRunnerKey":"sys:comment"},{"stepRunnerKey":"sys:comment"}]}"#).unwrap();
            let config_body = serde_json::json!({"bindings":[{"trigger":"Ctrl+Alt+Shift+F19","target":format!("file:{}",file.display())}]});
            fs::write(&config, config_body.to_string()).unwrap();
            post(414);
            wait(|| SendMessageW(GetDlgItem(hwnd, 407), LB_GETCOUNT, 0, 0) == 1);
        } else {
            SendMessageW(
                GetDlgItem(hwnd, 404),
                WM_SETTEXT,
                0,
                wide(&search).as_ptr() as _,
            );
            wait(|| SendMessageW(GetDlgItem(hwnd, 406), LB_GETCOUNT, 0, 0) == 1);
            SendMessageW(
                GetDlgItem(hwnd, 409),
                WM_SETTEXT,
                0,
                wide("Ctrl+Alt+Shift+F20").as_ptr() as _,
            );
            post(412);
            expect(hwnd, "已保存");
            let saved = fs::read_to_string(&config).unwrap();
            assert!(saved.contains(&search) && saved.contains("next:"));
        }
        let vkey = if use_next { VK_F20 } else { VK_F19 };
        let mods = MOD_CONTROL | MOD_SHIFT | MOD_ALT;
        assert_eq!(
            RegisterHotKey(std::ptr::null_mut(), 825, mods, vkey.into()),
            0
        );
        PostMessageW(hwnd, WM_HOTKEY, 1, 0);
        expect(hwnd, &format!("{steps} 步"));
        println!("{}", control(hwnd, 416));
        post(415);
        expect(hwnd, "已暂停");
        assert_ne!(
            RegisterHotKey(std::ptr::null_mut(), 825, mods, vkey.into()),
            0
        );
        UnregisterHotKey(std::ptr::null_mut(), 825);
        post(415);
        expect(hwnd, "已恢复");
        assert_eq!(
            RegisterHotKey(std::ptr::null_mut(), 825, mods, vkey.into()),
            0
        );
        if use_next {
            next::clear(&cache).unwrap();
            wait(|| control(hwnd, 401).contains("尚未登录"));
            assert_ne!(
                RegisterHotKey(std::ptr::null_mut(), 825, mods, vkey.into()),
                0
            );
            UnregisterHotKey(std::ptr::null_mut(), 825);
        }
        assert!(
            Command::new(exe)
                .arg("--quit")
                .arg("--profile")
                .arg(&profile)
                .status()
                .unwrap()
                .success()
        );
        wait(|| child.0.try_wait().unwrap().is_some());
        assert!(child.0.wait().unwrap().success());
    }
}
#[test]
fn local_resident() {
    run(false)
}
#[test]
#[ignore = "先运行 node tools/next-resident-demo.mjs <quicker-next 路径>"]
fn next_resident() {
    run(true)
}

// 从模拟账号的拉取结果直接运行，避免把原动作翻译成只对本地测试有效的替代格式。
fn verify_next_examples(lib: &next::Library) {
    use quicker_engine::{Event, Host, MemoryHost, Options, Result, Values, native::Resources};
    let id = |name: &str| {
        let a = lib
            .actions
            .iter()
            .find(|a| a.name == name)
            .unwrap_or_else(|| panic!("缺少 Next 示例 {name}"));
        a.flow
            .as_deref()
            .unwrap_or_else(|| panic!("无法编译 {name} · {}", a.operation))
    };
    let mut host = MemoryHost {
        selection: Some("  项目 甲 \n\t\n 乙 \n  乙".into()),
        clipboard: Some("https://example.test/a\nwww.example.test\nhttps://example.test/a".into()),
    };
    let text = lib
        .engine
        .run(id("清理选中文本"), &Options::default(), &mut host)
        .unwrap();
    assert!(
        text.events
            .iter()
            .any(|e| matches!(e,Event::Text{text,..} if text=="项目 甲\r\n乙\r\n乙"))
    );
    lib.engine
        .run(id("剪贴板网址去重"), &Options::default(), &mut host)
        .unwrap();
    assert_eq!(
        host.clipboard.as_deref(),
        Some("https://example.test/a\r\nwww.example.test")
    );
    host.clipboard = Some("无网址，不改原文".into());
    lib.engine
        .run(id("剪贴板网址去重"), &Options::default(), &mut host)
        .unwrap();
    assert_eq!(host.clipboard.as_deref(), Some("无网址，不改原文"));
    struct Scoped(Resources);
    impl Host for Scoped {
        fn native_files(&self) -> bool {
            true
        }
        fn desktop(&mut self, k: &str, p: &Values) -> Result<Values> {
            assert!(matches!(k, "fileoperation" | "checkpathexists"));
            self.0.execute(k, p)
        }
        fn emit(&mut self, _: &Event) -> Result<()> {
            panic!("文件清单不应产生桌面输出")
        }
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("首项.json"), b"abc").unwrap();
    fs::write(dir.path().join("忽略.md"), b"xyz").unwrap();
    let mut options = Options::default();
    options.inputs.insert(
        "目录".into(),
        dir.path().to_string_lossy().to_string().into(),
    );
    let mut resources = Resources::for_run(&options);
    resources.root = Some(dir.path().into());
    let files = lib
        .engine
        .run(id("目录文件清单"), &options, &mut Scoped(resources))
        .unwrap();
    assert_eq!(files.outputs["数量"], 1);
    let csv = files.return_value.as_str().unwrap();
    assert!(csv.contains("首项.json") && !csv.contains("忽略.md"));
    assert!(
        csv.to_lowercase()
            .contains("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
}
