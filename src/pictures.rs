//! Windows 图片宿主。屏幕与剪贴板仅在对应的动作显式请求时读取。
use crate::desktop::{Target, wide};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use quicker_engine::{
    Error, Result, Value, Values,
    images::{decode_rgba, image_data, rgba_data_url},
};
use serde_json::json;
use std::{
    ptr::{null, null_mut},
    sync::{Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    Storage::Xps::PrintWindow,
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

struct Params<'a>(&'a Values);
impl Params<'_> {
    fn s<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.0.get(key).and_then(Value::as_str).unwrap_or(default)
    }
    fn n(&self, key: &str, default: f64) -> Result<f64> {
        let Some(v) = self.0.get(key) else {
            return Ok(default);
        };
        v.as_f64()
            .or_else(|| v.as_str()?.trim().parse().ok())
            .filter(|n| n.is_finite())
            .ok_or_else(|| Error::step(format!("{key} 需要数字")))
    }
    fn i(&self, key: &str, default: i32) -> Result<i32> {
        let n = self.n(key, default.into())?;
        if n != n as i32 as f64 {
            return Err(Error::step(format!("{key} 需要整数")));
        }
        Ok(n as i32)
    }
    fn flag(&self, key: &str, default: bool) -> Result<bool> {
        match self.0.get(key) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(v)
                if v == 1
                    || v == "1"
                    || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")) =>
            {
                Ok(true)
            }
            Some(v)
                if v == 0
                    || v == "0"
                    || v == ""
                    || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("false")) =>
            {
                Ok(false)
            }
            _ => Err(Error::step(format!("{key} 需要布尔值"))),
        }
    }
}

fn size(w: i32, h: i32) -> Result<usize> {
    if w <= 0 || h <= 0 || w > 16384 || h > 16384 || w * h > 16_777_216 {
        return Err(Error::new("LIMIT", "图片区域无效或超过像素限制"));
    }
    Ok((w * h * 4) as usize)
}
fn dimensions(r: RECT) -> Result<(i32, i32)> {
    let (w, h) = (
        r.right.saturating_sub(r.left),
        r.bottom.saturating_sub(r.top),
    );
    size(w, h)?;
    Ok((w, h))
}
fn coords(input: &str) -> Result<Vec<i32>> {
    if input.len() > 100 {
        return Err(Error::step("坐标过长"));
    }
    input
        .split(',')
        .map(|n| {
            n.trim()
                .parse::<i32>()
                .map_err(|_| Error::step("坐标需要以逗号分隔的整数"))
        })
        .collect()
}
fn area(input: &str, inclusive: bool) -> Result<RECT> {
    let [left, top, right, bottom] = coords(input)?[..] else {
        return Err(Error::step("区域应为 left,top,right,bottom"));
    };
    let adj = |n: i32| {
        n.checked_add(inclusive.into())
            .ok_or_else(|| Error::step("坐标溢出"))
    };
    let r = RECT {
        left,
        top,
        right: adj(right)?,
        bottom: adj(bottom)?,
    };
    dimensions(r)?;
    Ok(r)
}
fn label(r: RECT) -> String {
    format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)
}

struct Bitmap {
    w: i32,
    h: i32,
    rgba: Vec<u8>,
}
impl Bitmap {
    fn from_data(input: &str) -> Result<Self> {
        let (w, h, rgba) = decode_rgba(input)?;
        Ok(Self {
            w: w as i32,
            h: h as i32,
            rgba,
        })
    }
    fn url(self) -> Result<String> {
        rgba_data_url(self.w as u32, self.h as u32, self.rgba)
    }
    fn pixel(&self, x: i32, y: i32) -> &[u8] {
        let start = ((y * self.w + x) * 4) as usize;
        &self.rgba[start..start + 4]
    }
    fn dib(&self) -> Vec<u8> {
        // CF_DIB 使用自底向上的 BGRA8。另写入 PNG 以保留透明度。
        let mut dib = Vec::with_capacity(self.rgba.len() + 40);
        for value in [
            40,
            self.w,
            self.h,
            0x00200001,
            0,
            self.rgba.len() as i32,
            0,
            0,
            0,
            0,
        ] {
            dib.extend_from_slice(&value.to_le_bytes());
        }
        for row in self.rgba.chunks_exact(self.w as usize * 4).rev() {
            for c in row.chunks_exact(4) {
                dib.extend_from_slice(&[c[2], c[1], c[0], c[3]]);
            }
        }
        dib
    }
}

