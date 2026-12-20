//! 系统查询只针对测试进程、临时路径及系统元数据。窗口动作仅允许测试线程创建的隐藏窗口。
use super::{
    HOST_COMMAND, OPEN_MANAGEMENT, OPEN_PANEL, STOP_ACTIONS, TOGGLE_PAUSE, window_command,
};
use crate::{
    desktop::{Target, wide},
    pictures, win_actions,
};
use quicker_engine::{Engine, Event, Host, Options, Program, Report, Result, Value, Values};
use serde_json::json;
use std::{
    ptr::{null, null_mut},
    sync::OnceLock,
};
use windows_sys::Win32::{
    Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*,
};

const TITLE: &str = "Quicker RS 隐藏测试窗口";
unsafe extern "system" fn hidden_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // 仅响应自建窗口的离屏打印。印刷内容完全由测试提供。
    unsafe {
        if matches!(msg, WM_PRINT | WM_PRINTCLIENT) {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect);
            let color = CreateSolidBrush(0x00332211);
            FillRect(wp as HDC, &rect, color);
            DeleteObject(color);
            return 0;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

struct Hidden(HWND);
impl Drop for Hidden {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
impl Hidden {
    fn new() -> Self {
        static CLASS: OnceLock<u16> = OnceLock::new();
        let name = wide("QuickerRS_Test_Window_Behavior");
        unsafe {
            let instance = GetModuleHandleW(null());
            let atom = *CLASS.get_or_init(|| {
                RegisterClassW(&WNDCLASSW {
                    lpszClassName: name.as_ptr(),
                    lpfnWndProc: Some(hidden_proc),
                    hInstance: instance,
                    ..Default::default()
                })
            });
            assert_ne!(atom, 0);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                name.as_ptr(),
                wide(TITLE).as_ptr(),
                WS_POPUP,
                0,
                0,
                80,
                64,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            assert!(!hwnd.is_null());
            let window = Self(hwnd);
            assert_eq!(IsWindowVisible(hwnd), 0);
            window
        }
    }
    fn run(&mut self, data: Value) -> Report {
        let mut engine = Engine::new();
        engine
            .register("test", Program::compile(&data.to_string()).unwrap())
            .unwrap();
        engine.check("test", false).unwrap();
        let report = engine.run("test", &Options::default(), self).unwrap();
        assert!(report.warnings.is_empty());
        assert_eq!(unsafe { IsWindowVisible(self.0) }, 0);
        report
    }
}
impl Host for Hidden {
    fn emit(&mut self, _: &Event) -> Result<()> {
        panic!("不应向桌面投递输入事件")
    }
    fn desktop(&mut self, key: &str, p: &Values) -> Result<Values> {
        assert_eq!(unsafe { IsWindowVisible(self.0) }, 0);
        let id = self.0 as isize;
        match key {
            "waitwindow" | "windowoperations" => {
                assert_eq!(p["hwnd"], id);
                if key == "waitwindow" {
                    assert_eq!(p["targettype"], "hwnd");
                } else {
                    assert_eq!(p["type"], "move");
                }
                win_actions::execute(key, p, &Target::default())
            }
            "quickeroperations" => window_command(id, p),
            "screencapture" => {
                assert_eq!(p["windowhandle"], id);
                assert_eq!(p["type"], "windowBackground");
                assert!(!p.contains_key("toclip"));
                pictures::execute(key, p, &Target::default())
            }
            _ => panic!("测试未授权的桌面模块 {key}"),
        }
    }
}
#[test]
fn move_and_wait_for_own_hidden_window() {
    let mut window = Hidden::new();
    let id = window.0 as isize;
    let report=window.run(json!({
        "variables":[{"key":"title"},{"key":"found","type":12},{"key":"visible","type":2,"defaultValue":true},{"key":"outcome"}],
        "steps":[
            {"stepRunnerKey":"sys:windowoperations","inputParams":{"type":"move","hwnd":id,"x":22,"y":40,"width":112,"height":77}},
            {"stepRunnerKey":"sys:waitwindow","inputParams":{"targetType":"hwnd","hwnd":id,"waitFor":"hidden","timeoutSeconds":1},
             "outputParams":{"title":"title","hWnd":"found","isVisible":"visible","outcome":"outcome"}}
        ]
    }));
    assert_eq!(report.variables["found"], id);
    assert_eq!(report.variables["visible"], false);
    assert_eq!(report.variables["title"], TITLE);
    assert_eq!(report.variables["outcome"], "matched");
    let mut actual = RECT::default();
    assert_ne!(unsafe { GetWindowRect(window.0, &mut actual) }, 0);
    assert_eq!(
        (actual.left, actual.top, actual.right, actual.bottom),
        (22, 40, 134, 117)
    );
}

#[test]
fn resident_commands_are_posted_in_order_to_our_queue() {
    let mut window = Hidden::new();
    // 常驻宿主通过子控件 401 确认命令目标。测试只取出消息，不执行系统操作。
    let child = unsafe {
        CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            null(),
            WS_CHILD,
            0,
            0,
            1,
            1,
            window.0,
            401usize as HMENU,
            null_mut(),
            null(),
        )
    };
    assert!(!child.is_null());
    let commands = [
        ("showPanel", OPEN_PANEL),
        ("showSearch", OPEN_PANEL),
        ("showDashboardWindow", OPEN_MANAGEMENT),
        ("showConfigWindow", OPEN_MANAGEMENT),
        ("togglePause", TOGGLE_PAUSE),
        ("stopAllActions", STOP_ACTIONS),
    ];
    let steps = commands
        .map(|(op, _)| json!({"stepRunnerKey":"sys:quickeroperations","inputParams":{"type":op}}));
    window.run(json!({"steps":steps}));
    let mut msg = MSG::default();
    for (_, expected) in commands {
        assert_ne!(
            unsafe { PeekMessageW(&mut msg, window.0, HOST_COMMAND, HOST_COMMAND, PM_REMOVE) },
            0
        );
        assert_eq!(msg.hwnd, window.0);
        assert_eq!(msg.wParam, expected);
        assert_eq!(msg.lParam, 0);
    }
    assert_eq!(
        unsafe { PeekMessageW(&mut msg, window.0, HOST_COMMAND, HOST_COMMAND, PM_REMOVE) },
        0
    );
}

#[test]
fn background_capture_contains_only_synthetic_window_pixels() {
    let mut window = Hidden::new();
    let id = window.0 as isize;
    let report=window.run(json!({
        "variables":[{"key":"result","type":3},{"key":"rect"}],
        "steps":[{"stepRunnerKey":"sys:screencapture","inputParams":{"type":"windowBackground","windowHandle":id},"outputParams":{"img":"result","rect":"rect"}}]
    }));
    let (w, h, bytes) =
        quicker_engine::images::decode_rgba(report.variables["result"].as_str().unwrap()).unwrap();
    assert_eq!((w, h), (80, 64));
    assert_eq!(report.variables["rect"], "0,0,80,64");
    assert!(
        bytes
            .chunks_exact(4)
            .all(|pixel| pixel == [0x11, 0x22, 0x33, 255])
    );
}

struct CardHost {
    target: Target,
    shown: Vec<Values>,
}
impl Host for CardHost {
    fn emit(&mut self, _: &Event) -> Result<()> {
        panic!("窗口信息卡不应投递系统事件")
    }
    fn desktop(&mut self, key: &str, p: &Values) -> Result<Values> {
        match key {
            // 仅替换前台目标的选择，保留产品对标题、路径、进程和句柄的处理。
            "getwindowtitle" | "getactiveprocessinfo" => {
                if key == "getwindowtitle" {
                    assert_eq!(p["which"], "foreground");
                }
                let info =
                    crate::system_steps::hidden_target_info(&self.target, key == "getwindowtitle")?;
                let Value::Object(fields) = info else {
                    panic!("窗口信息应为对象")
                };
                Ok(fields)
            }
            "showtext" => {
                self.shown.push(p.clone());
                Ok(Values::new())
            }
            _ => panic!("未授权步骤 {key}"),
        }
    }
}

#[test]
fn window_card_example_renders_an_owned_hidden_target() {
    let window = Hidden::new();
    let id = window.0 as isize;
    let pid = std::process::id();
    let exe = std::env::current_exe().unwrap();
    let app = exe.file_name().unwrap().to_string_lossy().into_owned();
    let path = exe.to_string_lossy().into_owned();
    let name = exe.file_stem().unwrap().to_string_lossy();
    let mut host = CardHost {
        target: Target {
            hwnd: id,
            pid,
            app,
            path: path.clone(),
        },
        shown: vec![],
    };
    let mut engine = Engine::new();
    let example = include_str!("../examples/actions/window-card.json");
    engine
        .register("card", Program::compile(example).unwrap())
        .unwrap();
    engine.check("card", false).unwrap();
    let report = engine.run("card", &Options::default(), &mut host).unwrap();
    assert!(report.warnings.is_empty());
    assert_eq!(report.variables["标题"], TITLE);
    assert_eq!(report.variables["进程号"], pid);
    assert_eq!(report.variables["进程"], name.as_ref());
    assert_eq!(report.variables["路径"], path);
    assert_eq!(report.variables["窗口号"], id);
    let card = format!("窗口　{TITLE}\r\n进程　{name}（PID {pid}）\r\n句柄　{id}\r\n路径　{path}");
    assert_eq!(report.outputs["结果"], card);
    assert_eq!(report.return_value, card);
    assert_eq!(host.shown.len(), 1);
    assert_eq!(host.shown[0]["text"], card);
    assert_eq!(host.shown[0]["title"], "当前窗口信息");
    assert_eq!(host.shown[0]["type"], "NO_WAIT");
    assert_eq!(host.shown[0]["updateifexists"], true);
    assert_eq!(host.shown[0]["autoclosekey"], "=");
    assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
}

#[test]
fn own_process_information_binds_without_reading_the_foreground() {
    let window = Hidden::new();
    let pid = std::process::id();
    let exe = std::env::current_exe().unwrap();
    let path = exe.to_string_lossy().into_owned();
    let app = exe.file_name().unwrap().to_string_lossy().into_owned();
    let mut host = CardHost {
        target: Target {
            hwnd: window.0 as isize,
            pid,
            app,
            path: path.clone(),
        },
        shown: vec![],
    };
    let data = json!({
        "variables":[{"key":"id","type":12},{"key":"proc"},{"key":"path"}],
        "steps":[{"stepRunnerKey":"sys:getactiveprocessinfo","outputParams":{"pid":"id","procName":"proc","path":"path"}}]
    });
    let mut engine = Engine::new();
    engine
        .register("process", Program::compile(&data.to_string()).unwrap())
        .unwrap();
    engine.check("process", false).unwrap();
    let report = engine
        .run("process", &Options::default(), &mut host)
        .unwrap();
    assert_eq!(report.variables["id"], pid);
    assert_eq!(
        report.variables["proc"],
        exe.file_stem().unwrap().to_string_lossy().as_ref()
    );
    assert_eq!(report.variables["path"], path);
    assert!(host.shown.is_empty());
}

// 独立宿主避免初始化键鼠设备或取得前台窗口。参数绑定和步骤实现均走实际动作路径。
struct QueryHost;
impl Host for QueryHost {
    fn emit(&mut self, _: &Event) -> Result<()> {
        panic!("系统查询不应投递事件")
    }
    fn desktop(&mut self, key: &str, p: &Values) -> Result<Values> {
        match key {
            "checkprocessexists" => {
                assert!(p["process"] == std::process::id() || p["process"] == 0);
                let outputs = p["_outputs"].as_array().unwrap();
                assert!(outputs.iter().all(|k| matches!(
                    k.as_str(),
                    Some("pid" | "pidlist" | "isexists" | "path" | "starttime")
                )));
                win_actions::execute(key, p, &Target::default())
            }
            "gentempfilepath" | "getfolderpath" | "getsysinfo" => {
                if key == "getfolderpath" {
                    assert!(matches!(
                        p["folder"].as_str(),
                        Some("Windows" | "UnknownTestFolder")
                    ));
                }
                crate::system_steps::execute(key, p, &Target::default())
            }
            _ => panic!("未授权的系统查询 {key}"),
        }
    }
}

fn query(data: Value) -> Report {
    let mut engine = Engine::new();
    engine
        .register("query", Program::compile(&data.to_string()).unwrap())
        .unwrap();
    engine.check("query", false).unwrap();
    let report = engine
        .run("query", &Options::default(), &mut QueryHost)
        .unwrap();
    assert!(report.events.is_empty());
    report
}

#[test]
fn process_query_binds_own_pid_and_clears_missing_result() {
    let pid = std::process::id();
    let report = query(json!({
        "variables":[
            {"key":"found","type":2},{"key":"pid","type":12},{"key":"ids","type":4},
            {"key":"path"},{"key":"start","type":99},
            {"key":"missing","type":2,"defaultValue":true},{"key":"absentId","type":12,"defaultValue":123},
            {"key":"emptyList","type":4,"defaultValue":[1]},{"key":"emptyPath","defaultValue":"old"}
        ],
        "steps":[
            {"stepRunnerKey":"sys:checkprocessexists","inputParams":{"process":pid},
             "outputParams":{"isExists":"found","pid":"pid","pidList":"ids","path":"path","startTime":"start"}},
            {"stepRunnerKey":"sys:checkprocessexists","inputParams":{"process":0},
             "outputParams":{"isExists":"missing","pid":"absentId","pidList":"emptyList","path":"emptyPath"}}
        ]
    }));
    assert!(report.warnings.is_empty());
    let v = &report.variables;
    assert_eq!(v["found"], true);
    assert_eq!(v["pid"], pid);
    assert_eq!(v["ids"], json!([pid]));
    let exe = std::env::current_exe().unwrap();
    assert!(
        v["path"]
            .as_str()
            .unwrap()
            .eq_ignore_ascii_case(&exe.to_string_lossy())
    );
    assert!(chrono::DateTime::parse_from_rfc3339(v["start"].as_str().unwrap()).is_ok());
    assert_eq!(v["missing"], false);
    assert_eq!(v["absentId"], 0);
    assert_eq!(v["emptyList"], json!([]));
    assert_eq!(v["emptyPath"], "");
}

#[test]
fn temporary_names_are_unique_and_do_not_create_files() {
    let report = query(json!({
        "variables":[{"key":"a"},{"key":"b"},{"key":"ok","type":2,"defaultValue":true},{"key":"err"}],
        "steps":[
            {"stepRunnerKey":"sys:gentempfilepath","inputParams":{"ext":".tar.gz"},"outputParams":{"filePath":"a"}},
            {"stepRunnerKey":"sys:gentempfilepath","inputParams":{"ext":"tar.gz"},"outputParams":{"filePath":"b"}},
            {"stepRunnerKey":"sys:gentempfilepath","inputParams":{"ext":"../file","stopIfFail":false},
             "outputParams":{"isSuccess":"ok","errorMessage":"err"}}
        ]
    }));
    let v = &report.variables;
    assert_ne!(v["a"], v["b"]);
    for key in ["a", "b"] {
        let path = std::path::Path::new(v[key].as_str().unwrap());
        assert_eq!(path.parent().unwrap(), std::env::temp_dir());
        let id = path
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_suffix(".tar.gz")
            .unwrap();
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!path.try_exists().unwrap());
    }
    assert_eq!(v["ok"], false);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].runner, "sys:gentempfilepath");
    assert_eq!(v["err"], report.warnings[0].message);
}

