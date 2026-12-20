//! 通过 Core Audio 操作端点。只返回可序列化的属性快照，不把 COM 指针交给动作。
use quicker_engine::{Error, Result, Value, Values};
use serde_json::json;
use std::ptr::null;
use windows::{
    Win32::{
        Devices::FunctionDiscovery::{PKEY_Device_FriendlyName, PKEY_DeviceClass_IconPath},
        Foundation::RPC_E_CHANGED_MODE,
        Media::Audio::{
            Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
            *,
        },
        System::Com::{
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
            *,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

#[derive(Debug, PartialEq)]
enum Target {
    Default { input: bool },
    Id(String),
}

#[derive(Debug, PartialEq)]
enum Operation {
    List { input: bool, all: bool },
    Inspect(Target),
    Mute(Target, Option<bool>),
    Volume(Target, f32),
}

fn value(inputs: &Values, key: &str, default: &str) -> String {
    match inputs.get(key) {
        None | Some(Value::Null) => default.to_owned(),
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(v) => v.to_string(),
    }
}

impl Operation {
    fn parse(inputs: &Values) -> Result<Self> {
        let operation = value(inputs, "operation", "GetOutputDeviceList");
        let id = value(inputs, "id", "");
        if id.contains('\0') {
            return Err(Error::step("无效的音频设备 ID"));
        }
        let device = if id.is_empty() {
            Target::Default { input: false }
        } else {
            Target::Id(id)
        };
        Ok(match operation.as_str() {
            "GetOutputDeviceList" | "GetInputDeviceList" => {
                let all = match value(inputs, "returnall", "false")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "true" | "1" => true,
                    "false" | "0" | "" => false,
                    _ => return Err(Error::step("returnAll 需要布尔值")),
                };
                Self::List {
                    input: operation == "GetInputDeviceList",
                    all,
                }
            }
            "GetOutputDefaultDevice" | "GetInputDefaultDevice" => Self::Inspect(Target::Default {
                input: operation == "GetInputDefaultDevice",
            }),
            "GetDeviceById" if matches!(device, Target::Id(_)) => Self::Inspect(device),
            "GetDeviceById" => return Err(Error::step("设备 ID 为空")),
            "SetDeviceMute" => Self::Mute(
                device,
                match value(inputs, "mute", "true").to_ascii_lowercase().as_str() {
                    "true" => Some(true),
                    "false" => Some(false),
                    "toggle" => None,
                    _ => return Err(Error::step("静音状态应为 true、false 或 toggle")),
                },
            ),
            "SetDeviceVolume" => {
                let volume = value(inputs, "volume", "0.1")
                    .parse::<f64>()
                    .ok()
                    .filter(|n| (0.0..=1.0).contains(n))
                    .ok_or_else(|| Error::step("音量必须为 0 到 1 之间的数字"))?;
                Self::Volume(device, volume as f32)
            }
            "SetDefaultDeviceById" => return Err(Error::step("暂不支持更改 Windows 默认设备")),
            _ => return Err(Error::step(format!("不支持的音频设备操作 {operation}"))),
        })
    }
}

fn failed(e: windows::core::Error) -> Error {
    Error::step(format!("Windows 音频设备操作失败 · {e}"))
}
struct Apartment(bool);
impl Apartment {
    fn init() -> Result<Self> {
        // 已处于 STA 的线程沿用现有单元，不对该线程额外调用 CoUninitialize。
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        result.ok().map_err(failed)?;
        Ok(Self(true))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

fn take_string(raw: PWSTR) -> Result<String> {
    if raw.is_null() {
        return Err(Error::step("音频设备未提供属性值"));
    }
    // SAFETY: GetId 与 PropVariantToStringAlloc 返回独立的、由 COM 分配的宽字符串。
    unsafe {
        let value = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        value.map_err(|_| Error::step("音频设备文本编码无效"))
    }
}

#[derive(Clone)]
struct Info {
    id: String,
    name: String,
    icon: String,
    state: &'static str,
}
impl Info {
    fn read(device: &IMMDevice) -> Result<Self> {
        unsafe {
            let id = take_string(device.GetId().map_err(failed)?)?;
            let state = match device.GetState().map_err(failed)? {
                DEVICE_STATE_ACTIVE => "Active",
                DEVICE_STATE_DISABLED => "Disabled",
                DEVICE_STATE_NOTPRESENT => "NotPresent",
                DEVICE_STATE_UNPLUGGED => "Unplugged",
                _ => "Unknown",
            };
            let properties = device.OpenPropertyStore(STGM_READ);
            let string = |key| -> Option<String> {
                let mut prop = properties.as_ref().ok()?.GetValue(key).ok()?;
                let raw = PropVariantToStringAlloc(&prop);
                let _ = PropVariantClear(&mut prop);
                take_string(raw.ok()?).ok().filter(|s| !s.is_empty())
            };
            let name = string(&PKEY_Device_FriendlyName).unwrap_or_else(|| id.clone());
            let icon = string(&PKEY_DeviceClass_IconPath).unwrap_or_default();
            Ok(Self {
                id,
                name,
                icon,
                state,
            })
        }
    }
    fn label(&self) -> String {
        format!(
            "[icon:{}]{}(状态: {}, ID: {})|{}",
            self.icon, self.name, self.state, self.id, self.id
        )
    }
    fn object(&self) -> Value {
        json!({"id":self.id,"friendlyName":self.name,"state":self.state,"iconPath":self.icon})
    }
}

fn list_result(items: &[Info]) -> Values {
    Values::from_iter([
        (
            "deviceList".into(),
            Value::Array(items.iter().map(|item| item.label().into()).collect()),
        ),
        (
            "deviceObjectList".into(),
            Value::Array(items.iter().map(Info::object).collect()),
        ),
    ])
}
fn enumerate(api: &IMMDeviceEnumerator, input: bool, all: bool) -> Result<Values> {
    unsafe {
        let flow = if input { eCapture } else { eRender };
        let states = if all {
            DEVICE_STATE(DEVICE_STATEMASK_ALL)
        } else {
            DEVICE_STATE_ACTIVE
        };
        let devices = api.EnumAudioEndpoints(flow, states).map_err(failed)?;
        let count = devices.GetCount().map_err(failed)?;
        let mut items = vec![];
        for i in 0..count {
            let device = devices.Item(i).map_err(failed)?;
            items.push(Info::read(&device)?)
        }
        Ok(list_result(&items))
    }
}
fn resolve(api: &IMMDeviceEnumerator, target: &Target) -> Result<IMMDevice> {
    unsafe {
        match target {
            Target::Id(id) => api
                .GetDevice(PCWSTR(HSTRING::from(id.as_str()).as_ptr()))
                .map_err(failed),
            Target::Default { input } => api
                .GetDefaultAudioEndpoint(if *input { eCapture } else { eRender }, eMultimedia)
                .map_err(|_| {
                    Error::step(if *input {
                        "未找到默认输入设备"
                    } else {
                        "未找到默认输出设备"
                    })
                }),
        }
    }
}

fn playing(device: &IMMDevice) -> Result<bool> {
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).map_err(failed)?;
        let sessions = manager.GetSessionEnumerator().map_err(failed)?;
        for i in 0..sessions.GetCount().map_err(failed)? {
            let session = sessions.GetSession(i).map_err(failed)?;
            if session.GetState().map_err(failed)? == AudioSessionStateActive {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

trait VolumeControl {
    fn muted(&self) -> Result<bool>;
    fn set_muted(&self, on: bool) -> Result<()>;
    fn volume(&self) -> Result<f32>;
    fn set_volume(&self, level: f32) -> Result<()>;
}
impl VolumeControl for IAudioEndpointVolume {
    fn muted(&self) -> Result<bool> {
        unsafe { self.GetMute().map(|b| b.as_bool()).map_err(failed) }
    }
    fn set_muted(&self, on: bool) -> Result<()> {
        unsafe { self.SetMute(on, null()).map_err(failed) }
    }
    fn volume(&self) -> Result<f32> {
        unsafe { self.GetMasterVolumeLevelScalar().map_err(failed) }
    }
    fn set_volume(&self, level: f32) -> Result<()> {
        unsafe {
            self.SetMasterVolumeLevelScalar(level, null())
                .map_err(failed)
        }
    }
}

fn apply(control: &impl VolumeControl, operation: &Operation) -> Result<()> {
    match operation {
        Operation::Mute(_, mute) => {
            let next = match mute {
                Some(v) => *v,
                None => !control.muted()?,
            };
            control.set_muted(next)
        }
        Operation::Volume(_, level) => control.set_volume(*level),
        _ => Ok(()),
    }
}

pub(crate) fn execute(p: &Values) -> Result<Values> {
    let op = Operation::parse(p)?;
    let _apartment = Apartment::init()?;
    let api: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(failed)?;
    let target = match &op {
        Operation::List { input, all } => return enumerate(&api, *input, *all),
        Operation::Mute(target, _) | Operation::Volume(target, _) | Operation::Inspect(target) => {
            target
        }
    };
    let device = resolve(&api, target)?;
    let info = Info::read(&device)?;
    let mut out = Values::from_iter([
        ("deviceObject".into(), info.object()),
        ("deviceId".into(), info.id.into()),
        ("deviceName".into(), info.name.into()),
        ("deviceState".into(), info.state.into()),
    ]);
    let wants = |key: &str| {
        p.get("_outputs")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items
                    .iter()
                    .any(|item| item.as_str().is_some_and(|k| k.eq_ignore_ascii_case(key)))
            })
    };
    // 只请求动作实际使用的接口。离线设备仍可读取 ID、名称和连接状态。
    if wants("volume") || wants("mute") || matches!(op, Operation::Mute(..) | Operation::Volume(..))
    {
        let endpoint: IAudioEndpointVolume =
            unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(failed)?;
        apply(&endpoint, &op)?;
        if wants("volume") {
            out.insert("volume".into(), endpoint.volume()?.into());
        }
        if wants("mute") {
            out.insert("mute".into(), endpoint.muted()?.into());
        }
    }
    if wants("masterPeakValue") {
        let meter: IAudioMeterInformation =
            unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(failed)?;
        let peak = unsafe { meter.GetPeakValue() }.map_err(failed)?;
        out.insert("masterPeakValue".into(), peak.into());
    }
    if wants("isPlaying") {
        out.insert("isPlaying".into(), playing(&device)?.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    struct MockVolume {
        level: Cell<f32>,
        mute: Cell<bool>,
        writes: Cell<usize>,
    }
    impl VolumeControl for MockVolume {
        fn muted(&self) -> Result<bool> {
            Ok(self.mute.get())
        }
        fn set_muted(&self, on: bool) -> Result<()> {
            self.mute.set(on);
            self.writes.set(self.writes.get() + 1);
            Ok(())
        }
        fn volume(&self) -> Result<f32> {
            Ok(self.level.get())
        }
        fn set_volume(&self, level: f32) -> Result<()> {
            self.level.set(level);
            self.writes.set(self.writes.get() + 1);
            Ok(())
        }
    }
    fn parse(args: Value) -> Result<Operation> {
        Operation::parse(args.as_object().unwrap())
    }

    #[test]
    fn output_input_and_selection_require_no_com() {
        assert_eq!(
            parse(json!({})).unwrap(),
            Operation::List {
                input: false,
                all: false
            }
        );
        assert_eq!(
            parse(json!({"operation":"GetInputDeviceList","returnall":"True"})).unwrap(),
            Operation::List {
                input: true,
                all: true
            }
        );
        assert_eq!(
            parse(json!({"operation":"GetInputDefaultDevice"})).unwrap(),
            Operation::Inspect(Target::Default { input: true })
        );
        assert_eq!(
            parse(json!({"operation":"GetDeviceById","id":"mock-id"})).unwrap(),
            Operation::Inspect(Target::Id("mock-id".into()))
        );
        let list = list_result(&[Info {
            id: "mock-id".into(),
            name: "耳机 | 测试".into(),
            icon: "test.ico".into(),
            state: "Active",
        }]);
        let line = list["deviceList"][0].as_str().unwrap();
        assert_eq!(
            line,
            "[icon:test.ico]耳机 | 测试(状态: Active, ID: mock-id)|mock-id"
        );
        assert_eq!(line.rsplit_once('|').unwrap().1, "mock-id");
        assert_eq!(list["deviceObjectList"][0]["id"], "mock-id");
        assert_eq!(list_result(&[])["deviceList"], json!([]));
    }

    #[test]
    fn mock_volume_and_mute_toggle_target_default_render_or_specific_device() {
        let fake = MockVolume::default();
        let query = parse(json!({"operation":"GetOutputDefaultDevice"})).unwrap();
        apply(&fake, &query).unwrap();
        assert_eq!(fake.writes.get(), 0);
        for (v, expected) in [(json!(0), 0.0), (json!("0.62"), 0.62), (json!(1), 1.0)] {
            let op = parse(json!({"operation":"SetDeviceVolume","volume":v})).unwrap();
            assert_eq!(
                op,
                Operation::Volume(Target::Default { input: false }, expected)
            );
            apply(&fake, &op).unwrap();
            assert_eq!(fake.volume().unwrap(), expected);
        }
        for (setting, expected) in [
            (json!(true), true),
            (json!("Toggle"), false),
            (json!("toggle"), true),
            (json!(false), false),
        ] {
            let op =
                parse(json!({"operation":"SetDeviceMute","id":"mock-id","mute":setting})).unwrap();
            assert!(matches!(&op,Operation::Mute(Target::Id(id),_) if id=="mock-id"));
            apply(&fake, &op).unwrap();
            assert_eq!(fake.muted().unwrap(), expected);
        }
        assert_eq!(fake.writes.get(), 7);
    }

    #[test]
    fn invalid_parameters_and_unsupported_device_changes_are_rejected() {
        for v in [
            json!(-0.1),
            json!(25),
            json!("NaN"),
            json!("0.4x"),
            json!("inf"),
        ] {
            assert!(parse(json!({"operation":"SetDeviceVolume","volume":v})).is_err());
        }
        for request in [
            json!({"operation":"GetDeviceById"}),
            json!({"operation":"GetInputDeviceList","returnall":"x"}),
            json!({"operation":"SetDeviceMute","mute":"unknown"}),
            json!({"operation":"GetDeviceById","id":"a\0b"}),
            json!({"operation":"SetDefaultDeviceById","id":"fake"}),
            json!({"operation":"ConnectBluetoothDevice"}),
        ] {
            assert!(parse(request).is_err());
        }
    }
}
