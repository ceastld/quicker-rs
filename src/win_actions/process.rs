use super::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;

fn basename(s: &str) -> String {
    let lower = s.to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

fn matches(query: &str, pid: u32, name: &str) -> bool {
    if let Ok(n) = query.parse::<u32>() {
        return n == pid;
    }
    if Path::new(query).is_absolute() {
        if !Path::new(query)
            .file_name()
            .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(name))
        {
            return false;
        }
        return details(pid).0.eq_ignore_ascii_case(query);
    }
    basename(query) == basename(name)
}

pub(super) fn find(query: &str) -> Result<Vec<u32>> {
    if query.trim().is_empty() {
        return Err(Error::step("请指定进程名、路径或 PID"));
    }
    // SAFETY: 快照句柄由本函数持有，PROCESSENTRY32W 大小先初始化，再交给 Win32 填充。
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(failed("无法读取进程列表"));
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snapshot, &mut entry);
        let mut ids = vec![];
        while ok != 0 {
            let len = entry
                .szExeFile
                .iter()
                .position(|x| *x == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if entry.th32ProcessID != 0 && matches(query.trim(), entry.th32ProcessID, &name) {
                ids.push(entry.th32ProcessID);
            }
            ok = Process32NextW(snapshot, &mut entry);
        }
        let error = GetLastError();
        CloseHandle(snapshot);
        if error != ERROR_NO_MORE_FILES {
            return Err(Error::step(format!("进程枚举失败 ({error})")));
        }
        Ok(ids)
    }
}

pub(super) fn details(pid: u32) -> (String, Option<String>) {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return (String::new(), None);
        }
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        let path = if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        };
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        let started = if GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) != 0
        {
            let ticks = ((start.dwHighDateTime as u64) << 32) | start.dwLowDateTime as u64;
            chrono::DateTime::from_timestamp_millis((ticks / 10000) as i64 - 11644473600000)
                .map(|t| t.to_rfc3339())
        } else {
            None
        };
        CloseHandle(handle);
        (path, started)
    }
}

pub(super) fn main_window(ids: &[u32], p: &Values) -> Result<Option<HWND>> {
    let filter = |key| -> Result<_> {
        let raw = param(p, key, "");
        if raw.is_empty() {
            return Ok(None);
        }
        if raw.len() > 16384 {
            return Err(Error::step("窗口筛选条件过长"));
        }
        let pattern = if let Some(regex) = raw.strip_prefix("regex:") {
            regex.to_owned()
        } else {
            regex::escape(&raw)
        };
        regex::RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .build()
            .map(Some)
            .map_err(|e| Error::step(e.to_string()))
    };
    let title = filter("windowtitle")?;
    let class = filter("classname")?;
    Ok(windows::all()?.into_iter().find(|&hwnd| {
        ids.contains(&windows::pid(hwnd))
            && unsafe { IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() }
            && title
                .as_ref()
                .is_none_or(|re| re.is_match(&windows::title(hwnd)))
            && class
                .as_ref()
                .is_none_or(|re| re.is_match(&windows::class(hwnd)))
    }))
}

pub(super) fn result(pid: u32, main: Option<HWND>) -> Value {
    json!({"pid":pid,"mainWinHandle":main.unwrap_or(null_mut()) as isize,"mainWinTitle":main.map(windows::title).unwrap_or_default()})
}

pub(super) fn exists(raw: &str, p: &Values) -> Result<Value> {
    let ids = find(raw)?;
    // 只有唯一匹配且未绑定窗口字段时才能免去桌面枚举。多进程仍优先选有主窗口的实例。
    let needs_window = p
        .get("_outputs")
        .and_then(Value::as_array)
        .is_none_or(|keys| {
            keys.iter()
                .any(|k| matches!(k.as_str(), Some("mainwinhandle" | "mainwintitle")))
        });
    let main = if ids.is_empty() || (ids.len() == 1 && !needs_window) {
        None
    } else {
        main_window(&ids, &Values::new())?
    };
    let id = main
        .map(windows::pid)
        .or_else(|| ids.first().copied())
        .unwrap_or(0);
    let (path, start) = if id == 0 {
        Default::default()
    } else {
        details(id)
    };
    let mut out = result(id, main);
    out["isExists"] = json!(id != 0);
    out["pidList"] = json!(ids);
    out["path"] = json!(path);
    out["startTime"] = json!(start);
    Ok(out)
}

pub(super) fn activate(p: &Values, run: &Resources) -> Result<Value> {
    let query = param(p, "process", "");
    let mut ids = find(&query)?;
    if ids.is_empty() && !param(p, "path", "").is_empty() {
        let args = json!({"path":param(p,"path",""),"waitinputidle":true});
        let result = launch::run(args.as_object().unwrap(), run)?;
        ids = find(&query)?;
        ids.retain(|&pid| result["pid"] == pid);
    }
    let hwnd = main_window(&ids, p)?.ok_or_else(|| Error::step("没有匹配的可见主窗口"))?;
    let pid = windows::pid(hwnd);
    if !ids.contains(&pid) {
        return Err(Error::step("窗口已失效"));
    }
    windows::activate(hwnd, run)?;
    Ok(result(pid, Some(hwnd)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn process_matching() {
        assert!(matches("Test", 1234, "test.EXE"));
        assert!(matches("1234", 1234, "test.exe"));
        assert!(!matches("test2", 1234, "test.exe"));
        assert!(!matches("1", 1234, "test.exe"));
    }
}
