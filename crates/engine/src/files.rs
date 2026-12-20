//! 原生宿主显式授权的工作区文件步骤。纯路径运算不访问文件系统。
mod archive;
mod operations;
mod sandbox;
mod text;
mod watch;
use crate::{Error, Result, Value, Values, runtime::Params};
use sandbox::*;
pub use sandbox::{metadata, read_bytes, write_new};
use serde_json::json;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 10_000;
const MAX_BYTES: u64 = 128 * 1024 * 1024;

// 图片、数据库、ZIP 与文件步骤共用同步读写接口。限制仅作用于本次分发，
// 返回或展开栈时恢复上层状态，避免常驻执行器复用线程时继承上一次的取消信号。
thread_local! {
    static CONTROL: std::cell::RefCell<Option<crate::native::Control>> = const{std::cell::RefCell::new(None)};
}
pub(crate) fn scoped<T>(control: crate::native::Control, run: impl FnOnce() -> T) -> T {
    struct Reset(Option<crate::native::Control>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CONTROL.set(self.0.take())
        }
    }
    let _guard = Reset(CONTROL.replace(Some(control)));
    run()
}
fn check_io() -> Result<()> {
    CONTROL.with_borrow(|control| {
        control
            .as_ref()
            .map_or(Ok(()), crate::native::Control::check)
    })
}
fn copy_checked(mut from: impl io::Read, mut to: impl io::Write) -> Result<u64> {
    let mut bytes = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        check_io()?;
        let n = match from.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => result.map_err(ioerr)?,
        };
        check_io()?;
        if n == 0 {
            return Ok(bytes);
        }
        to.write_all(&buf[..n]).map_err(ioerr)?;
        bytes += n as u64;
    }
}

fn ioerr(e: impl std::fmt::Display) -> Error {
    Error::new("IO", e.to_string())
}
fn limit_err() -> Error {
    Error::new("LIMIT", "文件大小或条目数量超出上限")
}
fn object(value: Value) -> Values {
    let Value::Object(out) = value else {
        unreachable!()
    };
    out
}

/// 入口参数键名已由引擎转成小写。_outputs 可限定昂贵的哈希和目录统计操作。
pub fn execute(root: &Path, writable: bool, runner: &str, inputs: &Values) -> Result<Values> {
    let runner = runner.strip_prefix("sys:").unwrap_or(runner);
    if runner == "pathextraction" {
        return path_extraction(inputs);
    }
    let p = Params(inputs.clone());
    if runner == "readfile" {
        return text::read(root, &p);
    }
    if runner == "filesystemwatch" {
        return watch::wait(root, &p);
    }
    if matches!(runner, "writetextfile" | "zip") {
        require_write(writable)?
    }
    let ws = Workspace::new(root)?;
    match runner {
        "writetextfile" => text::write(&ws, &p),
        "zip" => archive::run(&ws, &p),
        "checkpathexists" => operations::info(&ws, &p),
        "fileoperation" => operations::operation(&ws, writable, &p),
        _ => Err(Error::new(
            "UNSUPPORTED_STEP",
            format!("未知文件步骤 {runner}"),
        )),
    }
}

pub fn path_extraction(inputs: &Values) -> Result<Values> {
    let p = Params(inputs.clone());
    let raw = p.s("path", "");
    if raw.is_empty() {
        return Err(Error::step("路径不能为空"));
    }
    let path = Path::new(&raw);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let dir = path.parent().unwrap_or(Path::new(""));
    let suffix = path.extension().unwrap_or_default().to_string_lossy();
    let ext = if suffix.is_empty() {
        String::new()
    } else {
        format!(".{suffix}")
    };
    let replace_name = |s: String| -> Result<PathBuf> {
        valid_name(&s)?;
        Ok(dir.join(s))
    };
    let result = match p.s("operation", "getInfo").as_str() {
        "getInfo" | "" => path.to_owned(),
        "changeExt" => {
            let mut new = p.s("newextension", "");
            if !new.is_empty() && !new.starts_with('.') {
                new.insert(0, '.')
            }
            replace_name(format!("{stem}{new}"))?
        }
        "changeName" => replace_name(p.s("newfilename", ""))?,
        "changeNameWithoutExt" => {
            let new = p.s("newfilenamewithoutext", "");
            valid_name(&new)?;
            replace_name(format!("{new}{ext}"))?
        }
        "changeDir" => Path::new(&p.s("newdir", "")).join(name.as_ref()),
        "combine" => {
            let mut combined = path.to_owned();
            for key in ["path2", "path3", "path4"] {
                let part = p.s(key, "");
                if !part.is_empty() {
                    combined.push(part)
                }
            }
            combined
        }
        _ => return Err(Error::step("不支持的路径操作")),
    };
    Ok(object(
        json!({"resultPath":result, "name":name,"nameNoExt":stem,"path":dir,"ext":ext,"extension":suffix}),
    ))
}
