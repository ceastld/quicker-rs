//! 每次运行只持有自己的进度窗口和一个等待窗口。UI 线程拥有窗口和消息队列。
use crate::desktop::wide;
use quicker_engine::{Error, Result, Value, Values};
use std::{
    cell::Cell,
    collections::BTreeMap,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{
            ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETPOS,
            PBM_SETRANGE32,
        },
        WindowsAndMessaging::*,
    },
};

const REPORT: u16 = 810;
const WAIT: u16 = 820;
const FIRST_BUTTON: i32 = 821;
const HELP: i32 = 829;

fn string(p: &Values, key: &str, default: &str) -> String {
    match p.get(key) {
        None | Some(Value::Null) => default.to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    }
}
fn numeric(s: &str) -> Result<f64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| Error::step("进度参数需要有限数值"))
}
fn percentage(s: &str) -> Result<f64> {
    let value = numeric(s)?;
    if !(0.0..=100.0).contains(&value) {
        return Err(Error::step("进度百分比应为 0 到 100"));
    }
    Ok(value)
}
fn fraction(s: &str) -> Result<Option<f64>> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    let (a, b) = s
        .split_once('/')
        .ok_or_else(|| Error::step("进度参数应为 当前值/总数"))?;
    let (value, total) = (numeric(a)?, numeric(b)?);
    if total <= 0. || value < 0. || value > total {
        return Err(Error::step("进度的当前值或总数无效"));
    }
    Ok(Some(value / total * 100.))
}
fn operations(raw: &str) -> Result<Vec<(String, String)>> {
    let mut items = vec![];
    for line in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let (label, key) = line.split_once('|').unwrap_or((line, line));
        if label.trim().is_empty() || items.len() >= 8 {
            return Err(Error::step("等待窗口最多支持 8 个非空的附加按钮"));
        }
        items.push((label.trim().into(), key.trim().into()));
    }
    Ok(items)
}

#[derive(Clone)]
struct View {
    resource: u16,
    title: String,
    prompt: String,
    text: String,
    bar: Option<f64>,
    caption: String,
    buttons: Vec<(String, String)>,
    ok: String,
    help: String,
    stop: bool,
    location: String,
    activation: String,
    close_after: Option<Duration>,
    slot: usize,
}
impl View {
    fn parse(resource: u16, p: &Values, slot: usize) -> Result<Self> {
        let wait = resource == WAIT;
        let title = string(p, "title", if wait { "完成后继续" } else { "" });
        let prompt = if wait {
            string(p, "prompt", "请在完成操作后点下面的按钮")
        } else {
            title.clone()
        };
        let (bar, caption) = if wait {
            let s = string(p, "progress", "");
            (fraction(&s)?, s)
        } else {
            let n = percentage(&string(p, "percentage", "0"))?;
            (Some(n), format!("{n:.1}%"))
        };
        let activation = string(p, "activatemode", "NotActivatable");
        if !matches!(
            activation.as_str(),
            "NotActivatable" | "NotActivated" | "AutoActivate"
        ) {
            return Err(Error::step("无法识别等待窗口激活模式"));
        }
        let location = string(p, "winlocation", "BottomRight");
        if !matches!(
            location.as_str(),
            "WithMouse1"
                | "WithMouse2"
                | "CenterScreen"
                | "TopLeft"
                | "TopCenter"
                | "TopRight"
                | "LeftCenter"
                | "RightCenter"
                | "BottomLeft"
                | "BottomCenter"
                | "BottomRight"
                | "LastPosition"
        ) {
            return Err(Error::step("无法识别等待窗口位置"));
        }
        let seconds = numeric(&string(p, "autocloseseconds", "0"))?;
        if !(0.0..=86400.).contains(&seconds) {
            return Err(Error::step("自动关闭时间应为 0 到 86400 秒"));
        }
        let close_after = (seconds > 0.).then(|| Duration::from_secs_f64(seconds));
        Ok(Self {
            resource,
            title,
            prompt,
            text: string(p, "text", ""),
            bar,
            caption,
            buttons: operations(&string(p, "operations", ""))?,
            ok: string(p, "btntext", "完成"),
            help: string(p, "help", ""),
            stop: wait
                && matches!(
                    string(p, "stopactionifclose", "true")
                        .trim()
                        .to_lowercase()
                        .as_str(),
                    "true" | "1"
                ),
            location,
            activation,
            close_after,
            slot,
        })
    }
}

