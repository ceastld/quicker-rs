use super::*;
use std::{
    io::Read,
    os::windows::{fs::MetadataExt, io::AsRawHandle, process::CommandExt},
    path::{Component, PathBuf, Prefix},
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Globalization::*,
    Security::*,
    System::{Com::*, SystemInformation::GetSystemDirectoryW},
    UI::Shell::*,
};

fn ordinary_user() -> Result<()> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(failed("无法读取程序运行权限"));
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 || elevation.TokenIsElevated != 0 {
            return Err(denied("仅普通用户会话可启动程序或打开文件"));
        }
    }
    Ok(())
}

fn displayable(s: &str) -> bool {
    s.len()<=2048 && !s.chars().any(|c|c.is_control()||matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
}

fn local(raw: &str) -> Result<PathBuf> {
    let path = Path::new(raw);
    if !displayable(raw)
        || !path.is_absolute()
        || !matches!(path.components().next(),Some(Component::Prefix(prefix)) if matches!(prefix.kind(),Prefix::Disk(_)))
    {
        return Err(denied("仅允许本机绝对路径"));
    }
    let mut full = PathBuf::new();
    for component in path.components() {
        full.push(component);
        match component {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::Normal(name) => {
                let name = name.to_string_lossy().to_ascii_lowercase();
                if name.contains(':')
                    || name.ends_with([' ', '.'])
                    || ["onedrive", "dropbox", "icloud", "onedri~", "dropbo~"]
                        .iter()
                        .any(|s| name.starts_with(s))
                {
                    return Err(denied("不允许特殊路径或云盘路径"));
                }
            }
            _ => return Err(denied("路径不可包含父目录")),
        }
        let meta = full
            .symlink_metadata()
            .map_err(|e| Error::new("IO", e.to_string()))?;
        if meta.file_attributes() & 0x441400 != 0 {
            return Err(denied("不允许链接或云端占位路径"));
        }
    }
    Ok(full)
}

fn executable(raw: &str) -> Result<PathBuf> {
    let mut path = PathBuf::from(raw);
    if raw.is_empty() {
        return Err(Error::step("缺少程序路径"));
    }
    if path.components().count() == 1
        && path.file_name().is_some()
        && !raw.contains(['\\', '/', ':'])
    {
        let mut buf = [0; 1024];
        let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 || n >= buf.len() {
            return Err(failed("无法定位系统目录"));
        }
        path = Path::new(&String::from_utf16_lossy(&buf[..n])).join(path);
        if path.extension().is_none() {
            path.set_extension("exe");
        }
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(denied("只允许启动 .exe 程序"));
    }
    let path = local(&path.to_string_lossy())?;
    if !path.is_file() {
        return Err(Error::step("程序路径无效"));
    }
    Ok(path)
}

fn confirm(details: &str, run: &Resources) -> Result<()> {
    ordinary_user()?;
    crate::flow::confirm_while_active(run,||unsafe {
        MessageBoxW(
            null_mut(),
            wide(details).as_ptr(),
            wide("Quicker RS · 请确认本次操作").as_ptr(),
            MB_ICONWARNING | MB_OKCANCEL | MB_DEFBUTTON2 | MB_SETFOREGROUND,
        )
    } == IDOK)
}

fn validate_run(p: &Values) -> Result<()> {
    if flag(p, "runas")?
        || ["username", "password", "envvariables"]
            .iter()
            .any(|k| !param(p, k, "").is_empty())
    {
        return Err(denied("不支持提权、指定用户或修改进程环境"));
    }
    if param(p, "windowstyle", "0") != "0" {
        return Err(denied("仅支持普通窗口模式启动"));
    }
    if !displayable(&param(p, "arg", "")) {
        return Err(denied("参数太长或含不可见控制字符"));
    }
    Ok(())
}

fn decode(bytes: Vec<u8>, utf8: bool) -> String {
    if utf8 || bytes.is_empty() {
        return String::from_utf8_lossy(&bytes).into_owned();
    }
    let mut wide = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(
            CP_OEMCP,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    String::from_utf16_lossy(&wide[..n as usize])
}

fn capture(mut pipe: impl Read + Send + 'static) -> std::sync::mpsc::Receiver<Result<Vec<u8>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut bytes = vec![];
        let result = pipe
            .by_ref()
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| Error::step(e.to_string()))
            .and_then(|n| {
                if n > 4 * 1024 * 1024 {
                    Err(Error::new("LIMIT", "控制台输出超过 4 MiB"))
                } else {
                    Ok(bytes)
                }
            });
        let _ = tx.send(result);
    });
    rx
}