fn dib_to_bmp(dib: &[u8]) -> Result<Vec<u8>> {
    let invalid = || Error::step("无法解析剪贴板位图");
    if dib.len() < 40 || dib.len() > 68 * 1024 * 1024 {
        return Err(invalid());
    }
    let field = |i: usize| u32::from_le_bytes(dib[i..i + 4].try_into().unwrap());
    let header = field(0);
    let depth = field(12) >> 16;
    let colors = match field(32) {
        0 if depth <= 8 => 1 << depth,
        n => n,
    };
    let masks = if header == 40 && field(16) == 3 {
        12
    } else {
        0
    };
    if !matches!(header, 40 | 52 | 56 | 108 | 124) || colors > 65536 {
        return Err(invalid());
    }
    let offset = header + masks + 4 * colors;
    if offset as usize >= dib.len() {
        return Err(invalid());
    }
    let mut bytes = b"BM".to_vec();
    for n in [dib.len() as u32 + 14, 0, offset + 14] {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    bytes.extend_from_slice(dib);
    Ok(bytes)
}

const DIB: u32 = 8;
struct Clipboard(HWND);
impl Clipboard {
    fn open() -> Result<Self> {
        // 非空的所有者窗口让 EmptyClipboard 后的延迟格式协商有明确归属。
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null(),
            );
            if hwnd.is_null() {
                return Err(Error::step("无法创建剪贴板窗口"));
            }
            for _ in 0..10 {
                if OpenClipboard(hwnd) != 0 {
                    return Ok(Self(hwnd));
                }
                thread::sleep(Duration::from_millis(10));
            }
            DestroyWindow(hwnd);
            Err(Error::step("剪贴板正在使用"))
        }
    }
    fn png_format() -> u32 {
        unsafe { RegisterClipboardFormatW(wide("PNG").as_ptr()) }
    }
    fn bytes(&self, format: u32) -> Result<Vec<u8>> {
        unsafe {
            let handle = GetClipboardData(format);
            if handle.is_null() {
                return Err(Error::step("剪贴板没有图片"));
            }
            let len = GlobalSize(handle);
            if len == 0 || len > 68 * 1024 * 1024 {
                return Err(Error::new("LIMIT", "剪贴板图片过大或为空"));
            }
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                return Err(Error::step("无法读取剪贴板图片"));
            }
            // SAFETY: 全局内存保持锁定直到复制完成，读取长度来自 GlobalSize。
            let bytes = std::slice::from_raw_parts(ptr as *const u8, len).to_vec();
            GlobalUnlock(handle);
            Ok(bytes)
        }
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
            DestroyWindow(self.0);
        }
    }
}

struct Transfer(HGLOBAL);
impl Transfer {
    fn new(bytes: &[u8]) -> Result<Self> {
        unsafe {
            let buffer = Self(GlobalAlloc(GMEM_MOVEABLE, bytes.len()));
            if !buffer.0.is_null() {
                let p = GlobalLock(buffer.0);
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast(), bytes.len());
                    GlobalUnlock(buffer.0);
                    return Ok(buffer);
                }
            }
            Err(Error::step("无法分配剪贴板内存"))
        }
    }
    fn publish(mut self, format: u32) -> Result<()> {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return Err(Error::step("剪贴板图片写入失败"));
        }
        self.0 = null_mut(); // 成功后句柄归剪贴板。
        Ok(())
    }
}
impl Drop for Transfer {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}

fn clipboard_image() -> Result<String> {
    let clipboard = Clipboard::open()?;
    let png = Clipboard::png_format();
    if png != 0
        && let Ok(bytes) = clipboard.bytes(png)
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && let Ok(url) = image_data(&bytes)
    {
        return Ok(url);
    }
    let bytes = clipboard.bytes(DIB)?;
    drop(clipboard);
    // 无压缩的 DIB 可能超过文件读取限制，先验证布局，再将 RGB 转换到内存图片。
    let bmp = dib_to_bmp(&bytes)?;
    if bmp.len() <= 16 * 1024 * 1024 {
        return image_data(&bmp);
    }
    let value = |i: usize| i32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let (w, h) = (value(4), value(8).saturating_abs());
    let len = size(w, h)?;
    let offset = u32::from_le_bytes(bmp[10..14].try_into().unwrap()) as usize;
    if value(12) != 0x00200001 || value(16) != 0 || offset + len > bmp.len() {
        return Err(Error::step("暂不支持该剪贴板位图格式"));
    }
    let mut image = Vec::with_capacity(len);
    for y in 0..h {
        let row = if value(8) > 0 { h - 1 - y } else { y };
        let start = offset + (row * w * 4) as usize;
        for c in bmp[start..start + w as usize * 4].chunks_exact(4) {
            image.extend_from_slice(&[c[2], c[1], c[0], 255]);
        }
    }
    rgba_data_url(w as u32, h as u32, image)
}
fn write_image(input: &str, fast: bool) -> Result<()> {
    let image = Bitmap::from_data(input)?;
    let dib = Transfer::new(&image.dib())?;
    let png = if fast {
        None
    } else {
        let url = image.url()?;
        let data = STANDARD
            .decode(url.split_once(',').unwrap().1)
            .map_err(|_| Error::step("PNG 编码失败"))?;
        Some(Transfer::new(&data)?)
    };
    let _guard = Clipboard::open()?;
    if unsafe { EmptyClipboard() } == 0 {
        return Err(Error::step("剪贴板不可写"));
    }
    dib.publish(DIB)?;
    if let Some(png) = png {
        png.publish(Clipboard::png_format())?;
    }
    Ok(())
}

fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
    len: usize,
}
impl Surface {
    fn new(w: i32, h: i32) -> Result<Self> {
        let len = size(w, h)?;
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(Error::step("创建内存画布失败"));
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(
                dc,
                &bitmap_info(w, h),
                DIB_RGB_COLORS,
                &mut bits,
                null_mut(),
                0,
            );
            let old = if bitmap.is_null() {
                null_mut()
            } else {
                SelectObject(dc, bitmap)
            };
            if bits.is_null() || old.is_null() {
                DeleteDC(dc);
                DeleteObject(bitmap);
                return Err(Error::step("创建图片位图失败"));
            }
            // 初始化全部像素，避免透出未绘制的区域。
            std::ptr::write_bytes(bits, 0, len);
            Ok(Self {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
                w,
                h,
                len,
            })
        }
    }
    fn pixels(&mut self) -> &mut [u8] {
        unsafe {
            GdiFlush();
            // SAFETY: DIB 固定为顶端向下的 32 位布局，无额外行填充，由 Surface 独占。
            std::slice::from_raw_parts_mut(self.bits, self.len)
        }
    }
    fn into_bitmap(mut self) -> Bitmap {
        let mut rgba = self.pixels().to_vec();
        for c in rgba.chunks_exact_mut(4) {
            c.swap(0, 2);
            c[3] = 255;
        }
        Bitmap {
            w: self.w,
            h: self.h,
            rgba,
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn screen(all: bool) -> RECT {
    unsafe {
        if !all {
            return RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            };
        }
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left,
            top,
            right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}
fn window_rect(hwnd: HWND) -> Result<RECT> {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
        return Err(Error::step("目标窗口不存在"));
    }
    Ok(r)
}

fn capture(p: &Params, target: &Target, mode: &str, rect: &str) -> Result<(Bitmap, RECT)> {
    let mut background = null_mut();
    let r = match mode {
        "AllScreens" | "full_screen" => screen(true),
        "MainScreen" | "primary_screen" => screen(false),
        "Rect" | "fixed_area" => area(rect, false)?,
        "select" if !rect.is_empty() => area(rect, p.flag("includerightbottomborder", true)?)?,
        "select" => select_area()?,
        "CurrentWindow" | "window" | "windowBackground" | "Window" => {
            let id = p.n("windowhandle", 0.)?;
            let hwnd = if id == 0. {
                let handle = target.hwnd as HWND;
                if !target.owns(handle) {
                    return Err(Error::step("原窗口已关闭"));
                }
                handle
            } else {
                if id != id as u32 as f64 {
                    return Err(Error::step("窗口句柄无效"));
                }
                id as usize as HWND
            };
            if matches!(mode, "windowBackground" | "Window") {
                background = hwnd;
            }
            window_rect(hwnd)?
        }
        _ => return Err(Error::step("不支持该截图范围")),
    };
    let (w, h) = dimensions(r)?;
    let mut surface = Surface::new(w, h)?;
    let hidden = !background.is_null() && unsafe { IsWindowVisible(background) == 0 };
    if hidden {
        // 只标记保留的 alpha 字节，不改变未覆盖区域的 RGB。
        for pixel in surface.pixels().chunks_exact_mut(4) {
            pixel[3] = 0x7b;
        }
    }
    let ok = unsafe {
        if background.is_null() {
            let dc = GetDC(null_mut());
            if dc.is_null() {
                return Err(Error::step("无法获取屏幕设备"));
            }
            let done = BitBlt(
                surface.dc,
                0,
                0,
                w,
                h,
                dc,
                r.left,
                r.top,
                SRCCOPY | CAPTUREBLT,
            );
            ReleaseDC(null_mut(), dc);
            done
        } else if hidden {
            // PrintWindow 对隐藏窗口可能未绘制就返回成功。显式请求离屏打印，
            // 不带 PRF_CHECKVISIBLE，也不显示、激活窗口或退回到桌面截图。
            let flags = PRF_CLIENT | PRF_NONCLIENT | PRF_CHILDREN | PRF_ERASEBKGND;
            i32::from(
                SendMessageTimeoutW(
                    background,
                    WM_PRINT,
                    surface.dc as usize,
                    flags as isize,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                    1500,
                    null_mut(),
                ) != 0,
            )
        } else {
            PrintWindow(background, surface.dc, 2)
        }
    };
    if ok == 0 {
        return Err(Error::step("截图失败"));
    }
    if hidden
        && surface
            .pixels()
            .chunks_exact(4)
            .all(|c| c == [0, 0, 0, 0x7b])
    {
        return Err(Error::step("隐藏窗口未提供可用的离屏图像"));
    }
    Ok((surface.into_bitmap(), r))
}

fn text_picture(p: &Params, content: &str) -> Result<Bitmap> {
    let text = wide(content);
    let font_size = p.n("fontsize", 16.)?;
    let max_width = p.i("maxtextwidth", 0)?;
    if text.len() < 2
        || text.len() > 32768
        || !(1.0..=512.0).contains(&font_size)
        || !(0..=16384).contains(&max_width)
    {
        return Err(Error::step("文本或贴图尺寸无效"));
    }
    let dark = p.s("theme", "auto") == "dark";
    let flags = DT_NOPREFIX | if max_width > 0 { DT_WORDBREAK } else { 0 };
    let dc = Surface::new(1, 1)?;
    let mut rect = RECT {
        right: max_width,
        ..Default::default()
    };
    unsafe {
        let font = CreateFontW(
            -(font_size.round() as i32),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            wide(p.s("fontname", "Microsoft YaHei UI")).as_ptr(),
        );
        if font.is_null() {
            return Err(Error::step("无法创建字体"));
        }
        let old = SelectObject(dc.dc, font);
        let height = DrawTextW(dc.dc, text.as_ptr(), -1, &mut rect, flags | DT_CALCRECT);
        SelectObject(dc.dc, old);
        if height == 0 {
            DeleteObject(font);
            return Err(Error::step("无法测量文本"));
        }
        rect.left = 10;
        rect.top = 10;
        rect.right = rect.right.saturating_add(10);
        rect.bottom = rect.bottom.saturating_add(10);
        let surface = Surface::new(
            rect.right.saturating_add(10),
            rect.bottom.saturating_add(10),
        );
        if let Ok(canvas) = &surface {
            let old = SelectObject(canvas.dc, font);
            let brush = GetStockObject(if dark { BLACK_BRUSH } else { WHITE_BRUSH });
            FillRect(
                canvas.dc,
                &RECT {
                    right: canvas.w,
                    bottom: canvas.h,
                    ..Default::default()
                },
                brush,
            );
            SetTextColor(canvas.dc, if dark { 0xffffff } else { 0 });
            SetBkMode(canvas.dc, TRANSPARENT as i32);
            DrawTextW(canvas.dc, text.as_ptr(), -1, &mut rect, flags);
            SelectObject(canvas.dc, old);
        }
        DeleteObject(font);
        Ok(surface?.into_bitmap())
    }
}

thread_local! {
    // 每个窗口使用独立的消息线程，窗口过程只保留可复制的状态。
    static SELECTING: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
    static POINT_ONLY: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
    static START: std::cell::Cell<Option<POINT>> = const {std::cell::Cell::new(None)};
    static CHOSEN: std::cell::Cell<Option<RECT>> = const {std::cell::Cell::new(None)};
    static FINAL_POSITION: std::cell::Cell<Option<RECT>> = const {std::cell::Cell::new(None)};
    static CLOSE_ON_BLUR: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p);
    }
    p
}
fn ordered(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    }
}
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let choosing = SELECTING.get();
        match msg {
            WM_DESTROY => {
                FINAL_POSITION.set(window_rect(hwnd).ok());
                PostQuitMessage(0);
            }
            WM_TIMER | WM_RBUTTONUP | WM_LBUTTONDBLCLK => {
                DestroyWindow(hwnd);
            }
            WM_KEYDOWN if w == VK_ESCAPE as usize => {
                DestroyWindow(hwnd);
            }
            WM_KILLFOCUS if choosing || CLOSE_ON_BLUR.get() => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            WM_LBUTTONDOWN if choosing => {
                START.set(Some(cursor()));
                SetCapture(hwnd);
            }
            WM_LBUTTONDOWN => {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, l);
            }
            WM_MOUSEMOVE if choosing && !POINT_ONLY.get() => {
                if let Some(start) = START.get() {
                    let r = ordered(start, cursor());
                    let outer = screen(true);
                    let full =
                        CreateRectRgn(0, 0, outer.right - outer.left, outer.bottom - outer.top);
                    let inner = CreateRectRgn(
                        r.left - outer.left,
                        r.top - outer.top,
                        r.right - outer.left,
                        r.bottom - outer.top,
                    );
                    CombineRgn(full, full, inner, RGN_DIFF);
                    DeleteObject(inner);
                    if SetWindowRgn(hwnd, full, 1) == 0 {
                        DeleteObject(full);
                    }
                }
            }
            WM_LBUTTONUP if choosing => {
                if let Some(start) = START.take() {
                    let r = ordered(start, if POINT_ONLY.get() { start } else { cursor() });
                    if POINT_ONLY.get() || (r.left != r.right && r.top != r.bottom) {
                        CHOSEN.set(Some(r));
                    }
                    ReleaseCapture();
                    DestroyWindow(hwnd);
                }
            }
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
        0
    }
}

