//! 标准 DWM 窗框。GPUI 的透明标题栏已经接管 WM_NCCALCSIZE，保留原生非客户区和阴影。
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    UI::{Controls::MARGINS, HiDpi::GetDpiForWindow, Shell::*, WindowsAndMessaging::*},
};

const FRAME_ID: usize = 0x514b;
fn styles(style: u32, ex: u32, panel: bool) -> (u32, u32) {
    let mut style = (style & !WS_POPUP) | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU;
    let mut ex = ex & !(WS_EX_TOOLWINDOW | WS_EX_APPWINDOW);
    if panel {
        style &= !(WS_MAXIMIZEBOX | WS_MINIMIZEBOX);
        ex |= WS_EX_TOOLWINDOW;
    } else {
        style |= WS_MAXIMIZEBOX | WS_MINIMIZEBOX;
        ex |= WS_EX_APPWINDOW;
    }
    (style, ex)
}

fn decorate(hwnd: HWND) {
    unsafe {
        let value = |attr: i32, val: i32| {
            DwmSetWindowAttribute(
                hwnd,
                attr as u32,
                (&val as *const i32).cast(),
                size_of::<i32>() as u32,
            )
        };
        value(DWMWA_NCRENDERING_POLICY, DWMNCRP_ENABLED);
        // Windows 10 不支持圆角偏好时保留默认系统轮廓，不能用窗口区域裁掉 DWM 阴影。
        value(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
        DwmExtendFrameIntoClientArea(
            hwnd,
            &MARGINS {
                cyTopHeight: 1,
                ..Default::default()
            },
        );
    }
}

pub(crate) fn configure(hwnd: HWND, panel: bool) {
    unsafe {
        let (style, ex) = styles(
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
            panel,
        );
        SetWindowSubclass(hwnd, Some(frame_proc), FRAME_ID, panel as usize);
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
        decorate(hwnd);
        SetWindowPos(
            hwnd,
            if panel { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    panel: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(frame_proc), id);
        }
        // 快捷面板保留系统投影，但不允许拖拽改变网格尺寸。
        if panel != 0
            && msg == WM_SYSCOMMAND
            && matches!((wp & 0xfff0) as u32, SC_SIZE | SC_MAXIMIZE | SC_MINIMIZE)
        {
            return 0;
        }
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        match msg {
            WM_DWMCOMPOSITIONCHANGED => decorate(hwnd),
            WM_NCHITTEST if panel != 0 && (HTLEFT..=HTBOTTOMRIGHT).contains(&(result as u32)) => {
                return HTCLIENT as isize;
            }
            WM_GETMINMAXINFO if panel == 0 && lp != 0 => {
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                    != 0
                {
                    let limits = &mut *(lp as *mut MINMAXINFO);
                    let dpi = GetDpiForWindow(hwnd) as i32;
                    limits.ptMinTrackSize.x =
                        (920 * dpi / 96).min(info.rcWork.right - info.rcWork.left);
                    limits.ptMinTrackSize.y =
                        (590 * dpi / 96).min(info.rcWork.bottom - info.rcWork.top);
                }
            }
            _ => {}
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_roles_preserve_composition_and_only_manager_has_taskbar_buttons() {
        let (m, ex) = styles(
            WS_POPUP | WS_VISIBLE,
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            false,
        );
        assert_eq!(m & WS_POPUP, 0);
        assert_eq!(m & WS_OVERLAPPEDWINDOW, WS_OVERLAPPEDWINDOW);
        assert_ne!(m & WS_VISIBLE, 0);
        assert_eq!(ex & WS_EX_TOOLWINDOW, 0);
        assert_ne!(ex & WS_EX_APPWINDOW, 0);
        let (p, tool) = styles(m, ex, true);
        assert_eq!(p & (WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_POPUP), 0);
        assert_eq!(p & (WS_THICKFRAME | WS_CAPTION), WS_THICKFRAME | WS_CAPTION);
        assert_ne!(tool & WS_EX_TOOLWINDOW, 0);
        assert_ne!(tool & WS_EX_NOREDIRECTIONBITMAP, 0);
        assert_eq!(styles(p, tool, false), (m, ex));
    }
}
