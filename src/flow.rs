//! 组合动作的 Windows 宿主。文件、网络、模型和受限 JavaScript 分别在运行时授权。
use crate::{
    config::{Action, Kind},
    desktop::{self, Target},
    next,
};
use quicker_engine::{Engine, Error, Event, Host, Options, Result};
use std::{thread, time::Duration};
use windows_sys::Win32::UI::Shell::*;

struct WindowsHost {
    js_allowed: bool,
    profile: Option<std::path::PathBuf>,
    target: Target,
    original: Target,
    owner: isize,
    devices: crate::devices::Devices,
    progress: crate::progress::Progress,
    resources: quicker_engine::native::Resources,
}

/// 确认框可能在动作取消或超时后才返回，确认前后均检查同一次运行的限制。
pub(crate) fn confirm_while_active(
    run: &quicker_engine::native::Resources,
    prompt: impl FnOnce() -> bool,
) -> Result<()> {
    run.check()?;
    let accepted = prompt();
    run.check()?;
    if !accepted {
        return Err(Error::new("CANCELLED", "本次授权已取消"));
    }
    Ok(())
}

impl WindowsHost {
    fn confirm(&self, title: &str, body: &str) -> Result<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        confirm_while_active(&self.resources,||unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                desktop::wide(body).as_ptr(),
                desktop::wide(title).as_ptr(),
                MB_ICONQUESTION | MB_YESNO | MB_DEFBUTTON2 | MB_SETFOREGROUND,
            )
        } == IDYES)
    }
    fn resource(
        &mut self,
        runner: &str,
        p: &quicker_engine::Values,
    ) -> Result<quicker_engine::Values> {
        use quicker_engine::Value;
        let s = |name: &str| p.get(name).and_then(Value::as_str).unwrap_or("");
        let web = matches!(runner, "http" | "download");
        if matches!(
            runner,
            "ai" | "aitext" | "aiclassify" | "aiextract" | "aivision"
        ) && self.resources.ai.is_none()
        {
            let dir = self
                .profile
                .as_deref()
                .ok_or_else(|| Error::new("PERMISSION", "请通过常驻执行器调用本地配置的模型"))?;
            let settings = crate::model_profile::configured(dir)?;
            self.confirm("Quicker RS · 模型授权",&format!("本次动作可向以下模型发送文本或图片。请确认数据可以发送，服务可能收费。\n\n服务　{}\n模型　{}\n\n仅本次动作有效。",settings.origin(),settings.model()))?;
            self.resources.enable_ai(settings);
        }
        if web {
            let origin = quicker_engine::native::origin(s("url"))?;
            if !self.resources.allowed(&origin) {
                self.confirm("Quicker RS · 联网授权",&format!("允许本次动作向以下来源发送请求和动作数据？\n\n{origin}\n\n授权仅本次运行有效。"))?;
                self.resources.allow_origin(&origin)?;
            }
        }
        let (excel_read, excel_write) = if runner == "excelreadwrite" {
            quicker_engine::native::Resources::excel_access(p)
        } else {
            (false, false)
        };
        let write = excel_write
            || (runner == "pdf" && s("operation") != "readInfo")
            || matches!(
                runner,
                "writetextfile" | "writeimagefile" | "zip" | "download"
            )
            || (runner == "imgprocess" && s("type") == "GenerateIco")
            || (runner == "fileoperation" && !matches!(s("type"), "enumFiles" | "enumDirs"))
            || (runner == "http" && s("resulttype") == "File");
        let read = excel_read
            || runner == "pdf"
            || matches!(
                runner,
                "readfile"
                    | "checkpathexists"
                    | "filesystemwatch"
                    | "fileoperation"
                    | "dependencycheck"
            )
            || (runner == "dboperation"
                && quicker_engine::native::Resources::needs_database_root(p))
            || (runner == "imageinfo" && s("sourcetype") == "file")
            || (matches!(
                runner,
                "imgtobase64" | "imgprocess" | "readqrcode" | "createqrcode"
            ) && ["img", "path", "file", "filepath", "icon"].iter().any(|k| {
                let v = s(k);
                !v.starts_with("data:") && v.contains(['.', ':', '\\'])
            }));
        if read || write {
            self.workspace()?;
        }
        if write && !self.resources.writable {
            let root = self.resources.root.as_ref().unwrap().display();
            self.confirm("Quicker RS · 写入授权",&format!("本次动作需要在以下目录及其子目录内新建、修改或移动文件。\n\n{root}\n\n请确认动作和目录可信。"))?;
            self.resources.writable = true;
        }
        self.resources.check()?;
        self.resources.execute(runner, p)
    }
    fn workspace(&mut self) -> Result<()> {
        use quicker_engine::{Value, Values};
        if self.resources.root.is_none() {
            let prompt = "授权本次动作读取所选文件夹及其子目录。请选择范围最小的工作目录。";
            let params = Values::from_iter([("prompt".into(), prompt.into())]);
            let selected = crate::interaction::execute("selectfolder", &params, &self.target)?;
            self.resources.check()?;
            let dir = selected
                .get("path")
                .and_then(Value::as_str)
                .filter(|x| !x.is_empty())
                .ok_or_else(|| Error::new("CANCELLED", "未选择目录"))?;
            self.resources.root = Some(dir.into());
        }
        Ok(())
    }
    fn input(&self, kind: Kind, value: String) -> Result<()> {
        self.resources.check()?;
        self.target
            .run(Action {
                uid: String::new(),
                name: "组合动作".into(),
                alias: String::new(),
                app: String::new(),
                kind,
                value,
            })
            .map_err(Error::step)
    }

    fn notify(&self, title: &str, message: &str, level: &str) {
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.owner as _,
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: match level {
                "Error" => NIIF_ERROR,
                "Warning" => NIIF_WARNING,
                _ => NIIF_INFO,
            },
            ..Default::default()
        };
        let title = if title.is_empty() {
            "Quicker RS"
        } else {
            title
        };
        for (dest, unit) in icon
            .szInfoTitle
            .iter_mut()
            .take(63)
            .zip(title.encode_utf16())
        {
            *dest = unit;
        }
        for (dest, unit) in icon.szInfo.iter_mut().take(255).zip(message.encode_utf16()) {
            *dest = unit;
        }
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &icon);
        }
    }
}

