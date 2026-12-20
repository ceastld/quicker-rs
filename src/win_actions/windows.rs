use super::*;
use windows_sys::Win32::{
    Graphics::{Dwm::*, Gdi::*},
    UI::Input::Ime::ImmGetDefaultIMEWnd,
};

pub(super) fn all() -> Result<Vec<HWND>> {
    unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> i32 {
        // SAFETY: EnumWindows 同步调用，指针指向本次枚举期间唯一可写的向量。
        unsafe { (*(param as *mut Vec<HWND>)).push(hwnd) };
        1
    }
    let mut list = vec![];
    if unsafe { EnumWindows(Some(collect), (&mut list as *mut Vec<HWND>) as isize) } == 0 {
        return Err(failed("枚举窗口失败"));
    }
    Ok(list)
}

pub(super) fn pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}
pub(super) fn title(hwnd: HWND) -> String {
    let mut buf = vec![0; 32768];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n as usize])
}
pub(super) fn class(hwnd: HWND) -> String {
    let mut buf = [0; 256];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n as usize])
}
pub(super) fn activate(hwnd: HWND, run: &Resources) -> Result<()> {
    run.check()?;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return Err(Error::step("窗口已失效"));
        }
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
        for _ in 0..20 {
            run.check()?;
            if GetForegroundWindow() == hwnd && IsIconic(hwnd) == 0 {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
    Err(Error::step("Windows 未将目标窗口切换到前台"))
}

fn name(hwnd: HWND) -> String {
    let path = process::details(pid(hwnd)).0;
    Path::new(&path)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub(super) fn wait(p: &Values, run: &Resources) -> Result<Value> {
    let condition = param(p, "waitfor", "appeared").to_ascii_lowercase();
    let fixed = match param(p, "targettype", "query")
        .to_ascii_lowercase()
        .as_str()
    {
        "query" => None,
        "hwnd" | "handle" => Some(number(p, "hwnd", 0isize)? as HWND),
        _ => return Err(Error::step("未知窗口目标类型")),
    };
    let identity = fixed.map(|hwnd| (pid(hwnd), class(hwnd)));
    let contains = param(p, "titlecontains", "").to_lowercase();
    let class_filter = param(p, "classname", "").to_lowercase();
    let process_filter = param(p, "processname", "").to_lowercase();
    let process_filter = process_filter
        .strip_suffix(".exe")
        .unwrap_or(&process_filter);
    if process_filter.contains(['\\', '/']) {
        return Err(Error::step("进程名不能包含路径"));
    }
    let hidden = flag(p, "includehidden")?;
    let seconds = number(p, "timeoutseconds", 10.0f64)?;
    if !(0.0..=30.0).contains(&seconds) {
        return Err(Error::new("LIMIT", "窗口等待最长 30 秒"));
    }
    let timeout = Duration::from_secs_f64(if seconds == 0. { 30. } else { seconds });
    let start = Instant::now();
    let mut attempts = 0;
    let mut last = None;
    loop {
        run.check()?;
        attempts += 1;
        let front = unsafe { GetForegroundWindow() };
        let mut outcome = "matched";
        let mut message = "";
        let mut matches = if let (Some(hwnd), Some((old_pid, old_class))) = (fixed, &identity) {
            if *old_pid == 0 || hwnd.is_null() {
                outcome = "invalidTarget";
                message = "窗口句柄无效";
                vec![]
            } else if pid(hwnd) != *old_pid || class(hwnd) != *old_class {
                if !matches!(condition.as_str(), "disappeared" | "closed") {
                    outcome = "targetLost";
                    message = "原窗口已关闭或句柄被复用";
                }
                vec![]
            } else {
                vec![hwnd]
            }
        } else {
            all()?
                .into_iter()
                .filter(|&hwnd| {
                    (hidden || unsafe { IsWindowVisible(hwnd) != 0 })
                        && (class_filter.is_empty() || class(hwnd).to_lowercase() == class_filter)
                        && (contains.is_empty() || title(hwnd).to_lowercase().contains(&contains))
                        && (process_filter.is_empty()
                            || name(hwnd).to_lowercase() == process_filter)
                })
                .collect()
        };
        match condition.as_str() {
            "appeared" | "disappeared" | "closed" => {}
            "foreground" | "activated" | "active" => matches.retain(|&w| w == front),
            "visible" => matches.retain(|&w| unsafe { IsWindowVisible(w) != 0 }),
            "hidden" => matches.retain(|&w| unsafe { IsWindowVisible(w) == 0 }),
            "minimized" => matches.retain(|&w| unsafe { IsIconic(w) != 0 }),
            _ => return Err(Error::step("未知窗口等待条件")),
        }
        let matched = matches.is_empty() == matches!(condition.as_str(), "disappeared" | "closed");
        if !matched && outcome == "matched" && start.elapsed() >= timeout {
            outcome = "timedOut";
            message = "等待窗口超时"
        }
        if matched || outcome != "matched" {
            let hwnd = matches
                .first()
                .copied()
                .or(last)
                .or(fixed)
                .unwrap_or(null_mut());
            let found = !matches.is_empty();
            return Ok(
                json!({"isSuccess":outcome=="matched","outcome":outcome,"message":message,"hWnd":hwnd as isize,
                    "matchedCount":matches.len(),"attemptCount":attempts,"elapsedMs":start.elapsed().as_millis() as u64,
                    "isVisible":found&&unsafe{IsWindowVisible(hwnd)!=0},"isForeground":found&&hwnd==front,
                    "isMinimized":found&&unsafe{IsIconic(hwnd)!=0},"title":if found{title(hwnd)}else{String::new()},
                    "className":if found{class(hwnd)}else{String::new()},"processName":if found{name(hwnd)}else{String::new()}
                }),
            );
        }
        last = matches.first().copied().or(last);
        let pause = Instant::now();
        let duration = Duration::from_millis(100).min(timeout.saturating_sub(start.elapsed()));
        while pause.elapsed() < duration {
            run.check()?;
            thread::sleep(Duration::from_millis(20).min(duration.saturating_sub(pause.elapsed())));
        }
    }
}

fn area(raw: &str, work: RECT) -> Result<[i32; 4]> {
    let invalid = || Error::step("区域需四个坐标，支持百分比");
    let mut coords = [0; 4];
    let mut parts = raw.split(',').map(str::trim);
    for (i, value) in coords.iter_mut().enumerate() {
        let raw = parts.next().ok_or_else(invalid)?;
        let (a, b) = if i % 2 == 0 {
            (work.left, work.right)
        } else {
            (work.top, work.bottom)
        };
        *value = if let Some(raw) = raw.strip_suffix('%') {
            let ratio = raw.parse::<f64>().map_err(|_| invalid())?;
            if !(0.0..=100.0).contains(&ratio) {
                return Err(invalid());
            }
            a + ((b - a) as f64 * ratio / 100.).round() as i32
        } else {
            raw.parse().map_err(|_| invalid())?
        };
    }
    if parts.next().is_some() {
        return Err(invalid());
    }
    let [x, y, right, bottom] = coords;
    Ok([
        x,
        y,
        right.checked_sub(x).ok_or_else(invalid)?,
        bottom.checked_sub(y).ok_or_else(invalid)?,
    ])
}

fn border_color(raw: &str) -> Result<u32> {
    match raw {
        "" => Ok(0xffff_ffff),
        "none" => Ok(0xffff_fffe),
        _ => {
            let raw = raw.trim_start_matches('#');
            if !matches!(raw.len(), 6 | 8) || !raw.is_ascii() {
                return Err(Error::step("颜色格式应为 #RRGGBB"));
            }
            let rgb = u32::from_str_radix(raw, 16).map_err(|_| Error::step("颜色无效"))?;
            Ok((rgb & 255) << 16 | rgb & 0xff00 | (rgb >> 16) & 255)
        }
    }
}

pub(super) fn operation(p: &Values, run: &Resources) -> Result<Value> {
    let mut hwnd = number(p, "hwnd", 0isize)? as HWND;
    let kind = param(p, "type", "move");
    unsafe {
        if hwnd.is_null() {
            hwnd = GetForegroundWindow()
        }
        if hwnd.is_null()
            || IsWindow(hwnd) == 0
            || hwnd == GetDesktopWindow()
            || hwnd == GetShellWindow()
            || GetAncestor(hwnd, GA_ROOT) != hwnd
        {
            return Err(denied("仅可操作有效的应用顶层窗口"));
        }
        let is_top = || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
        let ok = match kind.as_str() {
            "move" | "move_ex" => {
                let [x, y, w, h] = if kind == "move_ex" {
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                        == 0
                    {
                        return Err(failed("获取屏幕工作区失败"));
                    }
                    area(&param(p, "area", "25%,25%,75%,75%"), info.rcWork)?
                } else {
                    let mut rect = RECT::default();
                    if GetWindowRect(hwnd, &mut rect) == 0 {
                        return Err(failed("获取窗口尺寸失败"));
                    }
                    let w = number(p, "width", 500i32)?;
                    let h = number(p, "height", 500i32)?;
                    [
                        number(p, "x", 100i32)?,
                        number(p, "y", 100i32)?,
                        if w == -1 { rect.right - rect.left } else { w },
                        if h == -1 { rect.bottom - rect.top } else { h },
                    ]
                };
                if w < 1 || h < 1 {
                    return Err(Error::step("窗口尺寸无效"));
                }
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    x,
                    y,
                    w,
                    h,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                ) != 0
            }
            "setTopmost" | "toggleTopMost" | "removeTopmost" | "setBottom" => {
                let order = match kind.as_str() {
                    "setBottom" => HWND_BOTTOM,
                    "removeTopmost" => HWND_NOTOPMOST,
                    "toggleTopMost" if is_top() => HWND_NOTOPMOST,
                    _ => HWND_TOPMOST,
                };
                SetWindowPos(
                    hwnd,
                    order,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                ) != 0
            }
            "SET_FOREGROUND" => {
                activate(hwnd, run)?;
                true
            }
            "show" => {
                let command = match param(p, "showcmd", "3").as_str() {
                    "3" => SW_MAXIMIZE,
                    "5" => SW_SHOW,
                    "6" => SW_MINIMIZE,
                    "9" => SW_RESTORE,
                    "TOGGLE_MAXMIZE" => {
                        if IsZoomed(hwnd) != 0 {
                            SW_RESTORE
                        } else {
                            SW_MAXIMIZE
                        }
                    }
                    _ => return Err(denied("仅支持显示、最小化、最大化和还原")),
                };
                ShowWindowAsync(hwnd, command) != 0
            }
            "setBorderColor" => {
                let color = border_color(&param(p, "bordercolor", ""))?;
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR as u32,
                    (&color as *const u32).cast(),
                    size_of::<u32>() as u32,
                ) >= 0
            }
            "close" | "kill" => return Err(denied("不允许关闭窗口或终止进程")),
            _ => return Err(Error::step("不支持的窗口操作")),
        };
        if !ok {
            return Err(Error::step("Windows 拒绝窗口操作"));
        }
        Ok(json!({"isTopmost":is_top()}))
    }
}