fn read_output(
    rx: std::sync::mpsc::Receiver<Result<Vec<u8>>>,
    utf8: bool,
    run: &Resources,
) -> Result<String> {
    let start = Instant::now();
    loop {
        run.check()?;
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(bytes) => {
                run.check()?;
                return Ok(decode(bytes?, utf8));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Error::step("控制台输出线程已结束"));
            }
            Err(_) if start.elapsed() >= Duration::from_secs(1) => {
                return Err(Error::new("TIMEOUT", "等待控制台输出超时"));
            }
            Err(_) => {}
        }
    }
}

pub(super) fn run(p: &Values, run: &Resources) -> Result<Value> {
    run.check()?;
    validate_run(p)?;
    let program = executable(&param(p, "path", "")).or_else(|e| {
        let fallback = param(p, "alternativepath", "");
        if fallback.is_empty() || e.code != "IO" {
            return Err(e);
        }
        executable(&fallback)
    })?;
    if flag(p, "activatewindowifrunning")? {
        let ids = process::find(&program.to_string_lossy())?;
        if let Some(hwnd) = process::main_window(&ids, p)? {
            windows::activate(hwnd, run)?;
            return Ok(process::result(windows::pid(hwnd), Some(hwnd)));
        }
    }
    let cwd = match param(p, "setworkingdir", "1").as_str() {
        "0" | "" => std::env::current_dir().map_err(|e| Error::step(e.to_string()))?,
        "1" => program
            .parent()
            .ok_or_else(|| Error::step("缺少程序目录"))?
            .to_owned(),
        other => local(other)?,
    };
    if !cwd.is_dir() {
        return Err(Error::step("工作目录无效"));
    }
    let arg = param(p, "arg", "");
    let want = |key: &str| {
        p.get("_outputs")
            .and_then(Value::as_array)
            .is_some_and(|keys| keys.iter().any(|k| k == key))
    };
    let pipes = ["stdout", "stdoutonly", "stderr"].into_iter().any(want);
    let wait = flag(p, "waitexit")? || pipes || want("exitcode");
    let idle = flag(p, "waitinputidle")?;
    let utf8 = param(p, "outputencoding", "oem").eq_ignore_ascii_case("utf8");
    let mut cmd = Command::new(&program);
    cmd.current_dir(&cwd).stdin(Stdio::null());
    if !arg.is_empty() {
        cmd.raw_arg(&arg);
    }
    if pipes {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    confirm(
        &format!(
            "允许动作以当前用户身份启动以下程序吗？请检查全部参数。程序可访问工作区之外的文件。\n\n程序　{}\n参数　{}\n工作目录　{}",
            program.display(),
            arg,
            cwd.display()
        ),
        run,
    )?;
    let mut child = cmd
        .spawn()
        .map_err(|e| Error::step(format!("启动程序失败 · {e}")))?;
    let id = child.id();
    let stdout = child.stdout.take().map(capture);
    let stderr = child.stderr.take().map(capture);
    let start = Instant::now();
    while idle && start.elapsed() < Duration::from_secs(5) {
        run.check()?;
        if unsafe { WaitForInputIdle(child.as_raw_handle(), 25) } != WAIT_TIMEOUT {
            break;
        }
    }
    run.check()?;
    let mut result = process::result(id, process::main_window(&[id], p)?);
    if wait {
        loop {
            run.check()?;
            if let Some(status) = child.try_wait().map_err(|e| Error::step(e.to_string()))? {
                result["exitCode"] = json!(status.code());
                break;
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err(Error::new("TIMEOUT", "等待程序退出超时，未终止程序"));
            }
            thread::sleep(Duration::from_millis(50));
        }
        if let (Some(stdout), Some(stderr)) = (stdout, stderr) {
            let out = read_output(stdout, utf8, run)?;
            let err = read_output(stderr, utf8, run)?;
            result["stdout"] = json!(if out.is_empty() { &err } else { &out });
            result["stdoutOnly"] = json!(out);
            result["stderr"] = json!(err);
        }
    }
    Ok(result)
}

pub(super) fn select(raw: &str, run: &Resources) -> Result<Value> {
    let path = local(raw)?;
    run.check()?;
    unsafe {
        let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if hr < 0 && hr != RPC_E_CHANGED_MODE {
            return Err(Error::step("无法初始化资源管理器接口"));
        }
        let item = ILCreateFromPathW(wide(&path.to_string_lossy()).as_ptr());
        let active = run.check();
        let success = if !item.is_null() {
            let result = active.is_ok() && SHOpenFolderAndSelectItems(item, 0, null(), 0) >= 0;
            CoTaskMemFree(item.cast());
            result
        } else {
            false
        };
        if hr >= 0 {
            CoUninitialize()
        }
        active?;
        if !success {
            return Err(Error::step("无法在资源管理器中定位文件"));
        }
    }
    Ok(json!({}))
}

fn association(ext: &str, verb: &str) -> bool {
    let mut len = 0;
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_COMMAND,
            wide(ext).as_ptr(),
            wide(verb).as_ptr(),
            null_mut(),
            &mut len,
        );
    }
    len > 1
}