fn create_window(r: RECT, flags: u32, selecting: bool) -> Result<HWND> {
    static CLASS: OnceLock<u16> = OnceLock::new();
    let class = wide("QuickerRS_Image_Window");
    SELECTING.set(selecting);
    unsafe {
        let instance = GetModuleHandleW(null());
        if *CLASS.get_or_init(|| {
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(window_proc),
                style: CS_DBLCLKS,
                lpszClassName: class.as_ptr(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: GetStockObject(BLACK_BRUSH),
                ..Default::default()
            })
        }) == 0
        {
            return Err(Error::step("图片窗口注册失败"));
        }
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | flags,
            class.as_ptr(),
            wide("Quicker RS · 图片").as_ptr(),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(Error::step("创建图片窗口失败"));
        }
        Ok(hwnd)
    }
}

fn pump(hwnd: HWND) {
    unsafe {
        let mut msg = MSG::default();
        while IsWindow(hwnd) != 0 && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
    }
}
fn select_area() -> Result<RECT> {
    pick(false)
}
pub(crate) fn pick(point: bool) -> Result<RECT> {
    thread::Builder::new()
        .name("截图选区".into())
        .spawn(move || {
            POINT_ONLY.set(point);
            let hwnd = create_window(screen(true), WS_EX_TOOLWINDOW | WS_EX_TOPMOST, true)?;
            unsafe {
                if SetLayeredWindowAttributes(hwnd, 0, 90, LWA_ALPHA) == 0
                    || SetTimer(hwnd, 1, 120_000, None) == 0
                {
                    DestroyWindow(hwnd);
                    return Err(Error::step("无法开始选区"));
                }
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            }
            pump(hwnd);
            CHOSEN.take().ok_or_else(|| Error::step("已取消截图"))
        })
        .map_err(|_| Error::step("无法启动选区线程"))?
        .join()
        .map_err(|_| Error::step("选区线程意外退出"))?
}