impl Host for WindowsHost {
    fn native_files(&self) -> bool {
        true
    }
    fn desktop(
        &mut self,
        runner: &str,
        inputs: &quicker_engine::Values,
    ) -> Result<quicker_engine::Values> {
        self.resources.check()?;
        match runner {
            "basic-ocr" => crate::ocr::execute(inputs),
            "jsscript" => {
                if !self.js_allowed {
                    self.confirm("Quicker RS · 执行脚本","允许此动作执行 JavaScript，读取和修改动作变量？\n\n脚本输出可供后续步骤使用。请确认已检查动作来源和脚本内容。仅限本次运行。")?;
                    self.js_allowed = true;
                }
                Ok(Default::default())
            }
            "audiocontrol" => crate::audio::execute(inputs),
            "dependencycheck" => self.resource(runner, inputs),
            "quickeroperations" => window_command(self.owner, inputs),
            "inputscript" => {
                if crate::devices::needs_input_root(inputs) {
                    self.workspace()?;
                }
                self.devices.set_input_root(self.resources.root.as_deref());
                self.devices.execute(runner, inputs, &self.target)
            }
            "keyinput" | "keyoperation" | "waitkeyboard" | "mouse" | "filetoclipboard"
            | "getselectedfiles" | "getexplorerpath" => {
                self.devices.execute(runner, inputs, &self.target)
            }
            "reportprogress" | "showwaitwin" => self.progress.execute(runner, inputs),
            "activateprocessmainwindow" | "restoreactivewindow" => {
                let restore = runner == "restoreactivewindow";
                let result = crate::win_actions::execute_with(
                    runner,
                    inputs,
                    if restore {
                        &self.original
                    } else {
                        &self.target
                    },
                    &self.resources,
                )?;
                let current = Target::current();
                let (handle, pid) = if restore {
                    (self.original.hwnd as i64, self.original.pid as u64)
                } else {
                    (
                        result["mainWinHandle"].as_i64().unwrap_or_default(),
                        result["pid"].as_u64().unwrap_or_default(),
                    )
                };
                if !current.active() || current.hwnd as i64 != handle || current.pid as u64 != pid {
                    return Err(Error::step("目标窗口已经改变，已取消切换输入目标"));
                }
                self.target = current;
                Ok(result)
            }
            "run"
            | "checkprocessexists"
            | "waitwindow"
            | "windowoperations"
            | "imecontrol"
            | "selectfileinexplorer"
            | "shelloperation" => {
                crate::win_actions::execute_with(runner, inputs, &self.target, &self.resources)
            }
            "getclipboardimage" | "writeclipboard" | "showimage" | "pinimage" | "screencapture"
            | "screencapturepro" | "searchbmp" => {
                use quicker_engine::{Value, Values};
                let mut adapted = inputs.clone();
                for (op, key, mode, path, newmode, dest) in [
                    ("showimage", "source", "file", "path", "var", "imgvar"),
                    (
                        "searchbmp",
                        "type",
                        "locateByBitmapFile",
                        "bmp",
                        "locateByBitmapVar",
                        "bmpvar",
                    ),
                ] {
                    if runner == op
                        && inputs
                            .get(key)
                            .and_then(Value::as_str)
                            .unwrap_or(if runner == "searchbmp" { mode } else { "var" })
                            == mode
                    {
                        let args = Values::from_iter([
                            ("path".into(), inputs.get(path).cloned().unwrap_or_default()),
                            ("type".into(), "image".into()),
                        ]);
                        let mut out = self.resource("readfile", &args)?;
                        let img = out
                            .remove("image")
                            .ok_or_else(|| Error::step("未读取到图片"))?;
                        adapted.insert(key.into(), newmode.into());
                        adapted.insert(dest.into(), img);
                    }
                }
                crate::pictures::execute(runner, &adapted, &self.target)
            }
            "textselecttools" | "userinput" | "select" | "showtext" | "selectfile"
            | "selectfolder" | "managelist" | "showmenu" | "form" => {
                crate::interaction::execute(runner, inputs, &self.target)
            }
            "ai" | "aitext" | "aiclassify" | "aiextract" | "aivision" | "excelreadwrite"
            | "pdf" | "fileoperation" | "checkpathexists" | "readfile" | "writetextfile"
            | "zip" | "filesystemwatch" | "htmlextract" | "http" | "download" | "dboperation"
            | "imageinfo" | "imgtobase64" | "imgprocess" | "createqrcode" | "readqrcode"
            | "writeimagefile" => self.resource(runner, inputs),
            _ => crate::system_steps::execute(runner, inputs, &self.target),
        }
    }
    fn clipboard_sequence(&mut self) -> Result<u32> {
        clipboard_win::seq_num()
            .map(u32::from)
            .ok_or_else(|| Error::step("无法取得剪贴板序号"))
    }
    fn clipboard(&mut self) -> Result<String> {
        clipboard_win::get_clipboard_string().map_err(|_| Error::step("无法读取剪贴板纯文本"))
    }
    fn selection(&mut self) -> Result<String> {
        let before = clipboard_win::seq_num();
        self.input(Kind::Keys, "Ctrl+C".into())?;
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(10));
            self.resources.check()?;
            if !self.target.active() {
                return Err(Error::step("目标窗口已切换，取消读取选区"));
            }
            if clipboard_win::seq_num() != before
                && clipboard_win::get_owner().is_some_and(|w| self.target.owns(w.as_ptr()))
                && let Ok(value) = self.clipboard()
            {
                return Ok(value);
            }
        }
        Err(Error::step("未取得原窗口的选中文本"))
    }
    fn emit(&mut self, event: &Event) -> Result<()> {
        self.resources.check()?;
        match event {
            Event::Clipboard { text } => {
                clipboard_win::set_clipboard_string(text).map_err(|_| Error::step("无法写入剪贴板"))
            }
            Event::Text { text, method } if method.eq_ignore_ascii_case("paste") => {
                if !self.target.active() {
                    return Err(Error::step("目标窗口已切换，已取消粘贴"));
                }
                clipboard_win::set_clipboard_string(text)
                    .map_err(|_| Error::step("无法写入剪贴板"))?;
                self.input(Kind::Keys, "Ctrl+V".into())
            }
            Event::Text { text, .. } => self.input(Kind::Text, text.clone()),
            Event::Notify {
                title,
                message,
                level,
            } => {
                self.notify(title, message, level);
                Ok(())
            }
            Event::Log { .. } => Ok(()),
            Event::SendKeys { keys } => {
                if let Some(chord) = next::sendkeys(keys) {
                    return self.input(Kind::Keys, chord);
                }
                if keys.contains(['\r', '\n', '\0']) {
                    return Err(Error::step("SendKeys 多行内容请用 {ENTER} 表示换行"));
                }
                let p = quicker_engine::Values::from_iter([(
                    "data".into(),
                    format!("sendkeys:{keys}").into(),
                )]);
                self.devices
                    .execute("inputscript", &p, &self.target)
                    .map(|_| ())
            }
            Event::OpenUrl { url } => {
                if !matches!(reqwest::Url::parse(url),Ok(u) if matches!(u.scheme(),"http"|"https"))
                {
                    return Err(Error::step("仅允许 HTTP(S) 网址"));
                }
                let action = Action {
                    uid: String::new(),
                    name: "组合动作".into(),
                    kind: Kind::Open,
                    value: url.clone(),
                    app: String::new(),
                    alias: String::new(),
                };
                confirm_while_active(&self.resources, || desktop::confirm_open(&action))?;
                self.target.run(action).map_err(Error::step)
            }
        }
    }
}