pub(super) fn shell(p: &Values, run: &Resources) -> Result<Value> {
    let op = param(p, "operation", "getverb");
    let raw = param(p, "pathorext", ".txt");
    let verbs = [("open", "打开"), ("edit", "编辑")];
    if matches!(op.as_str(), "getverb" | "gettitles") {
        let ext = if raw.starts_with('.') {
            raw
        } else {
            format!(
                ".{}",
                Path::new(&raw)
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
            )
        };
        if ext.len() > 64 || !ext[1..].chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Error::step("无效的扩展名"));
        }
        let (allowed, titles): (Vec<_>, Vec<_>) = verbs
            .into_iter()
            .filter(|(v, _)| association(&ext, v))
            .unzip();
        return Ok(json!({"verbs":allowed,"titles":titles}));
    }
    let verb = match op.as_str() {
        "execverb" => param(p, "verb", ""),
        "execbytitle" => verbs
            .into_iter()
            .find(|(_, t)| param(p, "title", "") == *t)
            .map(|(v, _)| v.to_owned())
            .unwrap_or_default(),
        _ => return Err(denied("仅支持查询或执行打开、编辑")),
    };
    if !matches!(verb.as_str(), "open" | "edit") {
        return Err(denied("拒绝此 Shell 动词"));
    }
    let paths = match p.get("pathlist") {
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| v.as_str().unwrap_or_default())
            .collect::<Vec<_>>(),
        Some(Value::String(s)) if !s.is_empty() => s.lines().collect(),
        _ => vec![raw.as_str()],
    };
    if paths.is_empty() || paths.len() > 10 {
        return Err(Error::step("仅支持 1 到 10 个文件"));
    }
    let mut files = vec![];
    for raw in paths {
        let path = local(raw)?;
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "txt" | "log" | "md" | "png" | "jpg" | "jpeg" | "bmp" | "gif" | "pdf" | "csv" | "json"
        ) || !path.is_file()
        {
            return Err(denied("仅允许打开或编辑常用文档与图片文件"));
        }
        files.push(path.to_string_lossy().into_owned());
    }
    let list = files.join("\n");
    if list.len() > 2048 {
        return Err(Error::step("待确认文件列表过长"));
    }
    confirm(
        &format!("允许动作对以下文件执行 {verb} 吗？\n\n{list}"),
        run,
    )?;
    for path in files {
        run.check()?;
        let code = unsafe {
            ShellExecuteW(
                null_mut(),
                wide(&verb).as_ptr(),
                wide(&path).as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        } as isize;
        if code <= 32 {
            return Err(Error::step(format!("系统未执行 {verb} ({code})")));
        }
    }
    Ok(json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn denied_before_confirmation() {
        for request in [
            json!({"runas":true}),
            json!({"username":"x"}),
            json!({"password":"x"}),
            json!({"windowstyle":1}),
            json!({"arg":"a\u{202e}b"}),
        ] {
            assert!(validate_run(request.as_object().unwrap()).is_err());
        }
        assert!(validate_run(json!({"arg":"\"a b\" --flag"}).as_object().unwrap()).is_ok());
        assert!(executable("relative/cmd.exe").is_err());
        assert!(executable(r"C:\x.cmd").is_err());
        assert!(
            shell(
                json!({"operation":"execverb","verb":"delete"})
                    .as_object()
                    .unwrap(),
                &Resources::default()
            )
            .is_err()
        );
    }
    #[test]
    fn bounded_console_capture() {
        let bytes = capture(std::io::Cursor::new(b"test"))
            .recv()
            .unwrap()
            .unwrap();
        assert_eq!(decode(bytes, true), "test");
        assert!(capture(std::io::repeat(0)).recv().unwrap().is_err());
    }

    #[test]
    fn console_wait_respects_action_deadline() {
        let opts = quicker_engine::Options {
            timeout: Duration::from_millis(15),
            ..Default::default()
        };
        let (_tx, rx) = std::sync::mpsc::channel();
        let start = Instant::now();
        assert_eq!(
            read_output(rx, true, &Resources::for_run(&opts))
                .unwrap_err()
                .code,
            "TIMEOUT"
        );
        assert!(start.elapsed() < Duration::from_millis(800));
    }
}