#[test]
fn windows_folder_and_invalid_folder_are_distinct() {
    let report = query(json!({
        "variables":[{"key":"dir"},{"key":"ok","type":2,"defaultValue":true}],
        "steps":[
            {"stepRunnerKey":"sys:getfolderpath","inputParams":{"folder":"Windows"},"outputParams":{"path":"dir"}},
            {"stepRunnerKey":"sys:getfolderpath","inputParams":{"folder":"UnknownTestFolder","stopIfFail":false},
             "outputParams":{"path":"dir","isSuccess":"ok"}}
        ]
    }));
    let dir = report.variables["dir"].as_str().unwrap();
    assert!(std::path::Path::new(dir).is_absolute());
    assert!(dir.eq_ignore_ascii_case(&std::env::var("SystemRoot").unwrap()));
    assert_eq!(report.variables["ok"], false);
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].runner, "sys:getfolderpath");
}

#[test]
fn uptime_is_bounded_by_system_ticks() {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    let before = unsafe { GetTickCount64() } / 1000;
    let report = query(json!({
        "variables":[{"key":"seconds","type":12},{"key":"res"}],
        "steps":[{"stepRunnerKey":"sys:getsysinfo",
                  "outputParams":{"startupSeconds":"seconds","primaryScreenRes":"res"}}]
    }));
    let after = unsafe { GetTickCount64() } / 1000;
    assert!(report.warnings.is_empty());
    assert!((before..=after).contains(&report.variables["seconds"].as_u64().unwrap()));
    let (w, h) = report.variables["res"]
        .as_str()
        .unwrap()
        .split_once('x')
        .unwrap();
    // 无显示器的服务会话也能运行，允许系统返回零。
    assert!(w.parse::<u32>().is_ok() && h.parse::<u32>().is_ok());
}
