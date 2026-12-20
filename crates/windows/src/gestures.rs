//! Raw Input 只提供事件。识别器不拦截按键，不保存历史轨迹。
use crate::bindings::{Mouse, Trigger};

const MAX_SEGMENTS: usize = 8;
const STEP: i32 = 30;
const HOLD_MS: u64 = 600;
const TIMEOUT_MS: u64 = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gesture {
    Stroke([u8; MAX_SEGMENTS]),
    Double,
    Hold,
}

impl Gesture {
    pub fn parse(value: &str) -> Result<Self, String> {
        let code = value.trim().to_ascii_uppercase();
        match code.as_str() {
            "DOUBLE" => return Ok(Self::Double),
            "HOLD" => return Ok(Self::Hold),
            _ => {}
        }
        if !(1..=MAX_SEGMENTS).contains(&code.len())
            || !code.bytes().all(|b| b"UDLR".contains(&b))
            || code.as_bytes().windows(2).any(|w| w[0] == w[1])
        {
            return Err("手势请填 Double、Hold 或 1～8 段 UDLR 方向，相邻方向不能重复".into());
        }
        let mut directions = [0; MAX_SEGMENTS];
        directions[..code.len()].copy_from_slice(code.as_bytes());
        Ok(Self::Stroke(directions))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    pub button: Mouse,
    pub modifiers: u32,
    pub device: isize,
    pub window: isize,
}

impl Origin {
    fn trigger(self, gesture: Option<Gesture>) -> Trigger {
        match gesture {
            Some(g) => Trigger::Gesture(self.button, self.modifiers, g),
            None => Trigger::Mouse(self.button, self.modifiers),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Options {
    pub single: bool,
    pub double: bool,
    pub hold: bool,
    pub stroke: bool,
}

impl Options {
    pub fn add(&mut self, g: Option<Gesture>) {
        match g {
            Some(Gesture::Hold) => self.hold = true,
            Some(Gesture::Double) => self.double = true,
            Some(Gesture::Stroke(_)) => self.stroke = true,
            None => self.single = true,
        }
    }
    pub fn needs_tracking(&self) -> bool {
        self.hold || self.double || self.stroke
    }
}

#[derive(Default)]
struct Trace {
    dx: i32,
    dy: i32,
    directions: [u8; MAX_SEGMENTS],
    count: usize,
    moved: bool,
}

impl Trace {
    fn update(&mut self, dx: i32, dy: i32) -> bool {
        self.dx = self.dx.saturating_add(dx);
        self.dy = self.dy.saturating_add(dy);
        let x = self.dx.saturating_abs();
        let y = self.dy.saturating_abs();
        // 轻微抖动不算拖动。接近对角线的片段等方向稳定后再确定。
        self.moved |= x.max(y) >= STEP / 2;
        if x.max(y) < STEP || x.max(y).saturating_sub(x.min(y)) < STEP / 4 {
            return true;
        }
        let direction = if x > y {
            if self.dx > 0 { b'R' } else { b'L' }
        } else if self.dy > 0 {
            b'D'
        } else {
            b'U'
        };
        self.dx = 0;
        self.dy = 0;
        if self.count > 0 && self.directions[self.count - 1] == direction {
            return true;
        }
        if self.count == MAX_SEGMENTS {
            return false;
        }
        self.directions[self.count] = direction;
        self.count += 1;
        true
    }
}

struct Press {
    origin: Origin,
    options: Options,
    start: u64,
    trace: Trace,
    second: bool,
    position: (i32, i32),
}
struct Click {
    origin: Origin,
    deadline: u64,
    position: (i32, i32),
    single: bool,
}

#[derive(Default)]
pub struct Tracker {
    press: Option<Press>,
    click: Option<Click>,
}

impl Tracker {
    pub fn active(&self) -> Option<Origin> {
        self.press.as_ref().map(|p| p.origin)
    }
    pub fn deadline(&self) -> Option<u64> {
        self.press
            .as_ref()
            .map(|p| p.start + TIMEOUT_MS)
            .or_else(|| self.click.as_ref().map(|c| c.deadline))
    }
    pub fn down(
        &mut self,
        origin: Origin,
        options: Options,
        now: u64,
        position: (i32, i32),
        radius: (u32, u32),
    ) -> Option<Trigger> {
        if self.press.is_some() {
            return None;
        }
        let previous = self.click.take();
        let second = previous.as_ref().is_some_and(|click| {
            options.double
                && click.origin == origin
                && click.deadline >= now
                && click.position.0.abs_diff(position.0) <= radius.0
                && click.position.1.abs_diff(position.1) <= radius.1
        });
        self.press = Some(Press {
            origin,
            options,
            start: now,
            trace: Trace::default(),
            second,
            position,
        });
        previous
            .filter(|click| !second && click.single && click.origin.window == origin.window)
            .map(|click| click.origin.trigger(None))
    }
    pub fn motion(&mut self, device: isize, now: u64, dx: i32, dy: i32) {
        if let Some(press) = &mut self.press
            && press.origin.device == device
            && (now >= press.start + TIMEOUT_MS || !press.trace.update(dx, dy))
        {
            self.press = None;
        }
    }
    pub fn release(
        &mut self,
        device: isize,
        button: Mouse,
        window: isize,
        now: u64,
        double_ms: u64,
    ) -> Option<Trigger> {
        let press = self.press.as_ref()?;
        if press.origin.device != device || press.origin.button != button {
            return None;
        }
        let press = self.press.take()?;
        let origin = press.origin;
        if now >= press.start + TIMEOUT_MS || origin.window != window {
            return None;
        }
        if press.trace.count > 0 {
            return press
                .options
                .stroke
                .then(|| origin.trigger(Some(Gesture::Stroke(press.trace.directions))));
        }
        if press.trace.moved {
            return None;
        }
        if now >= press.start + HOLD_MS && press.options.hold {
            return Some(origin.trigger(Some(Gesture::Hold)));
        }
        if press.second {
            return Some(origin.trigger(Some(Gesture::Double)));
        }
        if press.options.double {
            self.click = Some(Click {
                origin,
                position: press.position,
                deadline: now + double_ms,
                single: press.options.single,
            });
            return None;
        }
        press.options.single.then(|| origin.trigger(None))
    }
    pub fn tick(&mut self, window: isize, now: u64) -> Option<Trigger> {
        if self
            .press
            .as_ref()
            .is_some_and(|p| now >= p.start + TIMEOUT_MS)
        {
            self.press = None
        }
        if self.click.as_ref().is_some_and(|c| now >= c.deadline) {
            let click = self.click.take()?;
            if click.single && click.origin.window == window {
                return Some(click.origin.trigger(None));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn origin() -> Origin {
        Origin {
            button: Mouse::X1,
            modifiers: 0,
            device: 123,
            window: 7,
        }
    }
    fn press(t: &mut Tracker, now: u64) {
        t.down(
            origin(),
            Options {
                single: true,
                double: true,
                hold: true,
                stroke: true,
            },
            now,
            (10, 10),
            (4, 4),
        );
    }
    fn release(t: &mut Tracker, now: u64) -> Option<Trigger> {
        t.release(123, Mouse::X1, 7, now, 500)
    }
    #[test]
    fn stroke_debounces_and_fires_only_on_release() {
        let mut t = Tracker::default();
        press(&mut t, 0);
        t.motion(123, 10, 3, 13);
        t.motion(123, 11, -2, 18);
        t.motion(123, 12, 1, 58);
        t.motion(123, 13, 0, -4);
        t.motion(123, 14, 35, 1);
        assert_eq!(release(&mut t, 730), Some(Trigger::parse("X1:DR").unwrap()));
        assert_eq!(release(&mut t, 740), None);
        assert_eq!(t.tick(7, 5000), None);
    }
    #[test]
    fn clicks_hold_and_double_are_exclusive() {
        let mut t = Tracker::default();
        press(&mut t, 0);
        assert_eq!(release(&mut t, 50), None);
        assert_eq!(t.tick(7, 549), None);
        assert_eq!(t.tick(7, 550), Some(Trigger::parse("X1").unwrap()));
        assert_eq!(t.tick(7, 560), None);
        press(&mut t, 600);
        assert_eq!(release(&mut t, 630), None);
        press(&mut t, 700);
        assert_eq!(
            release(&mut t, 730),
            Some(Trigger::parse("X1:Double").unwrap())
        );
        assert_eq!(t.tick(7, 1800), None);
        press(&mut t, 2000);
        assert_eq!(
            release(&mut t, 2600),
            Some(Trigger::parse("X1:Hold").unwrap())
        );
    }
    #[test]
    fn timeout_focus_and_overlong_paths_cancel() {
        let mut t = Tracker::default();
        press(&mut t, 0);
        assert_eq!(t.release(123, Mouse::X1, 77, 5, 500), None);
        assert_eq!(t.tick(7, 1000), None);
        press(&mut t, 1500);
        assert_eq!(release(&mut t, 4500), None);
        press(&mut t, 4600);
        for index in 0..9 {
            t.motion(123, 4700 + index, if index % 2 == 0 { 40 } else { -40 }, 0)
        }
        assert_eq!(release(&mut t, 4900), None);
        assert_eq!(t.tick(7, 5500), None);
    }
    #[test]
    fn two_distant_clicks_are_not_a_double() {
        let mut t = Tracker::default();
        press(&mut t, 0);
        assert_eq!(release(&mut t, 30), None);
        let old = t.down(
            origin(),
            Options {
                single: true,
                double: true,
                ..Default::default()
            },
            100,
            (50, 50),
            (2, 2),
        );
        assert_eq!(old, Some(Trigger::parse("X1").unwrap()));
        assert_eq!(release(&mut t, 150), None);
        assert_eq!(t.tick(7, 650), Some(Trigger::parse("X1").unwrap()));
    }
    #[test]
    fn stray_device_release_and_focus_change_do_not_fire() {
        let mut t = Tracker::default();
        press(&mut t, 0);
        t.motion(987, 1, 65, 0);
        assert_eq!(t.release(987, Mouse::X1, 7, 5, 500), None);
        assert_eq!(t.release(123, Mouse::X2, 7, 8, 500), None);
        assert_eq!(release(&mut t, 10), None);
        assert_eq!(t.tick(8, 510), None);
        assert_eq!(t.tick(7, 511), None);
        assert_eq!(t.deadline(), None);
    }
    #[test]
    fn single_with_strokes_keeps_modifiers_and_ignores_drag() {
        let mut t = Tracker::default();
        let origin = Origin {
            modifiers: windows_sys::Win32::UI::Input::KeyboardAndMouse::MOD_CONTROL,
            ..origin()
        };
        let options = Options {
            single: true,
            stroke: true,
            ..Default::default()
        };
        t.down(origin, options, 0, (0, 0), (4, 4));
        assert_eq!(
            release(&mut t, 10),
            Some(Trigger::parse("Ctrl+X1").unwrap())
        );
        t.down(origin, options, 20, (0, 0), (4, 4));
        t.motion(123, 30, -12, 20);
        assert_eq!(release(&mut t, 40), None);
        t.down(origin, options, 50, (0, 0), (4, 4));
        t.motion(123, 60, 0, -40);
        assert_eq!(
            release(&mut t, 70),
            Some(Trigger::parse("Ctrl+X1:U").unwrap())
        );
    }
    #[test]
    fn gesture_parser_preserves_keyboard_and_validates_sequences() {
        assert!(matches!(
            Trigger::parse("Ctrl+Right"),
            Ok(Trigger::Keyboard(_))
        ));
        assert_eq!(
            Trigger::parse("Right:ud").unwrap(),
            Trigger::parse("RButton:UD").unwrap()
        );
        assert_eq!(
            Trigger::parse("ctrl+x2:hold").unwrap(),
            Trigger::parse("Ctrl+X2:Hold").unwrap()
        );
        for invalid in [
            "Right:",
            "Right:UU",
            "Right:ABC",
            "Middle:UDLRUDLRU",
            "WheelUp:Double",
            "Ctrl+A:Hold",
        ] {
            assert!(Trigger::parse(invalid).is_err(), "{invalid}");
        }
    }
}
