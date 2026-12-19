//! 组合动作的 Windows 宿主。只接受引擎定义的能力，不执行下载的脚本。
use crate::{
    config::{Action, Kind},
    desktop::{self, Target},
    next,
};
use quicker_engine::{Engine, Error, Event, Host, Options, Result};
use std::{thread, time::Duration};
use windows_sys::Win32::UI::Shell::*;

struct WindowsHost {
    target: Target,
    owner: isize,
}

impl WindowsHost {
    fn input(&self, kind: Kind, value: String) -> Result<()> {
        self.target
            .run(Action {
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
    fn desktop(
        &mut self,
        runner: &str,
        inputs: &quicker_engine::Values,
    ) -> Result<quicker_engine::Values> {
        crate::system_steps::execute(runner, inputs, &self.target)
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
                let chord = next::sendkeys(keys)
                    .ok_or_else(|| Error::step("仅支持单组 SendKeys 快捷键"))?;
                self.input(Kind::Keys, chord)
            }
            Event::OpenUrl { url } => {
                if !matches!(reqwest::Url::parse(url),Ok(u) if matches!(u.scheme(),"http"|"https"))
                {
                    return Err(Error::step("仅允许 HTTP(S) 网址"));
                }
                let action = Action {
                    name: "组合动作".into(),
                    kind: Kind::Open,
                    value: url.clone(),
                    app: String::new(),
                    alias: String::new(),
                };
                if !desktop::confirm_open(&action) {
                    return Err(Error::new("CANCELLED", "已取消打开网址"));
                }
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
    let mut host = WindowsHost { target, owner };
    engine.run(id, opts, &mut host)
}

/// 本地 JSON 用路径和文件版本复用编译结果。只有用户触发才读取文件。
pub fn local_engine(path: &str) -> Result<std::sync::Arc<Engine>> {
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
    let meta = fs::symlink_metadata(path).map_err(|e| Error::step(e.to_string()))?;
    if !meta.is_file() || meta.file_attributes() & 0x441400 != 0 || meta.len() > 32 * 1024 * 1024 {
        return Err(Error::step(
            "请选择不超过 32 MiB、已下载的本地普通 JSON 文件",
        ));
    }
    let modified = meta.modified().map_err(|e| Error::step(e.to_string()))?;
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
    if let Some(c) = cache.get(path)
        && c.size == meta.len()
        && c.modified == modified
    {
        return Ok(c.engine.clone());
    }
    let source = fs::read_to_string(path).map_err(|e| Error::step(e.to_string()))?;
    let mut engine = Engine::new();
    engine.register("main", quicker_engine::Program::compile(&source)?)?;
    engine.check("main", false)?;
    let engine = Arc::new(engine);
    if cache.len() >= 32 {
        cache.retain(|_, v| Arc::strong_count(&v.engine) > 1);
    }
    cache.insert(
        path.to_owned(),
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
