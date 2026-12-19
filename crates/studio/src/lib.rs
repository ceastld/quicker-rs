#![cfg(any(target_arch = "wasm32", test))]
//! 离线设计器只使用内存宿主。输入、剪贴板和事件不会发往桌面。
use quicker_engine::{
    Engine, Error, Event, Host, MemoryHost, Options, Program, Result, Trace, Value, Values,
};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Request {
    action: Value,
    selection: String,
    clipboard: String,
    param: String,
    inputs: Values,
}

#[derive(Default)]
struct Inspector {
    memory: MemoryHost,
    frames: Vec<Value>,
    bytes: usize,
}

impl Host for Inspector {
    fn selection(&mut self) -> Result<String> {
        self.memory.selection()
    }
    fn clipboard(&mut self) -> Result<String> {
        self.memory.clipboard()
    }
    fn emit(&mut self, event: &Event) -> Result<()> {
        self.memory.emit(event)
    }

    fn after_step(&mut self, step: &Trace, inputs: &Values, vars: &Values, error: Option<&Error>) {
        let mut frame = serde_json::to_value(step).unwrap();
        frame["error"] = json!(error);
        // 有界地保留快照，超过预算后仍保留步骤位置。
        let mut scratch = vec![0; (2_097_152 - self.bytes).min(65_536)];
        let available = scratch.len();
        let mut sink = &mut scratch[..];
        if serde_json::to_writer(&mut sink, &(inputs, vars)).is_ok() {
            self.bytes += available - sink.len();
            frame["inputs"] = json!(inputs);
            frame["vars"] = json!(vars);
        }
        self.frames.push(frame);
    }
}

fn run(req: Request, host: &mut Inspector) -> Result<quicker_engine::Report> {
    let mut engine = Engine::new();
    engine.register("preview", Program::compile(&req.action.to_string())?)?;
    engine.check("preview", false)?;
    host.memory.selection = Some(req.selection);
    host.memory.clipboard = Some(req.clipboard);
    let options = Options {
        inputs: req.inputs,
        param: req.param,
        trace: true,
        max_steps: 1000,
        max_depth: 16,
        timeout: Duration::from_secs(10),
        ..Options::default()
    };
    engine.run("preview", &options, host)
}

fn preview(input: &[u8]) -> Value {
    let mut host = Inspector::default();
    let mut response = match serde_json::from_slice(input)
        .map_err(|e| Error::new("JSON", e.to_string()))
        .and_then(|req| run(req, &mut host))
    {
        Ok(mut report) => {
            report.trace.clear();
            let mut data = serde_json::to_value(report).unwrap();
            data["ok"] = true.into();
            data
        }
        Err(error) => json!({"ok":false,"error":error}),
    };
    host.frames
        .sort_unstable_by_key(|frame| frame["step"].as_u64());
    response["frames"] = Value::Array(host.frames);
    response
}

// 每个 Web Worker 实例持有自己的请求和响应缓冲区。JS 在调用下一次导出函数前复制数据。
#[cfg(target_arch = "wasm32")]
mod browser {
    use std::cell::RefCell;
    thread_local! { static IO: RefCell<Vec<u8>> = const { RefCell::new(vec![]) }; }
    #[unsafe(no_mangle)]
    pub fn prepare(length: usize) -> *mut u8 {
        IO.with_borrow_mut(|data| {
            data.resize(length, 0);
            data.as_mut_ptr()
        })
    }
    #[unsafe(no_mangle)]
    pub fn execute() -> *const u8 {
        IO.with_borrow_mut(|data| {
            *data = serde_json::to_vec(&super::preview(data)).unwrap();
            data.as_ptr()
        })
    }
    #[unsafe(no_mangle)]
    pub fn output_size() -> usize {
        IO.with_borrow(Vec::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        serde_json::from_str(include_str!("../../engine/examples/clean-lines.json")).unwrap()
    }
    #[test]
    fn frames_follow_entry_order_and_keep_intermediate_values() {
        let input = json!({"action":example(),"selection":"A\nB\nA"});
        let out = preview(&serde_json::to_vec(&input).unwrap());
        assert_eq!(out["returnValue"], "A\r\nB");
        assert_eq!(out["frames"][2]["inputs"]["list"], json!(["A", "B", "A"]));
        assert_eq!(out["frames"][2]["vars"]["去重"], json!(["A", "B"]));
        assert_eq!(out["frames"][2]["vars"]["结果"], "");
        assert_eq!(out["frames"][3]["path"], "4");
        assert_eq!(out["frames"][4]["path"], "4.1");
        assert_eq!(out["frames"][7]["inputs"]["return"], "A\r\nB");
    }
    #[test]
    fn retain_frames_on_error() {
        let mut action = example();
        action["operationPayload"]["steps"][2]["inputParams"]["type"] = json!("invalid");
        let out = preview(&serde_json::to_vec(&json!({"action":action,"selection":"A"})).unwrap());
        assert_eq!(out["ok"], false);
        assert_eq!(out["frames"].as_array().unwrap().len(), 3);
        assert_eq!(out["error"]["path"], "3");
        assert_eq!(out["frames"][2]["error"]["code"], "STEP_FAILED");
    }
}