struct OpenImage {
    key: String,
    hwnd: isize,
}
static WINDOWS: Mutex<Vec<OpenImage>> = Mutex::new(Vec::new());
fn existing(p: &Params) -> Result<Values> {
    let windows = WINDOWS
        .lock()
        .map_err(|_| Error::step("无法查询图片窗口"))?;
    let key = p.s("autoclosekey", "");
    let mut out = Values::new();
    out.insert(
        "windowIdList".into(),
        windows
            .iter()
            .map(|w| w.key.clone())
            .collect::<Vec<_>>()
            .into(),
    );
    out.insert("isExists".into(), false.into());
    out.insert("hwnd".into(), 0.into());
    out.insert("finalPosition".into(), "".into());
    if let Some(w) = windows.iter().find(|w| w.key == key) {
        let hwnd = w.hwnd as HWND;
        if let Ok(r) = window_rect(hwnd) {
            out.insert("isExists".into(), true.into());
            out.insert("hwnd".into(), w.hwnd.into());
            out.insert("finalPosition".into(), label(r).into());
            if p.s("source", "") == "closeWindow" {
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
            }
        }
    }
    Ok(out)
}
struct Display {
    rect: RECT,
    key: String,
    opacity: u8,
    timeout: u32,
    flags: u32,
    blur: bool,
    wait: bool,
}
fn layout(p: &Params, img: &Bitmap, pin: bool) -> Result<RECT> {
    let scale = if pin { 1. } else { p.n("scale", 1.)? };
    let mut pos = cursor();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(MonitorFromPoint(pos, MONITOR_DEFAULTTONEAREST), &mut info) } == 0 {
        return Err(Error::step("无法读取显示器工作区"));
    }
    let r = info.rcWork;
    let (aw, ah) = (r.right - r.left, r.bottom - r.top);
    let scale = if scale == -1. {
        1f64.min(aw as f64 / img.w as f64)
            .min(ah as f64 / img.h as f64)
    } else {
        scale
    };
    let (mut w, mut h) = (
        (img.w as f64 * scale).round() as i32,
        (img.h as f64 * scale).round() as i32,
    );
    size(w, h)?;
    let place = if pin {
        p.s("screenplacement", "manual")
    } else {
        p.s("winlocation", "Auto")
    }
    .to_ascii_lowercase();
    match place.as_str() {
        "manual" => {
            let points = coords(if pin {
                p.s("rect", "0,0")
            } else {
                p.s("winposition", "")
            })?;
            if !matches!(points.len(), 2 | 4) {
                return Err(Error::step("图片坐标需要 2 或 4 个整数"));
            }
            pos.x = points[0];
            pos.y = points[1];
            if !pin && points.len() == 4 {
                w = points[2].saturating_sub(pos.x);
                h = points[3].saturating_sub(pos.y);
                size(w, h)?;
            }
        }
        "cursor" | "original" | "originalposition" => {}
        "auto" | "center" | "centerscreen" | "topleft" | "topcenter" | "topright"
        | "leftcenter" | "rightcenter" | "bottomleft" | "bottomcenter" | "bottomright" => {
            pos.x = r.left
                + if place.contains("left") {
                    0
                } else if place.contains("right") {
                    aw - w
                } else {
                    (aw - w) / 2
                };
            pos.y = r.top
                + if place.contains("top") {
                    0
                } else if place.contains("bottom") {
                    ah - h
                } else {
                    (ah - h) / 2
                };
        }
        _ => return Err(Error::step("未知的图片位置")),
    }
    Ok(RECT {
        left: pos.x,
        top: pos.y,
        right: pos
            .x
            .checked_add(w)
            .ok_or_else(|| Error::step("坐标溢出"))?,
        bottom: pos
            .y
            .checked_add(h)
            .ok_or_else(|| Error::step("坐标溢出"))?,
    })
}
fn paint(hwnd: HWND, img: &Bitmap, display: &Display) -> Result<()> {
    let r = display.rect;
    let (w, h) = dimensions(r)?;
    let mut surface = Surface::new(w, h)?;
    for (n, px) in surface.pixels().chunks_exact_mut(4).enumerate() {
        let x = n as i32 % w;
        let y = n as i32 / w;
        let c = img.pixel(x * img.w / w, y * img.h / h);
        let alpha = |i: usize| ((c[i] as u16 * c[3] as u16 + 127) / 255) as u8;
        px.copy_from_slice(&[alpha(2), alpha(1), alpha(0), c[3]]);
    }
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: display.opacity,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let ok = unsafe {
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &POINT {
                x: r.left,
                y: r.top,
            },
            &SIZE { cx: w, cy: h },
            surface.dc,
            &POINT::default(),
            0,
            &blend,
            ULW_ALPHA,
        )
    };
    if ok == 0 {
        return Err(Error::step("无法绘制图片"));
    }
    Ok(())
}
fn show(img: Bitmap, cfg: Display, ready: &mpsc::Sender<Result<(isize, RECT)>>) -> Result<RECT> {
    CLOSE_ON_BLUR.set(cfg.blur);
    let hwnd = create_window(cfg.rect, cfg.flags, false)?;
    let start = (|| {
        paint(hwnd, &img, &cfg)?;
        if cfg.timeout > 0 && unsafe { SetTimer(hwnd, 1, cfg.timeout, None) } == 0 {
            return Err(Error::step("无法设置关闭计时器"));
        }
        let mut windows = WINDOWS
            .lock()
            .map_err(|_| Error::step("无法登记图片窗口"))?;
        if windows.len() >= 32 {
            return Err(Error::new("LIMIT", "同时显示的图片窗口超过 32 个"));
        }
        if !cfg.key.is_empty()
            && let Some(prev) = windows.iter().find(|w| w.key == cfg.key)
        {
            unsafe {
                PostMessageW(prev.hwnd as HWND, WM_CLOSE, 0, 0);
            }
        }
        let key = if cfg.key.is_empty() {
            (hwnd as isize).to_string()
        } else {
            cfg.key.clone()
        };
        windows.push(OpenImage {
            key,
            hwnd: hwnd as isize,
        });
        Ok(())
    })();
    if let Err(e) = start {
        unsafe {
            DestroyWindow(hwnd);
        }
        return Err(e);
    }
    drop(img);
    unsafe {
        ShowWindow(
            hwnd,
            if cfg.flags & WS_EX_NOACTIVATE != 0 {
                SW_SHOWNOACTIVATE
            } else {
                SW_SHOW
            },
        );
    }
    let _ = ready.send(Ok((hwnd as isize, cfg.rect)));
    pump(hwnd);
    if let Ok(mut windows) = WINDOWS.lock() {
        windows.retain(|w| w.hwnd != hwnd as isize);
    }
    Ok(FINAL_POSITION.take().unwrap_or(cfg.rect))
}
fn display(img: Bitmap, cfg: Display) -> Result<(isize, RECT)> {
    let wait = cfg.wait;
    let (tx, rx) = mpsc::channel();
    let thread = thread::Builder::new()
        .name("图片窗口".into())
        .spawn(move || {
            let result = show(img, cfg, &tx);
            if let Err(e) = &result {
                let _ = tx.send(Err(e.clone()));
            }
            result
        })
        .map_err(|_| Error::step("无法启动图片窗口"))?;
    let (hwnd, mut rect) = rx.recv().map_err(|_| Error::step("窗口线程意外退出"))??;
    if wait {
        rect = thread.join().map_err(|_| Error::step("窗口线程异常"))??;
    }
    Ok((hwnd, rect))
}