thread_local! {static PREVIOUS:std::cell::Cell<Option<(isize,u32,bool)>>=const{std::cell::Cell::new(None)};}

pub(super) fn ime(p: &Values, target: &Target, run: &Resources) -> Result<Value> {
    if !target.active() {
        return Err(Error::step("前台窗口已改变"));
    }
    let hwnd = unsafe { ImmGetDefaultIMEWnd(target.hwnd as HWND) };
    if hwnd.is_null() {
        return Err(Error::step("窗口没有可控制的输入法"));
    }
    let send = |code: usize, value: isize| -> Result<bool> {
        let mut output = 0;
        if unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_IME_CONTROL,
                code,
                value,
                SMTO_ABORTIFHUNG,
                500,
                &mut output,
            )
        } == 0
        {
            return Err(failed("输入法未响应"));
        }
        Ok(output != 0)
    };
    const GET: usize = 0x0005;
    const SET: usize = 0x0006;
    let before = send(GET, 0)?;
    let op = param(p, "operation", "GET_STATE");
    let desired = match op.as_str() {
        "GET_STATE" => return Ok(json!({"isEnabled":before})),
        "ENABLE" => true,
        "DISABLE" => false,
        "RESTORE" => {
            PREVIOUS
                .get()
                .filter(|(w, pid, _)| *w == target.hwnd && *pid == target.pid)
                .ok_or_else(|| Error::step("没有当前窗口的输入法记录"))?
                .2
        }
        _ => return Err(Error::step("未知输入法操作")),
    };
    if before != desired {
        run.check()?;
        send(SET, desired as isize)?;
    }
    if send(GET, 0)? != desired {
        return Err(Error::step("当前输入法不支持切换"));
    }
    PREVIOUS.set((op != "RESTORE").then_some((target.hwnd, target.pid, before)));
    Ok(json!({"isEnabled":desired}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_geometry_and_color() {
        let work = RECT {
            left: -1000,
            right: 0,
            top: 0,
            bottom: 800,
        };
        assert_eq!(
            area("25%,25%,75%,75%", work).unwrap(),
            [-750, 200, 500, 400]
        );
        assert!(area("0,0,200%,10", work).is_err());
        assert_eq!(border_color("#80335577").unwrap(), 0x775533);
    }
    #[test]
    fn own_hidden_window_only() {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                wide("STATIC").as_ptr(),
                wide("Quicker RS Test").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!hwnd.is_null());
            let params = json!({"targettype":"hwnd","hwnd":hwnd as isize,"timeoutseconds":0.2});
            let result = wait(params.as_object().unwrap(), &Resources::default());
            let opts = quicker_engine::Options::default();
            let cancellation = opts.cancel.clone();
            let cancel = thread::spawn(move || {
                thread::sleep(Duration::from_millis(30));
                cancellation.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            let pending = json!({"targettype":"hwnd","hwnd":hwnd as isize,"waitfor":"visible","timeoutseconds":2});
            let interrupted = wait(pending.as_object().unwrap(), &Resources::for_run(&opts));
            cancel.join().unwrap();
            let id = pid(hwnd);
            DestroyWindow(hwnd);
            assert_eq!(interrupted.unwrap_err().code, "CANCELLED");
            assert_eq!(id, std::process::id());
            let out = result.unwrap();
            assert_eq!(out["outcome"], "matched");
            assert_eq!(out["isVisible"], false);
            assert_eq!(out["title"], "Quicker RS Test");
        }
    }
}