fn set_label(hwnd: HWND, id: i32, text: &str, visible: bool) {
    unsafe {
        SetDlgItemTextW(hwnd, id, wide(text).as_ptr());
        ShowWindow(
            GetDlgItem(hwnd, id),
            if visible { SW_SHOWNA } else { SW_HIDE },
        );
    }
}
fn render(hwnd: HWND, v: &View) {
    unsafe {
        SetWindowTextW(
            hwnd,
            wide(if v.resource == REPORT {
                "动作进度"
            } else {
                &v.title
            })
            .as_ptr(),
        );
        set_label(hwnd, 811, &v.prompt, true);
        set_label(hwnd, 814, &v.caption, v.bar.is_some());
        let bar = GetDlgItem(hwnd, 813);
        ShowWindow(bar, if v.bar.is_some() { SW_SHOWNA } else { SW_HIDE });
        SendMessageW(bar, PBM_SETRANGE32, 0, 1000);
        SendMessageW(
            bar,
            PBM_SETPOS,
            (v.bar.unwrap_or(0.) * 10.).round() as usize,
            0,
        );
        if v.resource == REPORT {
            set_label(hwnd, 812, &v.text, true);
            return;
        }
        for i in 0..8 {
            let label = v.buttons.get(i).map_or("", |pair| pair.0.as_str());
            set_label(hwnd, FIRST_BUTTON + i as i32, label, !label.is_empty());
        }
        set_label(hwnd, IDOK, &v.ok, !v.ok.is_empty());
        set_label(hwnd, HELP, "帮助", !v.help.is_empty());
        // 去掉未使用的按钮行。窗口尺寸根据对话框字体的逻辑单位计算。
        let skip = if v.buttons.is_empty() {
            48
        } else if v.buttons.len() <= 4 {
            24
        } else {
            0
        };
        let mut rect = RECT {
            right: 330,
            bottom: 153 - skip,
            ..Default::default()
        };
        MapDialogRect(hwnd, &mut rect);
        let mut frame = RECT::default();
        let mut client = RECT::default();
        GetWindowRect(hwnd, &mut frame);
        GetClientRect(hwnd, &mut client);
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            rect.right + frame.right - frame.left - client.right,
            rect.bottom + frame.bottom - frame.top - client.bottom,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        );
        for (id, left, width) in [(IDOK, 237, 83), (HELP, 10, 73)] {
            let mut pos = RECT {
                left,
                top: 126 - skip,
                right: left + width,
                bottom: 145 - skip,
            };
            MapDialogRect(hwnd, &mut pos);
            MoveWindow(
                GetDlgItem(hwnd, id),
                pos.left,
                pos.top,
                pos.right - pos.left,
                pos.bottom - pos.top,
                1,
            );
        }
    }
}
fn position(hwnd: HWND, v: &View, last: Option<POINT>) {
    unsafe {
        let mut pt = POINT::default();
        let mut r = RECT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetCursorPos(&mut pt);
        if v.location == "LastPosition"
            && let Some(prev) = last
        {
            pt = prev;
        }
        if GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut info) == 0
            || GetWindowRect(hwnd, &mut r) == 0
        {
            return;
        }
        let work = info.rcWork;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let xmax = (work.right - w).max(work.left);
        let ymax = (work.bottom - h).max(work.top);
        let (x, y) = match v.location.as_str() {
            "WithMouse1" => (pt.x - w / 2, pt.y - h / 2),
            "WithMouse2" => (pt.x + 12, pt.y + 16),
            "LastPosition" if last.is_some() => (pt.x, pt.y),
            loc => {
                let x = if loc.contains("Left") {
                    work.left + 12
                } else if loc.contains("Right") || loc == "LastPosition" {
                    xmax - 12
                } else {
                    (work.left + xmax) / 2
                };
                let y = if loc.contains("Top") {
                    work.top + 12
                } else if loc.contains("Bottom") || loc == "LastPosition" {
                    ymax - 12 - v.slot as i32 * (h + 8)
                } else {
                    (work.top + ymax) / 2
                };
                (x, y)
            }
        };
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x.clamp(work.left, xmax),
            y.clamp(work.top, ymax),
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

thread_local! {static CLICK:Cell<i32>=const {Cell::new(0)};}
unsafe extern "system" fn dialog(_hwnd: HWND, msg: u32, w: WPARAM, _l: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => 1,
        WM_CLOSE => {
            CLICK.set(IDCANCEL);
            1
        }
        WM_COMMAND => {
            CLICK.set((w & 0xffff) as i32);
            1
        }
        _ => 0,
    }
}
struct OwnedWindow(HWND);
impl Drop for OwnedWindow {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.0, 1);
            DestroyWindow(self.0);
        }
    }
}
#[derive(Clone)]
struct Clock {
    cancel: Arc<AtomicBool>,
    start: Instant,
    timeout: Duration,
}
impl Clock {
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::new("CANCELLED", "等待已取消"));
        }
        if self.start.elapsed() >= self.timeout {
            return Err(Error::new("TIMEOUT", "等待窗口已超时"));
        }
        Ok(())
    }
}