fn show_step(p: &Params, pin: bool) -> Result<Values> {
    let source = if pin {
        p.s("mode", "variable")
    } else {
        p.s("source", "var")
    };
    let image = match source {
        "getState" | "closeWindow" | "getImageWindows" if !pin => return existing(p),
        "clipboard" => Bitmap::from_data(&clipboard_image()?)?,
        "variable" if !p.s("content", "").is_empty() => {
            let s = p.s("content", "");
            if s.starts_with("data:image/") {
                Bitmap::from_data(s)?
            } else if let Ok(img) = Bitmap::from_data(s) {
                img
            } else {
                text_picture(p, s)?
            }
        }
        "text" if pin => text_picture(p, p.s("text", ""))?,
        "variable" | "var" | "image" => Bitmap::from_data(p.s("imgvar", ""))?,
        "file" => {
            return Err(Error::new(
                "PERMISSION",
                "请先使用已授权的文件读取步骤加载图片",
            ));
        }
        _ => return Err(Error::step("暂不支持该图片来源")),
    };
    let rect = layout(p, &image, pin)?;
    let timeout = p.n("autoclosetime", 0.)?;
    let opacity = p.n("opacity", 1.)?;
    if !(0.0..=86_400.).contains(&timeout)
        || !(0.0..=1.).contains(&opacity)
        || (opacity == 0. && timeout == 0.)
    {
        return Err(Error::step("关闭时间或透明度无效"));
    }
    if !p.s("closecallbackparam", "").is_empty() {
        return Err(Error::step("暂不支持关闭回调"));
    }
    let mut flags = if p.flag("showtaskbaricon", !pin)? {
        WS_EX_APPWINDOW
    } else {
        WS_EX_TOOLWINDOW
    };
    if p.flag("topmost", true)? {
        flags |= WS_EX_TOPMOST;
    }
    if p.flag("noactivate", pin)? {
        flags |= WS_EX_NOACTIVATE;
    }
    let cfg = Display {
        rect,
        key: p.s("autoclosekey", "").to_owned(),
        opacity: (opacity * 255.).round() as u8,
        timeout: if timeout == 0. {
            0
        } else {
            ((timeout * 1000.) as u32).max(1)
        },
        flags,
        blur: p.flag("closewhenlostfocus", false)?,
        wait: p.flag("waitclose", false)?,
    };
    let mut out = Values::new();
    if pin {
        out.insert(
            "img".into(),
            rgba_data_url(image.w as u32, image.h as u32, image.rgba.clone())?.into(),
        );
    }
    let (hwnd, position) = display(image, cfg)?;
    out.insert("hwnd".into(), hwnd.into());
    out.insert("finalPosition".into(), label(position).into());
    out.insert(
        "isExists".into(),
        (unsafe { IsWindow(hwnd as HWND) } != 0).into(),
    );
    Ok(out)
}