pub fn run(engine: &Engine, id: &str, target: Target, owner: isize) -> Result<()> {
    run_with(engine, id, target, owner, &Options::default()).map(|_| ())
}

pub fn run_with(
    engine: &Engine,
    id: &str,
    target: Target,
    owner: isize,
    opts: &Options,
) -> Result<quicker_engine::Report> {
    run_with_profile(engine, id, target, owner, opts, None)
}
pub fn run_with_profile(
    engine: &Engine,
    id: &str,
    target: Target,
    owner: isize,
    opts: &Options,
    profile: Option<&std::path::Path>,
) -> Result<quicker_engine::Report> {
    let mut host = WindowsHost {
        js_allowed: false,
        profile: profile.map(std::path::Path::to_owned),
        original: target.clone(),
        target,
        owner,
        devices: crate::devices::Devices::new(opts),
        progress: crate::progress::Progress::new(opts.cancel.clone(), opts.timeout),
        resources: quicker_engine::native::Resources::for_run(opts),
    };
    engine.run(id, opts, &mut host)
}

pub const HOST_COMMAND: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 38;
pub const OPEN_PANEL: usize = 1;
pub const OPEN_MANAGEMENT: usize = 2;
pub const TOGGLE_PAUSE: usize = 3;
pub const STOP_ACTIONS: usize = 4;
fn window_command(owner: isize, inputs: &quicker_engine::Values) -> Result<quicker_engine::Values> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetDlgItem, PostMessageW};
    let op = inputs
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("showPanel");
    let id = match op {
        "showPanel" | "showSearch" => OPEN_PANEL,
        "showDashboardWindow" | "showConfigWindow" => OPEN_MANAGEMENT,
        "togglePause" => TOGGLE_PAUSE,
        "stopAllActions" => STOP_ACTIONS,
        _ => return Err(Error::step("此 Quicker 控制指令暂不可用")),
    };
    if owner == 0 || unsafe { GetDlgItem(owner as _, 401) }.is_null() {
        return Err(Error::step("需要通过常驻执行器运行此指令"));
    }
    if unsafe { PostMessageW(owner as _, HOST_COMMAND, id, 0) } == 0 {
        return Err(Error::step("无法投递执行器命令"));
    }
    Ok(Default::default())
}

