//! 在测试进程内加载 RC 模板。只更新隐藏对话框的子控件，不进入交互模式。
use super::*;
use serde_json::json;
use windows_sys::Win32::UI::Controls::PBM_GETPOS;

fn hidden(id: u16) -> OwnedWindow {
    // 测试二进制没有链接窗口资源。按资源头查找本次构建的 RT_DIALOG 模板。
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/app.lib"));
    let word = |off: usize| u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
    let mut offset = 0;
    let template = loop {
        let (len, header) = (word(offset), word(offset + 4));
        assert!(header >= 16);
        if word(offset + 8) == 0x0005ffff && word(offset + 12) == (usize::from(id) << 16) | 0xffff {
            break &bytes[offset + header..offset + header + len];
        }
        offset += (len + header).next_multiple_of(4);
    };
    // DIALOGEX 在偏移 12 处存放样式，先检查父窗口绝不会自行显示。
    assert_eq!(&template[..4], &[1, 0, 255, 255]);
    let style = u32::from_le_bytes(template[12..16].try_into().unwrap());
    assert_eq!(style & WS_VISIBLE, 0);
    let mut aligned = vec![0u32; template.len().div_ceil(4)];
    unsafe {
        std::ptr::copy_nonoverlapping(
            template.as_ptr(),
            aligned.as_mut_ptr().cast(),
            template.len(),
        );
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        assert_ne!(InitCommonControlsEx(&icc), 0);
        let hwnd = CreateDialogIndirectParamW(
            GetModuleHandleW(std::ptr::null()),
            aligned.as_ptr().cast(),
            null_mut(),
            Some(dialog),
            0,
        );
        assert!(!hwnd.is_null());
        let window = OwnedWindow(hwnd);
        assert_eq!(IsWindowVisible(hwnd), 0);
        window
    }
}
fn text(hwnd: HWND, id: i32) -> String {
    let mut buf = [0; 128];
    let n = unsafe { GetDlgItemTextW(hwnd, id, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16(&buf[..n as usize]).unwrap()
}
fn bar(hwnd: HWND) -> isize {
    unsafe { SendDlgItemMessageW(hwnd, 813, PBM_GETPOS, 0, 0) }
}
fn enabled_style(hwnd: HWND, id: i32) -> bool {
    unsafe { GetWindowLongW(GetDlgItem(hwnd, id), GWL_STYLE) as u32 & WS_VISIBLE != 0 }
}

#[test]
fn progress_updates_hidden_native_controls() {
    let view = hidden(REPORT);
    let hwnd = view.0;
    let args = json!({"title":"拷贝","percentage":12.5,"text":"1/8"});
    render(
        hwnd,
        &View::parse(REPORT, args.as_object().unwrap(), 0).unwrap(),
    );
    assert_eq!(text(hwnd, 811), "拷贝");
    assert_eq!(text(hwnd, 812), "1/8");
    assert_eq!(text(hwnd, 814), "12.5%");
    assert_eq!(bar(hwnd), 125);
    let args = json!({"percentage":100,"text":"完成"});
    render(
        hwnd,
        &View::parse(REPORT, args.as_object().unwrap(), 0).unwrap(),
    );
    assert_eq!(bar(hwnd), 1000);
    assert_eq!(text(hwnd, 812), "完成");
    assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
    drop(view);
    assert_eq!(unsafe { IsWindow(hwnd) }, 0);
}
#[test]
fn wait_dialog_refreshes_buttons_and_receives_its_own_command() {
    let window = hidden(WAIT);
    let hwnd = window.0;
    let args = json!({"prompt":"请确认数据","operations":"退回|back\n继续|continue","btntext":"","progress":"2/5"});
    let view = View::parse(WAIT, args.as_object().unwrap(), 0).unwrap();
    render(hwnd, &view);
    assert_eq!(text(hwnd, 811), "请确认数据");
    assert_eq!(text(hwnd, FIRST_BUTTON + 1), "继续");
    assert_eq!(bar(hwnd), 400);
    assert!(enabled_style(hwnd, 813));
    assert!(!enabled_style(hwnd, IDOK));
    unsafe {
        SendMessageW(
            hwnd,
            WM_COMMAND,
            (FIRST_BUTTON + 1) as usize,
            GetDlgItem(hwnd, FIRST_BUTTON + 1) as isize,
        );
    }
    let clicked = CLICK.take();
    assert_eq!(clicked, FIRST_BUTTON + 1);
    assert_eq!(
        view.buttons[(clicked - FIRST_BUTTON) as usize].1,
        "continue"
    );
    render(hwnd, &View::parse(WAIT, &Values::new(), 0).unwrap());
    assert_eq!(text(hwnd, IDOK), "完成");
    assert!(enabled_style(hwnd, IDOK));
    assert!(!enabled_style(hwnd, FIRST_BUTTON + 1));
    assert!(!enabled_style(hwnd, 813));
    assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
}