fn screenshot(p: &Params, target: &Target, pro: bool) -> Result<Values> {
    if pro
        && (p.s("operation", "capture") != "capture"
            || !p.s("toolbarscript", "").is_empty()
            || !p.s("savedirectory", "").is_empty())
    {
        return Err(Error::step(
            "截图 Pro 仅支持 capture，暂不支持自定义工具栏或文件保存",
        ));
    }
    if p.flag("enableuielementdetect", false)? || p.flag("autoadsorb", false)? {
        return Err(Error::step("暂不支持自动吸附窗口控件"));
    }
    let delay = p.i("delay", 0)?;
    if !(0..=30_000).contains(&delay) {
        return Err(Error::step("截图延时应为 0 到 30000 毫秒"));
    }
    let clip = p.flag("toclip", false)?;
    let pin = pro && p.flag("pinimage", false)?;
    let mode = if pro && !p.s("preselectarea", "").is_empty() {
        "fixed_area"
    } else if pro {
        "select"
    } else {
        p.s("type", "select")
    };
    let rect = if mode == "select" || pro {
        p.s("preselectarea", "")
    } else {
        p.s("area", "")
    };
    thread::sleep(Duration::from_millis(delay as u64));
    let (image, r) = capture(p, target, mode, rect)?;
    let url = image.url()?;
    if clip {
        write_image(&url, false)?;
    }
    if pin {
        display(
            Bitmap::from_data(&url)?,
            Display {
                rect: r,
                key: String::new(),
                opacity: 255,
                timeout: 0,
                flags: WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                blur: false,
                wait: false,
            },
        )?;
    }
    Ok(Values::from_iter([
        ("img".into(), url.into()),
        ("rect".into(), label(r).into()),
        ("savedPath".into(), "".into()),
        ("text".into(), "".into()),
    ]))
}

fn needle(p: &Params) -> Result<Bitmap> {
    match p.s("type", "locateByBitmapFile") {
        "locateByBitmapVar" => Bitmap::from_data(p.s("bmpvar", "")),
        "locateByColor" => {
            let text = p.s("color", "#FF0000").trim().trim_start_matches('#');
            let n = u32::from_str_radix(text, 16)
                .ok()
                .filter(|_| matches!(text.len(), 6 | 8))
                .ok_or_else(|| Error::step("颜色需为 #RRGGBB"))?;
            let [_, r, g, b] = n.to_be_bytes();
            Ok(Bitmap {
                w: 1,
                h: 1,
                rgba: vec![r, g, b, 255],
            })
        }
        "locateByBitmapFile" => Err(Error::new(
            "PERMISSION",
            "请用已授权文件读取步骤加载图片并选择位图变量",
        )),
        _ => Err(Error::step("找图支持图片变量或颜色，暂不支持 OCR")),
    }
}

fn find(p: &Params, image: &Bitmap, pattern: &Bitmap, origin: POINT) -> Result<Option<Values>> {
    let (w, h) = (pattern.w, pattern.h);
    if w > image.w || h > image.h {
        return Ok(None);
    }
    let mode = p.s("bitmapmatchmode", "colorTolerance");
    let by_similarity = match mode {
        "colorTolerance" => false,
        "similarity" => true,
        _ => return Err(Error::step("不支持该找图模式")),
    };
    let threshold = p.n("minsimilarity", 90.)?;
    let tolerance = p.i("bmpcolorerror", 10)?;
    let max = p.i("maxfindcount", 1)?;
    if !(0..=100).contains(&tolerance)
        || !(0.0..=100.0).contains(&threshold)
        || !(1..=10000).contains(&max)
    {
        return Err(Error::step("匹配阈值或数量无效"));
    }
    let (dx, dy) = match p.s("bmpposition", "Center") {
        "Center" => (w / 2, h / 2),
        "TopLeft" => (0, 0),
        "TopRight" => (w - 1, 0),
        "BottomLeft" => (0, h - 1),
        "BottomRight" => (w - 1, h - 1),
        _ => return Err(Error::step("未知的定位位置")),
    };
    let ox = origin.x as i64 + dx as i64 + p.i("x", 0)? as i64;
    let oy = origin.y as i64 + dy as i64 + p.i("y", 0)? as i64;
    let first = pattern.pixel(0, 0);
    let ignore = p.flag("ignorebgcolor", true)?
        && [(w - 1, 0), (0, h - 1), (w - 1, h - 1)]
            .iter()
            .all(|&(x, y)| pattern.pixel(x, y) == first)
        && pattern
            .rgba
            .chunks_exact(4)
            .any(|c| c != first && c[3] != 0);
    // 用非背景像素索引定位。限制总比较量，避免大片纯色或重复纹理长时间阻塞。
    let indices = pattern
        .rgba
        .chunks_exact(4)
        .enumerate()
        .filter(|(_, c)| c[3] != 0 && !(ignore && *c == first))
        .map(|(i, _)| i as i32)
        .collect::<Vec<_>>();
    if indices.is_empty() {
        return Err(Error::step("查找图片全透明"));
    }
    let total = indices.len() as f64 * 3. * 255.;
    let limit = total * (100. - threshold) / 100.;
    let mut remaining = 80_000_000u32;
    let mut points = vec![];
    let mut best = 0f64;
    'rows: for y in 0..=image.h - h {
        'columns: for x in 0..=image.w - w {
            let mut error = 0u64;
            for &index in &indices {
                if remaining == 0 {
                    return Err(Error::new("LIMIT", "找图比较次数过多，请缩小查找区域"));
                }
                remaining -= 1;
                let a = pattern.pixel(index % w, index / w);
                let b = image.pixel(x + index % w, y + index / w);
                for n in 0..3 {
                    let delta = a[n].abs_diff(b[n]);
                    if !by_similarity && delta as i32 > tolerance {
                        continue 'columns;
                    }
                    error += delta as u64;
                }
                if by_similarity && error as f64 > limit {
                    continue 'columns;
                }
            }
            best = best.max(100. - error as f64 * 100. / total);
            points.push(format!("{},{}", ox + x as i64, oy + y as i64));
            if points.len() >= max as usize {
                break 'rows;
            }
        }
    }
    if points.is_empty() {
        return Ok(None);
    }
    let output =
        json!({"firstPoint":points[0],"allPoints":points,"imgIndex":0,"bestSimilarity":best});
    Ok(Some(output.as_object().unwrap().clone()))
}
fn search(p: &Params, target: &Target) -> Result<Values> {
    let pattern = needle(p)?;
    let count = p.i("retrycount", 0)?;
    if !(0..=20).contains(&count) {
        return Err(Error::step("重试次数应为 0 到 20"));
    }
    let mode = p.s("bmptargettype", "MainScreen");
    let target_image = p.s("targetbitmap", "");
    if !target_image.is_empty()
        || p.0
            .get("targetbitmap")
            .is_some_and(|v| !v.is_null() && !v.is_string())
    {
        let image = Bitmap::from_data(target_image)?;
        if let Some(result) = find(p, &image, &pattern, POINT::default())? {
            return Ok(result);
        }
    } else {
        for i in 0..=count {
            if i != 0 {
                thread::sleep(Duration::from_millis(300));
            }
            let (image, r) = capture(p, target, mode, p.s("searchrect", ""))?;
            let origin = if matches!(mode, "CurrentWindow" | "Window")
                && p.flag("returnwindowrelativecoordinates", false)?
            {
                POINT::default()
            } else {
                POINT {
                    x: r.left,
                    y: r.top,
                }
            };
            if let Some(result) = find(p, &image, &pattern, origin)? {
                return Ok(result);
            }
        }
    }
    Err(Error::step("没有找到匹配的图片或颜色"))
}