/// 本地 JSON 用路径和文件版本复用编译结果。只有用户触发才读取文件。
pub fn local_engine(path: &str) -> Result<std::sync::Arc<Engine>> {
    local_engine_in(path, None)
}
pub fn local_engine_in(
    path: &str,
    profile: Option<&std::path::Path>,
) -> Result<std::sync::Arc<Engine>> {
    use std::{
        collections::HashMap,
        fs,
        os::windows::fs::MetadataExt,
        sync::{Arc, Mutex, OnceLock},
        time::SystemTime,
    };
    struct Cached {
        modified: SystemTime,
        size: u64,
        engine: Arc<Engine>,
    }
    static CACHE: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    let cache_key = format!(
        "{}\0{path}",
        profile
            .unwrap_or_else(|| std::path::Path::new(""))
            .display()
    );
    let meta = fs::symlink_metadata(path).map_err(|e| Error::step(e.to_string()))?;
    if !meta.is_file() || meta.file_attributes() & 0x441400 != 0 || meta.len() > 32 * 1024 * 1024 {
        return Err(Error::step(
            "请选择不超过 32 MiB、已下载的本地普通 JSON 文件",
        ));
    }
    let modified = meta.modified().map_err(|e| Error::step(e.to_string()))?;
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
    if let Some(c) = cache.get(&cache_key)
        && c.size == meta.len()
        && c.modified == modified
    {
        return Ok(c.engine.clone());
    }
    let source = fs::read_to_string(path).map_err(|e| Error::step(e.to_string()))?;
    let mut engine = Engine::new();
    engine.set_state_store(match profile {
        Some(dir) => crate::state_store::local_in(dir, std::path::Path::new(path)),
        None => crate::state_store::local(std::path::Path::new(path)),
    });
    engine.register("main", quicker_engine::Program::compile(&source)?)?;
    engine.check("main", true)?;
    let engine = Arc::new(engine);
    if cache.len() >= 32 {
        cache.retain(|_, v| Arc::strong_count(&v.engine) > 1);
    }
    cache.insert(
        cache_key,
        Cached {
            modified,
            size: meta.len(),
            engine: engine.clone(),
        },
    );
    Ok(engine)
}