#[derive(Default, Clone)]
struct Closed {
    selected: String,
    last: Option<POINT>,
}
enum Request {
    Render(Box<View>),
    Close,
}

fn dialog_loop(
    mut view: View,
    clock: Clock,
    last: Option<POINT>,
    rx: mpsc::Receiver<Request>,
    ready: &mpsc::Sender<Result<()>>,
) -> Result<Closed> {
    let hwnd = unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&icc);
        CreateDialogParamW(
            GetModuleHandleW(std::ptr::null()),
            view.resource as usize as *const u16,
            null_mut(),
            Some(dialog),
            0,
        )
    };
    if hwnd.is_null() {
        return Err(Error::step("创建等待或进度窗口失败"));
    }
    let _window = OwnedWindow(hwnd);
    unsafe {
        if SetTimer(hwnd, 1, 30, None) == 0 {
            return Err(Error::step("无法启动窗口更新计时器"));
        }
        if view.activation == "NotActivatable" {
            let flags = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, flags | WS_EX_NOACTIVATE as i32);
        }
        render(hwnd, &view);
        position(hwnd, &view, last);
        let activate = view.activation == "AutoActivate";
        ShowWindow(hwnd, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if activate {
            SetForegroundWindow(hwnd);
        }
    }
    let mut shown = Instant::now();
    let mut help = false;
    let mut selected = String::new();
    let _ = ready.send(Ok(()));
    'pump: loop {
        clock.check()?;
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Request::Close => break 'pump,
                Request::Render(next) => {
                    let reposition = view.location != next.location;
                    view = *next;
                    render(hwnd, &view);
                    if reposition {
                        position(hwnd, &view, last);
                    }
                    shown = Instant::now();
                    help = false;
                }
            }
        }
        if view.close_after.is_some_and(|d| shown.elapsed() >= d) {
            break;
        }
        unsafe {
            let mut msg = MSG::default();
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                break;
            }
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let id = CLICK.take();
        match id {
            IDCANCEL => {
                if view.stop {
                    clock.cancel.store(true, Ordering::Relaxed);
                    return Err(Error::new("CANCELLED", "用户关闭了等待窗口"));
                }
                break;
            }
            IDOK if !view.ok.is_empty() => break,
            HELP => {
                help = !help;
                set_label(
                    hwnd,
                    811,
                    if help { &view.help } else { &view.prompt },
                    true,
                );
                set_label(hwnd, HELP, if help { "返回" } else { "帮助" }, true);
            }
            FIRST_BUTTON..=828
                if let Some((_, value)) = view.buttons.get((id - FIRST_BUTTON) as usize) =>
            {
                selected = value.clone();
                break;
            }
            _ => {}
        }
    }
    let mut r = RECT::default();
    let last = (unsafe { GetWindowRect(hwnd, &mut r) } != 0).then_some(POINT {
        x: r.left,
        y: r.top,
    });
    Ok(Closed { selected, last })
}