pub(crate) fn execute(runner: &str, p: &Values, target: &Target) -> Result<Values> {
    let p = Params(p);
    match runner {
        "getclipboardimage" => {
            let start = Instant::now();
            let url = clipboard_image()?;
            Ok(Values::from_iter([
                ("output".into(), url.into()),
                (
                    "elapsedMs".into(),
                    (start.elapsed().as_millis() as u64).into(),
                ),
            ]))
        }
        "writeclipboard" => {
            let key = match p.s("type", "auto") {
                "auto" => "input",
                "image" => "imagevar",
                _ => return Err(Error::step("仅处理图片剪贴板")),
            };
            write_image(p.s(key, ""), p.flag("fastmode", false)?)?;
            Ok(Values::new())
        }
        "showimage" | "pinimage" => show_step(&p, runner == "pinimage"),
        "screencapture" | "screencapturepro" => {
            screenshot(&p, target, runner == "screencapturepro")
        }
        "searchbmp" => search(&p, target),
        _ => Err(Error::step("未知桌面图片步骤")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_search(params: Value) -> Result<Values> {
        assert!(params["targetbitmap"].is_string());
        execute("searchbmp", params.as_object().unwrap(), &Target::default())
    }
    #[test]
    fn synthetic_bitmap_colors_similarity_and_offsets() {
        let url = rgba_data_url(
            3,
            2,
            vec![
                0, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 255, 255, 0, 0, 255, 0, 0,
                255, 255,
            ],
        )
        .unwrap();
        let found = test_search(
            json!({"type":"locateByColor","color":"#FF0000","targetbitmap":url,
            "maxfindcount":2,"x":-2,"y":1}),
        )
        .unwrap();
        assert_eq!(found["allPoints"], json!(["-1,1", "-1,2"]));
        let sample = rgba_data_url(2, 1, vec![249, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let mut params = json!({"type":"locateByBitmapVar","bmpvar":sample,"targetbitmap":url,
            "bmpposition":"BottomRight","bmpcolorerror":0});
        assert!(test_search(params.clone()).is_err());
        params["bitmapmatchmode"] = "similarity".into();
        params["minsimilarity"] = 99.into();
        let hit = test_search(params).unwrap();
        assert_eq!(hit["firstPoint"], "2,1");
        assert!(hit["bestSimilarity"].as_f64().unwrap() > 99.);
    }
    #[test]
    fn selection_inclusive_coordinates_and_bounds() {
        assert_eq!(
            dimensions(area(" -4,-3, 0,0", true).unwrap()).unwrap(),
            (5, 4)
        );
        assert_eq!(dimensions(area("0,0,3,2", false).unwrap()).unwrap(), (3, 2));
        assert!(area("1,1,1,1", false).is_err());
        assert!(area("-2147483648,0,2147483647,1", false).is_err());
        let r = ordered(POINT { x: 35, y: 20 }, POINT { x: 10, y: 30 });
        assert_eq!(label(r), "10,20,35,30");
    }
    #[test]
    fn synthetic_dib_orientation_and_color_channels() {
        let image = Bitmap {
            w: 1,
            h: 2,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let bytes = dib_to_bmp(&image.dib()).unwrap();
        let url = image_data(&bytes).unwrap();
        let result = Bitmap::from_data(&url).unwrap();
        assert_eq!(result.rgba, image.rgba);
        assert!(dib_to_bmp(&[0; 16]).is_err());
        assert!(dib_to_bmp(&[0xff; 80]).is_err());
    }
    #[test]
    fn offscreen_gdi_canvas_and_text() {
        let mut surface = Surface::new(1, 1).unwrap();
        surface.pixels().copy_from_slice(&[30, 20, 10, 0]);
        assert_eq!(surface.into_bitmap().rgba, [10, 20, 30, 255]);
        let text = text_picture(&Params(&Values::new()), "Quicker RS\n测试").unwrap();
        assert!(text.h > 20 && text.w > 20);
        assert!(text.rgba.chunks_exact(4).any(|c| c[0] < 240));
    }
}