pub fn run_file(path: &str, target: Target, owner: isize) -> Result<()> {
    let engine = local_engine(path)?;
    run(&engine, "main", target, owner)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_timeout_in_confirmation_invalidate_approval() {
        let opts = Options::default();
        let run = quicker_engine::native::Resources::for_run(&opts);
        let result = confirm_while_active(&run, || {
            opts.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            true
        });
        assert_eq!(result.unwrap_err().code, "CANCELLED");
        assert_eq!(
            confirm_while_active(&run, || panic!("取消后不再确认"))
                .unwrap_err()
                .code,
            "CANCELLED"
        );
        let opts = Options {
            timeout: Duration::from_millis(10),
            ..Default::default()
        };
        let run = quicker_engine::native::Resources::for_run(&opts);
        assert_eq!(
            confirm_while_active(&run, || {
                thread::sleep(Duration::from_millis(20));
                true
            })
            .unwrap_err()
            .code,
            "TIMEOUT"
        );
    }
    #[test]
    fn file_is_recompiled_when_content_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local.json");
        let key = path.to_str().unwrap();
        std::fs::write(
            &path,
            include_str!("../crates/engine/examples/clean-lines.json"),
        )
        .unwrap();
        let a = local_engine(key).unwrap();
        assert!(std::sync::Arc::ptr_eq(&a, &local_engine(key).unwrap()));
        std::fs::write(&path, "{}").unwrap();
        assert!(local_engine(key).is_err());
    }
}
#[cfg(test)]
#[path = "host_behavior.rs"]
mod host_behavior;