struct Window {
    thread: Option<JoinHandle<Result<Closed>>>,
    sender: mpsc::SyncSender<Request>,
    params: Values,
    slot: usize,
}
impl Window {
    fn open(
        resource: u16,
        p: &Values,
        clock: &Clock,
        last: Option<POINT>,
        slot: usize,
    ) -> Result<Self> {
        let view = View::parse(resource, p, slot)?;
        let (sender, rx) = mpsc::sync_channel(16);
        let (ready, init) = mpsc::channel();
        let clock = clock.clone();
        let handle = thread::Builder::new()
            .name("动作进度".into())
            .spawn(move || {
                let status = dialog_loop(view, clock, last, rx, &ready);
                if let Err(e) = &status {
                    let _ = ready.send(Err(e.clone()));
                }
                status
            })
            .map_err(|_| Error::step("无法启动进度窗口线程"))?;
        let window = Self {
            thread: Some(handle),
            sender,
            params: p.clone(),
            slot,
        };
        init.recv()
            .map_err(|_| Error::step("进度窗口初始化失败"))??;
        Ok(window)
    }
    fn update(&mut self, resource: u16, p: &Values) -> Result<()> {
        let mut next = self.params.clone();
        next.extend(p.clone());
        let view = View::parse(resource, &next, self.slot)?;
        self.sender
            .send(Request::Render(Box::new(view)))
            .map_err(|_| Error::step("窗口已经关闭"))?;
        self.params = next;
        Ok(())
    }
    fn finish(&mut self, close: bool) -> Result<Closed> {
        let Some(handle) = self.thread.take() else {
            return Ok(Closed::default());
        };
        if close {
            let _ = self.sender.send(Request::Close);
        }
        handle.join().map_err(|_| Error::step("进度窗口线程异常"))?
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.finish(true);
    }
}

