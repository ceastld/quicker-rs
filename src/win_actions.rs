//! 桌面步骤。只调用明确列出的系统功能，程序启动、文件打开和编辑均需本机确认。
mod launch;
mod process;
mod windows;

use crate::desktop::{Target, wide};
use quicker_engine::{Error, Result, Value, Values, native::Resources};
use serde_json::json;
use std::{
    path::Path,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*};

fn denied(msg: &str) -> Error {
    Error::new("PERMISSION", msg)
}
fn failed(msg: &str) -> Error {
    Error::step(format!("{msg}（{}）", std::io::Error::last_os_error()))
}
fn param(p: &Values, name: &str, default: &str) -> String {
    match p.get(name) {
        Some(Value::String(s)) => s.clone(),
        None | Some(Value::Null) => default.to_owned(),
        Some(v) => v.to_string(),
    }
}
fn flag(p: &Values, name: &str) -> Result<bool> {
    match param(p, name, "false").to_ascii_lowercase().as_str() {
        "1" | "true" => Ok(true),
        "0" | "false" | "" => Ok(false),
        _ => Err(Error::step(format!("{name} 需要布尔值"))),
    }
}
fn number<T: std::str::FromStr>(p: &Values, name: &str, default: T) -> Result<T> {
    let raw = param(p, name, "");
    if raw.is_empty() {
        return Ok(default);
    }
    raw.trim()
        .parse()
        .map_err(|_| Error::step(format!("{name} 数值无效")))
}

#[cfg(test)]
pub(crate) fn execute(runner: &str, p: &Values, target: &Target) -> Result<Values> {
    execute_with(runner, p, target, &Resources::default())
}

pub(crate) fn execute_with(
    runner: &str,
    p: &Values,
    target: &Target,
    run: &Resources,
) -> Result<Values> {
    run.check()?;
    let out = match runner {
        "run" => launch::run(p, run)?,
        "checkprocessexists" => process::exists(&param(p, "process", ""), p)?,
        "activateprocessmainwindow" => process::activate(p, run)?,
        "waitwindow" => windows::wait(p, run)?,
        "windowoperations" => windows::operation(p, run)?,
        "imecontrol" => windows::ime(p, target, run)?,
        "restoreactivewindow" => {
            let hwnd = target.hwnd as HWND;
            if !target.owns(hwnd) {
                return Err(Error::step("原前台窗口已失效"));
            }
            windows::activate(hwnd, run)?;
            json!({})
        }
        "selectfileinexplorer" => launch::select(&param(p, "path", ""), run)?,
        "shelloperation" => launch::shell(p, run)?,
        _ => return Err(Error::step("未知 Windows 操作")),
    };
    run.check()?;
    let Value::Object(values) = out else {
        unreachable!()
    };
    Ok(values)
}
