//! 多步骤输入。先解析全部命令并验证粘贴源，再限制在动作原窗口内执行。
use super::*;
use quicker_engine::files;

const MAX_SCRIPT: usize = 64 * 1024;
const MAX_LINES: usize = 1024;
const MAX_EVENTS: usize = 32_768;
const MAX_PASTE: usize = 16 * 1024 * 1024;
fn limit() -> Error {
    Error::new("LIMIT", "输入脚本超出行数、事件数或数据量限制")
}
fn at(mut error: Error, line: usize) -> Error {
    error.message = format!("输入脚本第 {line} 行 · {}", error.message);
    error
}
fn lines(raw: &str) -> impl Iterator<Item = (usize, &str)> {
    raw.lines().enumerate().filter_map(|(i, line)| {
        let s = line.trim_start();
        (!s.is_empty() && !s.starts_with("//")).then_some((i + 1, s))
    })
}
pub(crate) fn needs_input_root(p: &Values) -> bool {
    let Some(raw) = get(p, "data").and_then(Value::as_str) else {
        return false;
    };
    raw.len() <= MAX_SCRIPT
        && lines(raw).any(|(_, s)| {
            s.split_once(':').is_some_and(|(op, _)| {
                matches!(
                    op.trim().to_ascii_lowercase().as_str(),
                    "pastefile" | "pasteimage"
                )
            })
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Key(u16),
    EnterPad,
    Mouse(&'static str),
    Unit(u16),
}
impl Button {
    fn id(self) -> String {
        match self {
            Self::Key(k) => k.to_string(),
            Self::EnterPad => "numpadenter".into(),
            Self::Mouse(s) => s.into(),
            Self::Unit(u) => format!("unicode:{u}"),
        }
    }
    fn modifier(self) -> bool {
        matches!(
            self,
            Self::Key(
                VK_CONTROL
                    | VK_LCONTROL
                    | VK_RCONTROL
                    | VK_SHIFT
                    | VK_LSHIFT
                    | VK_RSHIFT
                    | VK_MENU
                    | VK_LMENU
                    | VK_RMENU
                    | VK_LWIN
                    | VK_RWIN
            )
        )
    }
}

#[derive(Debug, PartialEq)]
#[cfg_attr(test, derive(Clone))]
enum Clipboard {
    Text(String),
    Files(Vec<String>),
    ImagePath(String),
    Image(String),
}
#[derive(Debug, PartialEq)]
#[cfg_attr(test, derive(Clone))]
enum Action {
    Down(Button),
    Up(Button),
    Wait(i32),
    Move { x: i32, y: i32, relative: bool },
    Wheel { horizontal: bool, delta: i32 },
    Paste(Clipboard),
}
trait Driver {
    fn check(&self) -> Result<()>;
    fn dimensions(&self) -> (i32, i32);
    fn layout(&self, c: char) -> Result<u16>;
    fn prepare(&self, paste: &mut Clipboard, budget: &mut usize) -> Result<()>;
    fn apply(&mut self, action: &Action) -> Result<()>;
    fn release(&mut self, button: Button) -> Result<()>;
}
fn keyboard(name: &str, driver: &impl Driver) -> Result<Button> {
    let raw = name.trim();
    let bad = || invalid("无效的键盘按键");
    let normalized = raw.to_ascii_lowercase();
    let vk = match normalized.as_str() {
        "lalt" => VK_LMENU,
        "ralt" => VK_RMENU,
        "pgup" => VK_PRIOR,
        "pgdn" => VK_NEXT,
        "prtsc" | "prtscn" => VK_SNAPSHOT,
        "pause" | "break" => VK_PAUSE,
        "apps" => VK_APPS,
        "ins" => VK_INSERT,
        "bs" | "bksp" => VK_BACK,
        "capslock" => VK_CAPITAL,
        "numpadenter" => return Ok(Button::EnterPad),
        "add" => VK_ADD,
        "subtract" => VK_SUBTRACT,
        "divide" => VK_DIVIDE,
        "multiply" => VK_MULTIPLY,
        s if s.starts_with("num") && s.len() == 4 && s.as_bytes()[3].is_ascii_digit() => {
            VK_NUMPAD0 + u16::from(s.as_bytes()[3] - b'0')
        }
        s if s.starts_with('#') && s.len() > 1 => {
            let n = &s[1..];
            if let Some(hex) = n.strip_prefix("0x") {
                u16::from_str_radix(hex, 16)
            } else {
                n.parse()
            }
            .map_err(|_| bad())?
        }
        s if s.starts_with('\\') && s.chars().count() == 2 => {
            driver.layout(raw.chars().nth(1).ok_or_else(bad)?)?
        }
        s if s.chars().count() == 1 => driver.layout(raw.chars().next().ok_or_else(bad)?)?,
        s if s.bytes().all(|c| c.is_ascii_digit()) || s.contains('+') => return Err(bad()),
        _ => key(raw).map_err(|_| bad())?,
    };
    if !(8..=254).contains(&vk) {
        return Err(bad());
    }
    Ok(Button::Key(vk))
}
fn mouse(s: &str) -> Result<Button> {
    let name = match s.trim().to_ascii_lowercase().as_str() {
        "left" | "l" => "left",
        "right" | "r" => "right",
        "middle" | "m" => "middle",
        "x1" => "x1",
        "x2" => "x2",
        _ => return Err(invalid("鼠标按钮应为 left、right、middle、x1 或 x2")),
    };
    Ok(Button::Mouse(name))
}
fn integer(raw: &str) -> Result<i32> {
    raw.trim().parse().map_err(|_| invalid("需要整数参数"))
}
fn coordinate(raw: &str, screen: i32, relative: bool) -> Result<i32> {
    if !relative && let Some(s) = raw.trim().strip_suffix('%') {
        let n = s
            .trim()
            .parse::<f64>()
            .map_err(|_| invalid("无效的屏幕百分比"))?;
        if !(0.0..=100.0).contains(&n) || screen <= 0 {
            return Err(invalid("屏幕百分比应为 0 至 100"));
        }
        return Ok(((screen as f64 * n / 100.) as i32).min(screen - 1));
    }
    integer(raw)
}
fn unescape(raw: &str) -> Result<String> {
    let mut chars = raw.chars();
    let mut data = Vec::<u16>::new();
    while let Some(c) = chars.next() {
        let decoded = if c != '\\' {
            c
        } else {
            match chars.next().ok_or_else(|| invalid("转义符后缺少字符"))? {
                't' => '\t',
                'r' => '\r',
                'n' => '\n',
                'a' => '\x07',
                'b' => '\x08',
                'f' => '\x0c',
                'v' => '\x0b',
                token @ ('x' | 'u') => {
                    let digits = if token == 'u' { 4 } else { 2 };
                    let mut number = 0u16;
                    for _ in 0..digits {
                        let next = chars
                            .next()
                            .and_then(|v| v.to_digit(16))
                            .ok_or_else(|| invalid("无效的十六进制转义"))?;
                        number = (number << 4) | next as u16;
                    }
                    data.push(number);
                    continue;
                }
                special if !special.is_alphanumeric() => special,
                _ => return Err(invalid("不支持的输入转义序列")),
            }
        };
        data.extend_from_slice(decoded.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16(&data).map_err(|_| invalid("无效的 UTF-16 转义"))
}

#[derive(Default)]
struct Plan {
    steps: Vec<(usize, Action)>,
    held: Vec<Button>,
    line: usize,
    delay: i32,
}
impl Plan {
    fn add(&mut self, op: Action) -> Result<()> {
        if self.steps.len() >= MAX_EVENTS {
            return Err(limit());
        }
        match op {
            Action::Down(k) => {
                if self.held.contains(&k) {
                    return Err(invalid("不能重复按下同一按键"));
                }
                if self.held.len() >= 32 {
                    return Err(limit());
                }
                self.held.push(k)
            }
            Action::Up(k) => {
                let i = self
                    .held
                    .iter()
                    .position(|v| *v == k)
                    .ok_or_else(|| invalid("不能松开脚本未按下的按键"))?;
                self.held.remove(i);
            }
            Action::Wait(ms) => {
                if !(0..=60_000).contains(&ms) || self.delay.saturating_add(ms) > 120_000 {
                    return Err(Error::new("LIMIT", "等待时间超过限制"));
                }
                self.delay += ms;
            }
            _ => {}
        }
        self.steps.push((self.line, op));
        Ok(())
    }
    fn press(&mut self, k: Button) -> Result<()> {
        self.add(Action::Down(k))?;
        self.add(Action::Up(k))
    }
    fn literal(&mut self, value: &str) -> Result<()> {
        for unit in value.replace("\r\n", "\n").encode_utf16() {
            self.press(match unit {
                9 => Button::Key(VK_TAB),
                10 | 13 => Button::Key(VK_RETURN),
                _ => Button::Unit(unit),
            })?;
        }
        Ok(())
    }
    fn chord(&mut self, keys: &[Button]) -> Result<()> {
        if !keys.iter().any(|k| !k.modifier()) {
            return Err(invalid("组合键缺少主键"));
        }
        let depth = self.held.len();
        for &k in keys.iter().filter(|k| k.modifier()) {
            if !self.held.contains(&k) {
                self.add(Action::Down(k))?;
            }
        }
        for &k in keys.iter().filter(|k| !k.modifier()) {
            self.press(k)?;
        }
        self.release_until(depth)
    }
    fn release_until(&mut self, count: usize) -> Result<()> {
        while self.held.len() > count {
            self.add(Action::Up(*self.held.last().unwrap()))?;
        }
        Ok(())
    }
    fn paste(&mut self, payload: Clipboard) -> Result<()> {
        if !self.held.is_empty() {
            return Err(invalid("粘贴前请先松开脚本按住的按键"));
        }
        self.add(Action::Paste(payload))?;
        self.add(Action::Wait(50))?;
        self.chord(&[Button::Key(VK_CONTROL), Button::Key(VK_V)])?;
        self.add(Action::Wait(50))
    }
    fn line(&mut self, raw: &str, d: &impl Driver) -> Result<()> {
        let (name, data) = raw
            .split_once(':')
            .ok_or_else(|| invalid("脚本行缺少冒号"))?;
        let op = name.trim().to_ascii_lowercase();
        match op.as_str() {
            "delay" | "wait" => return self.add(Action::Wait(integer(data)?)),
            "input" | "inputtext" => return self.literal(data),
            "input2" => return self.literal(&unescape(data)?),
            "sendkeys" => return self.send_keys(&mut data.chars().peekable(), d, 0),
            "paste" | "pastefile" | "pasteimage" if data.is_empty() => return Ok(()),
            "paste" => return self.paste(Clipboard::Text(data.into())),
            "pastefile" => {
                let files: Vec<String> = data
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if files.is_empty() || files.len() > 128 {
                    return Err(invalid("粘贴文件数量应为 1 至 128"));
                }
                return self.paste(Clipboard::Files(files));
            }
            "pasteimage" => return self.paste(Clipboard::ImagePath(data.trim().into())),
            "keydown" => self.add(Action::Down(keyboard(data, d)?))?,
            "keyup" => self.add(Action::Up(keyboard(data, d)?))?,
            "keypress" => self.press(keyboard(data, d)?)?,
            "hotkey" => {
                let mut keys = vec![];
                let mut token = String::new();
                for c in data.chars().chain(['+']) {
                    if matches!(c, '+' | '＋') && token.trim() != "\\" {
                        if !token.trim().is_empty() {
                            keys.push(keyboard(&token, d)?);
                        }
                        token.clear();
                        if keys.len() > 64 {
                            return Err(limit());
                        }
                    } else {
                        token.push(c);
                    }
                }
                if !token.is_empty() {
                    return Err(invalid("组合键缺少转义字符"));
                }
                self.chord(&keys)?;
            }
            "move" | "moveto" => {
                let (x, y) = data
                    .split_once([',', '，'])
                    .ok_or_else(|| invalid("坐标格式应为 x,y"))?;
                let relative = op == "move";
                let (width, height) = d.dimensions();
                self.add(Action::Move {
                    x: coordinate(x, width, relative)?,
                    y: coordinate(y, height, relative)?,
                    relative,
                })?;
            }
            "down" => self.add(Action::Down(mouse(data)?))?,
            "up" => self.add(Action::Up(mouse(data)?))?,
            "click" | "dbclick" => {
                let b = mouse(data)?;
                self.press(b)?;
                if op == "dbclick" {
                    self.add(Action::Wait(30))?;
                    self.press(b)?;
                }
            }
            "wheel" | "wheeldelta" | "hwheel" | "hwheeldelta" => {
                let amount = integer(data)?;
                let delta = if op.ends_with("delta") {
                    amount
                } else {
                    amount.checked_mul(120).ok_or_else(limit)?
                };
                self.add(Action::Wheel {
                    horizontal: op.starts_with('h'),
                    delta,
                })?;
            }
            _ => return Err(invalid("未知输入命令")),
        }
        self.add(Action::Wait(1))
    }

    // SendKeys 常用子集。嵌套括号共享修饰键，花括号内允许键名、重复次数和转义符号。
    fn send_keys(
        &mut self,
        chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
        d: &impl Driver,
        depth: u8,
    ) -> Result<()> {
        if depth > 12 {
            return Err(limit());
        }
        while let Some(mut c) = chars.next() {
            if c == ')' && depth > 0 {
                return Ok(());
            }
            let held = self.held.len();
            while matches!(c, '+' | '^' | '%') {
                let k = Button::Key(match c {
                    '^' => VK_CONTROL,
                    '%' => VK_MENU,
                    _ => VK_SHIFT,
                });
                if !self.held.contains(&k) {
                    self.add(Action::Down(k))?;
                }
                c = chars
                    .next()
                    .ok_or_else(|| invalid("SendKeys 修饰键缺少后续按键"))?;
            }
            match c {
                '(' => self.send_keys(chars, d, depth + 1)?,
                '~' => self.press(Button::Key(VK_RETURN))?,
                '{' => {
                    let mut name = String::new();
                    if chars.peek() == Some(&'}') {
                        name.push(chars.next().unwrap());
                    }
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) if name.len() < 64 => name.push(c),
                            _ => return Err(invalid("SendKeys 缺少右花括号或键名过长")),
                        }
                    }
                    let mut parts = name.split_whitespace();
                    let token = parts.next().ok_or_else(|| invalid("SendKeys 缺少键名"))?;
                    let count = parts.next().map(integer).unwrap_or(Ok(1))?;
                    if parts.next().is_some() || !(1..=1000).contains(&count) {
                        return Err(invalid("SendKeys 无效的重复次数"));
                    }
                    if token.chars().count() == 1 && !self.held.iter().any(|k| k.modifier()) {
                        for _ in 0..count {
                            self.literal(token)?;
                        }
                    } else {
                        let k = keyboard(token, d)?;
                        for _ in 0..count {
                            self.press(k)?;
                        }
                    }
                }
                ')' | '}' => return Err(invalid("SendKeys 缺少左括号")),
                _ if self.held.iter().any(|k| k.modifier()) => {
                    self.press(keyboard(&c.to_string(), d)?)?
                }
                _ => self.literal(c.encode_utf8(&mut [0; 4]))?,
            }
            self.release_until(held)?;
        }
        if depth > 0 {
            return Err(invalid("SendKeys 缺少右括号"));
        }
        Ok(())
    }
}

fn run(script: &str, driver: &mut impl Driver) -> Result<()> {
    if script.len() > MAX_SCRIPT {
        return Err(limit());
    }
    let mut plan = Plan::default();
    for (i, (line, raw)) in lines(script).enumerate() {
        driver.check()?;
        if i >= MAX_LINES {
            return Err(limit());
        }
        plan.line = line;
        plan.line(raw, driver).map_err(|e| at(e, line))?;
    }
    // 脚本不能把未配对的按下带到下一个动作步骤。
    plan.release_until(0)?;
    let mut budget = MAX_PASTE;
    for (line, step) in &mut plan.steps {
        if let Action::Paste(value) = step {
            driver.check()?;
            driver
                .prepare(value, &mut budget)
                .map_err(|e| at(e, *line))?;
        }
    }
    let mut active = Vec::new();
    for (line, step) in plan.steps {
        let result = driver.check().and_then(|_| match &step {
            Action::Up(k) => driver.release(*k),
            action => driver.apply(action),
        });
        if let Err(error) = result {
            // 清理不依赖焦点或取消令牌，避免中断后按键处于按下状态。
            for k in active.into_iter().rev() {
                let _ = driver.release(k);
            }
            return Err(at(error, line));
        }
        match step {
            Action::Down(k) => active.push(k),
            Action::Up(k) => active.retain(|&a| a != k),
            _ => {}
        }
    }
    Ok(())
}
struct Windows<'a> {
    dev: &'a mut Devices,
    target: &'a Target,
}
impl Windows<'_> {
    fn root(&self) -> Result<&Path> {
        self.dev
            .input_root
            .as_deref()
            .ok_or_else(|| Error::new("PERMISSION", "粘贴文件或图片需要授权工作目录"))
    }
    fn press(&mut self, button_name: Button) -> Result<()> {
        let id = button_name.id();
        match button_name {
            Button::Key(k) => self.dev.down(k),
            Button::EnterPad => {
                if unsafe { GetAsyncKeyState(VK_RETURN.into()) } < 0 {
                    return Err(invalid("回车键已经按下"));
                }
                self.dev.press(
                    id,
                    keys::input(VK_RETURN, 0, KEYEVENTF_EXTENDEDKEY),
                    keys::input(VK_RETURN, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
                )
            }
            Button::Unit(unit) => self.dev.press(
                id,
                keys::input(0, unit, KEYEVENTF_UNICODE),
                keys::input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ),
            Button::Mouse(s) => {
                let vk = match s {
                    "left" => VK_LBUTTON,
                    "right" => VK_RBUTTON,
                    "middle" => VK_MBUTTON,
                    "x1" => VK_XBUTTON1,
                    _ => VK_XBUTTON2,
                };
                if unsafe { GetAsyncKeyState(vk.into()) } < 0 {
                    return Err(invalid("鼠标键已由用户按住"));
                }
                self.dev.press(id, button(s, false)?, button(s, true)?)
            }
        }
    }
}
impl Driver for Windows<'_> {
    fn check(&self) -> Result<()> {
        self.dev.check()
    }
    fn dimensions(&self) -> (i32, i32) {
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
    }
    fn layout(&self, c: char) -> Result<u16> {
        let bad = || invalid("字符没有对应的键盘按键，请改用 input");
        let code = u16::try_from(u32::from(c)).map_err(|_| bad())?;
        let mapped = unsafe { VkKeyScanW(code) };
        if mapped == -1 {
            return Err(bad());
        }
        Ok(mapped as u16 & 255)
    }
    fn prepare(&self, paste: &mut Clipboard, budget: &mut usize) -> Result<()> {
        match paste {
            Clipboard::Files(inputs) => {
                let root = self.root()?;
                let mut paths = vec![];
                for value in inputs.iter() {
                    self.check()?;
                    match files::metadata(root, value) {
                        Ok(_) => {
                            let path = std::path::absolute(root.join(value))
                                .map_err(|_| invalid("文件路径无效"))?;
                            paths.push(
                                path.to_str()
                                    .ok_or_else(|| invalid("文件名编码无效"))?
                                    .to_owned(),
                            );
                        }
                        Err(e) if e.code == "STEP_FAILED" && e.message == "路径不存在" => {}
                        Err(e) => return Err(e),
                    }
                }
                if paths.is_empty() {
                    return Err(invalid("未找到可粘贴的文件或文件夹"));
                }
                *inputs = paths;
            }
            Clipboard::ImagePath(path) => {
                let bytes = files::read_bytes(self.root()?, path, *budget as u64)?;
                *budget = budget.checked_sub(bytes.len()).ok_or_else(limit)?;
                *paste = Clipboard::Image(quicker_engine::images::image_data(&bytes)?);
            }
            _ => {}
        }
        Ok(())
    }
    fn apply(&mut self, action: &Action) -> Result<()> {
        if let Action::Wait(ms) = action {
            return self.dev.wait(*ms);
        }
        self.dev.ready(self.target)?;
        match action {
            Action::Down(k) => self.press(*k),
            Action::Move { x, y, relative } => {
                let start = if *relative {
                    point()?
                } else {
                    POINT::default()
                };
                place(POINT {
                    x: start.x.checked_add(*x).ok_or_else(limit)?,
                    y: start.y.checked_add(*y).ok_or_else(limit)?,
                })
            }
            Action::Wheel { horizontal, delta } => send(&[mouse_event(
                if *horizontal {
                    MOUSEEVENTF_HWHEEL
                } else {
                    MOUSEEVENTF_WHEEL
                },
                *delta as u32,
            )]),
            Action::Paste(Clipboard::Text(text)) => {
                clipboard_win::set_clipboard_string(text).map_err(|_| invalid("文本写入剪贴板失败"))
            }
            Action::Paste(Clipboard::Files(paths)) => {
                let root = self.root()?;
                for path in paths {
                    self.check()?;
                    files::metadata(root, path)?;
                }
                self.dev.ready(self.target)?;
                let args = Values::from_iter([("list".into(), paths.clone().into())]);
                self.dev.execute("filetoclipboard", &args, self.target)?;
                Ok(())
            }
            Action::Paste(Clipboard::Image(image)) => {
                let params = Values::from_iter([
                    ("type".into(), "image".into()),
                    ("imagevar".into(), image.clone().into()),
                ]);
                crate::pictures::execute("writeclipboard", &params, self.target)?;
                Ok(())
            }
            _ => Err(invalid("输入步骤未完成预处理")),
        }
    }
    fn release(&mut self, k: Button) -> Result<()> {
        self.dev.release(&k.id())
    }
}
pub(super) fn execute(dev: &mut Devices, p: &Values, target: &Target) -> Result<Values> {
    let data = get(p, "data")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("输入脚本需要文本参数 data"))?;
    run(data, &mut Windows { dev, target })?;
    Ok(Values::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;
    use Button::*;
    // 只记录解释器投递的命令。测试不获取真实键盘布局、屏幕位置、文件或剪贴板。
    #[derive(Default)]
    struct Fake {
        actions: Vec<Action>,
        deny_files: bool,
        cancel_at: Option<usize>,
        lose_focus_at: Option<usize>,
    }
    impl Driver for Fake {
        fn dimensions(&self) -> (i32, i32) {
            (1920, 1080)
        }
        fn layout(&self, c: char) -> Result<u16> {
            match c {
                ',' => Ok(VK_OEM_COMMA),
                '+' => Ok(VK_OEM_PLUS),
                _ if c.is_ascii_alphanumeric() => Ok(c.to_ascii_uppercase() as u16),
                _ => Err(invalid("模拟布局不支持字符")),
            }
        }
        fn check(&self) -> Result<()> {
            if self.cancel_at == Some(self.actions.len()) {
                return Err(Error::new("CANCELLED", "取消"));
            }
            Ok(())
        }
        fn prepare(&self, clip: &mut Clipboard, _: &mut usize) -> Result<()> {
            if self.deny_files && !matches!(clip, Clipboard::Text(_)) {
                return Err(Error::new("PERMISSION", "未授权"));
            }
            match clip {
                Clipboard::Files(v) => v.retain(|name| name != "absent"),
                Clipboard::ImagePath(name) => *clip = Clipboard::Image(format!("inline:{name}")),
                _ => {}
            }
            Ok(())
        }
        fn apply(&mut self, op: &Action) -> Result<()> {
            if self.lose_focus_at == Some(self.actions.len()) {
                return Err(invalid("窗口失焦"));
            }
            self.actions.push(op.clone());
            Ok(())
        }
        fn release(&mut self, key: Button) -> Result<()> {
            self.actions.push(Up(key));
            Ok(())
        }
    }

    #[test]
    fn mock_executes_mixed_script_in_order() {
        let mut d = Fake::default();
        run("// 模拟动作\r\nHoTkEy:ctrl＋shift+s\ndelay:27\nMoveTo:50%，25%\ndown:l\nmove:-6,8\nup:left\nwheel:-2\nhwheeldelta:31\nwait:7",&mut d).unwrap();
        assert_eq!(
            d.actions,
            vec![
                Down(Key(VK_CONTROL)),
                Down(Key(VK_SHIFT)),
                Down(Key(VK_S)),
                Up(Key(VK_S)),
                Up(Key(VK_SHIFT)),
                Up(Key(VK_CONTROL)),
                Wait(1),
                Wait(27),
                Move {
                    x: 960,
                    y: 270,
                    relative: false
                },
                Wait(1),
                Down(Mouse("left")),
                Wait(1),
                Move {
                    x: -6,
                    y: 8,
                    relative: true
                },
                Wait(1),
                Up(Mouse("left")),
                Wait(1),
                Wheel {
                    horizontal: false,
                    delta: -240
                },
                Wait(1),
                Wheel {
                    horizontal: true,
                    delta: 31
                },
                Wait(1),
                Wait(7)
            ]
        );
    }
    #[test]
    fn sendkeys_groups_repetitions_and_escaped_text() {
        let mut d = Fake::default();
        run(
            "sendkeys:^(ab){TAB 2}~{+}\ninput:中:文\ninput2:\\t\\r\\n\\uD83D\\uDE00",
            &mut d,
        )
        .unwrap();
        let pressed = d
            .actions
            .iter()
            .filter_map(|op| if let Down(k) = op { Some(*k) } else { None })
            .collect::<Vec<_>>();
        assert_eq!(
            pressed,
            [
                Key(VK_CONTROL),
                Key(VK_A),
                Key(VK_B),
                Key(VK_TAB),
                Key(VK_TAB),
                Key(VK_RETURN),
                Unit(43),
                Unit('中' as u16),
                Unit(58),
                Unit('文' as u16),
                Key(VK_TAB),
                Key(VK_RETURN),
                Unit(0xd83d),
                Unit(0xde00)
            ]
        );
        assert_eq!(d.actions[5], Up(Key(VK_CONTROL)));
    }
    #[test]
    fn named_buttons_raw_virtual_keys_and_double_click() {
        let mut d = Fake::default();
        run("keypress:#0x26\nkeypress:#38\nkeypress:ralt\nkeypress:num7\nkeypress:numpadenter\nkeypress:\\,\ndbclick:x2\nclick:m\nhwheel:3\nwheeldelta:-12",&mut d).unwrap();
        let keys = d
            .actions
            .iter()
            .filter_map(|op| if let Down(k) = op { Some(*k) } else { None })
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            [
                Key(VK_UP),
                Key(VK_UP),
                Key(VK_RMENU),
                Key(VK_NUMPAD7),
                EnterPad,
                Key(VK_OEM_COMMA),
                Mouse("x2"),
                Mouse("x2"),
                Mouse("middle")
            ]
        );
        assert!(d.actions.contains(&Wheel {
            horizontal: true,
            delta: 360
        }));
        assert!(d.actions.contains(&Wheel {
            horizontal: false,
            delta: -12
        }));
    }
    #[test]
    fn mock_clipboard_prepares_all_payloads_before_input() {
        let data = "input:a\npaste: A:B \nPasteFile:one; absent;two\npasteimage:test.png";
        assert!(needs_input_root(json!({"data":data}).as_object().unwrap()));
        assert!(!needs_input_root(
            json!({"data":"// pastefile:one\ninput:pasteimage:two"})
                .as_object()
                .unwrap()
        ));
        let mut denied = Fake {
            deny_files: true,
            ..Default::default()
        };
        assert_eq!(run(data, &mut denied).unwrap_err().code, "PERMISSION");
        assert!(denied.actions.is_empty());
        let mut good = Fake::default();
        run(data, &mut good).unwrap();
        assert!(
            good.actions
                .contains(&Paste(Clipboard::Text(" A:B ".into())))
        );
        assert!(
            good.actions
                .contains(&Paste(Clipboard::Files(vec!["one".into(), "two".into()])))
        );
        assert!(
            good.actions
                .contains(&Paste(Clipboard::Image("inline:test.png".into())))
        );
        assert_eq!(
            good.actions
                .iter()
                .filter(|op| **op == Down(Key(VK_V)))
                .count(),
            3
        );
    }
    #[test]
    fn malformed_late_commands_issue_zero_events() {
        for bad in [
            "missing-colon",
            "oops:data",
            "move:1,",
            "moveto:NaN%,2",
            "move:1%,2",
            "wheel:2147483647",
            "keypress:d1",
            "keypress:#1",
            "click:no",
            "keyup:ctrl",
            "keydown:a\nkeydown:a",
            "down:l\nclick:l",
            "sendkeys:^(a",
            "sendkeys:{F10 1001}",
            "input2:\\u12",
            "delay:-1",
        ] {
            let mut d = Fake::default();
            let error = run(&format!("inputtext:sample\n{bad}"), &mut d).unwrap_err();
            assert!(error.message.contains("行"), "{bad}");
            assert!(d.actions.is_empty(), "{bad}");
        }
        let mut d = Fake::default();
        assert_eq!(
            run(&"keypress:a\n".repeat(MAX_LINES + 1), &mut d)
                .unwrap_err()
                .code,
            "LIMIT"
        );
        assert_eq!(
            run(&format!("input:{}", "X".repeat(MAX_EVENTS)), &mut d)
                .unwrap_err()
                .code,
            "LIMIT"
        );
        assert!(d.actions.is_empty());
    }
    #[test]
    fn cancellation_and_focus_loss_release_script_buttons_in_reverse() {
        for mut d in [
            Fake {
                cancel_at: Some(4),
                ..Default::default()
            },
            Fake {
                lose_focus_at: Some(4),
                ..Default::default()
            },
        ] {
            let failure = run("keydown:ctrl\ndown:right\nkeypress:q", &mut d).unwrap_err();
            assert_eq!(
                failure.code,
                if d.cancel_at.is_some() {
                    "CANCELLED"
                } else {
                    "STEP_FAILED"
                }
            );
            assert_eq!(
                d.actions,
                [
                    Down(Key(VK_CONTROL)),
                    Wait(1),
                    Down(Mouse("right")),
                    Wait(1),
                    Up(Mouse("right")),
                    Up(Key(VK_CONTROL))
                ]
            );
        }
        let mut d = Fake::default();
        run("keydown:rctrl\nhotkey:rctrl+b", &mut d).unwrap();
        assert_eq!(d.actions.last(), Some(&Up(Key(VK_RCONTROL))));
    }
}