pub(crate) struct Progress {
    clock: Clock,
    reports: BTreeMap<i32, Window>,
    next: i32,
    wait: Option<Window>,
    closed: Closed,
}
impl Default for Progress {
    fn default() -> Self {
        Self::new(Arc::default(), Duration::from_secs(3600))
    }
}
impl Drop for Progress {
    fn drop(&mut self) {
        for w in self.reports.values().chain(self.wait.iter()) {
            let _ = w.sender.try_send(Request::Close);
        }
        self.reports.clear();
        self.wait.take();
    }
}
impl Progress {
    pub(crate) fn new(cancel: Arc<AtomicBool>, timeout: Duration) -> Self {
        Self {
            clock: Clock {
                cancel,
                start: Instant::now(),
                timeout,
            },
            reports: BTreeMap::new(),
            next: 1,
            wait: None,
            closed: Closed::default(),
        }
    }
    fn report(&mut self, p: &Values) -> Result<Values> {
        let kind = string(p, "type", "REQUEST_ID");
        let id = if kind == "REQUEST_ID" {
            let slot = (0..8)
                .find(|&i| !self.reports.values().any(|w| w.slot == i))
                .ok_or_else(|| Error::new("LIMIT", "最多同时显示 8 个进度条"))?;
            let id = self.next;
            self.next = self
                .next
                .checked_add(1)
                .ok_or_else(|| Error::new("LIMIT", "进度条 ID 已用尽"))?;
            self.reports
                .insert(id, Window::open(REPORT, p, &self.clock, None, slot)?);
            id
        } else {
            let id = string(p, "progressid", "0")
                .parse()
                .map_err(|_| Error::step("进度条 ID 无效"))?;
            let missing = || Error::step("本次动作中不存在此进度条");
            match kind.as_str() {
                "UPDATE_PROGRESS" => self
                    .reports
                    .get_mut(&id)
                    .ok_or_else(missing)?
                    .update(REPORT, p)?,
                "REMOVE" => {
                    self.reports.remove(&id).ok_or_else(missing)?.finish(true)?;
                }
                _ => return Err(Error::step("不支持该进度操作")),
            }
            id
        };
        Ok(Values::from_iter([("progressId".into(), id.into())]))
    }
    fn finish_wait(&mut self, close: bool) -> Result<()> {
        if let Some(mut win) = self.wait.take() {
            self.closed = win.finish(close)?;
        }
        Ok(())
    }
    fn waiting(&mut self, p: &Values) -> Result<Values> {
        if self
            .wait
            .as_ref()
            .and_then(|w| w.thread.as_ref())
            .is_some_and(JoinHandle::is_finished)
        {
            self.finish_wait(false)?;
        }
        let mode = string(p, "mode", "show");
        match mode.as_str() {
            "show" | "showAndWaitClose" => {
                self.finish_wait(true)?;
                self.wait = Some(Window::open(WAIT, p, &self.clock, self.closed.last, 0)?);
                self.closed.selected.clear();
                if mode == "showAndWaitClose" {
                    self.finish_wait(false)?
                }
            }
            "waitClose" => self.finish_wait(false)?,
            "check" => {}
            "close" => self.finish_wait(true)?,
            "update" => self
                .wait
                .as_mut()
                .ok_or_else(|| Error::step("尚未显示等待窗口"))?
                .update(WAIT, p)?,
            _ => return Err(Error::step("不支持该等待窗口操作")),
        }
        Ok(Values::from_iter([
            ("isClosed".into(), self.wait.is_none().into()),
            (
                "selectedOperation".into(),
                self.closed.selected.clone().into(),
            ),
        ]))
    }
    pub(crate) fn execute(&mut self, runner: &str, p: &Values) -> Result<Values> {
        self.clock.check()?;
        match runner {
            "reportprogress" => self.report(p),
            "showwaitwin" => self.waiting(p),
            _ => Err(Error::step("未知进度或等待操作")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn values(data: Value) -> Values {
        data.as_object().unwrap().clone()
    }
    #[test]
    fn progress_range_and_button_values() {
        let params = values(
            json!({"progress":"40/80","operations":"跳过|next\r\n重试\n确认|ok|42","btntext":"","autocloseseconds":"0.5"}),
        );
        let state = View::parse(WAIT, &params, 0).unwrap();
        assert_eq!(state.bar, Some(50.));
        assert_eq!(state.buttons[0], ("跳过".into(), "next".into()));
        assert_eq!(state.buttons[1].1, "重试");
        assert_eq!(state.buttons[2].1, "ok|42");
        assert!(state.ok.is_empty());
        assert_eq!(state.close_after, Some(Duration::from_millis(500)));
        assert!(state.stop);
        let report = View::parse(REPORT, &values(json!({"percentage":"30.25"})), 0).unwrap();
        assert_eq!(report.bar, Some(30.25));
        assert!(!report.stop);
    }
    #[test]
    fn reject_invalid_progress_before_opening_windows() {
        for p in ["1/0", "-1/10", "14/13", "4", "1/NaN", "inf/1"] {
            assert!(fraction(p).is_err());
        }
        for p in ["-1", "101", "NaN", "infinity"] {
            assert!(percentage(p).is_err());
        }
        assert!(operations("1\n2\n3\n4\n5\n6\n7\n8\n9").is_err());
        assert!(operations("|value").is_err());
        let mut session = Progress::default();
        let update = values(json!({"type":"UPDATE_PROGRESS","progressid":4}));
        assert!(session.execute("reportprogress", &update).is_err());
        let check = values(json!({"mode":"check"}));
        assert_eq!(
            session.execute("showwaitwin", &check).unwrap()["isClosed"],
            true
        );
        session.clock.cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            session.execute("showwaitwin", &check).unwrap_err().code,
            "CANCELLED"
        );
    }
}

#[cfg(test)]
#[path = "progress_behavior.rs"]
mod progress_behavior;
