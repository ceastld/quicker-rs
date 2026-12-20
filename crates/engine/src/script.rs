//! 每个脚本使用新的 QuickJS 运行时。宿主只交付 JSON 副本，不注入模块加载器或系统句柄。
use crate::{Error, Event, Options, Result, Values, value::size};
use rquickjs::{Context, Function, Runtime};
use serde::Deserialize;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Output {
    code: i32,
    changes: Values,
    events: Vec<(String, String)>,
}
pub(crate) struct Outcome {
    pub code: i32,
    pub changes: Values,
    pub events: Vec<Event>,
}
const INIT: &str = r#"(function(values, parameter){
    const known = Object.hasOwn.bind(Object);
    const changes = Object.create(null), events = [];
    const encode = JSON.stringify.bind(JSON);
    function read(name) {
        if (name === 'quicker_in_param') return parameter;
        if (!known(values,name)) throw new Error('变量未声明');
        return values[name];
    }
    function write(name, value) {
        if (typeof name !== 'string' || !known(values,name)) throw new Error('不能写入未声明的变量');
        if (value===undefined || typeof value==='function') throw new Error('变量需要可序列化的值');
        values[name] = changes[name] = value;
        return 0;
    }
    function report(kind,text) {
        if (events.length >= 100) throw new Error('脚本事件过多');
        events.push([kind,String(text)]);
    }
    Object.assign(globalThis,{
        quickerGetVar:read,quickerSetVar:write,
        log:text=>report("log",text),alert:text=>report("alert",text)
    });
    return function(){
        if (typeof exec!=='function') throw new Error('需要定义 exec()');
        const n = exec();
        if (n!==undefined && !Number.isInteger(n)) throw new Error('exec 必须返回整数或不返回值');
        return encode({code:n===undefined?0:n,changes,events});
    }
})"#;

pub(crate) fn execute(
    source: &str,
    vars: &Values,
    param: &str,
    opts: &Options,
    start: Instant,
) -> Result<Outcome> {
    let limit = 8 * 1024 * 1024;
    if source.len() > 512 * 1024 || param.len() + vars.values().map(size).sum::<usize>() > limit {
        return Err(Error::new("LIMIT", "脚本超过 512 KiB 或输入超过 8 MiB"));
    }
    let stop = opts.cancel.clone();
    let available = opts
        .timeout
        .saturating_sub(start.elapsed())
        .min(Duration::from_secs(5));
    let begin = Instant::now();
    let runtime = Runtime::new().map_err(|_| Error::step("启动 JavaScript 失败"))?;
    runtime.set_memory_limit(32 * 1024 * 1024);
    runtime.set_max_stack_size(384 * 1024);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        stop.load(Ordering::Relaxed) || begin.elapsed() >= available
    })));
    let context = Context::full(&runtime).map_err(|_| Error::step("初始化 JavaScript 失败"))?;
    let raw =
        serde_json::to_vec(vars).map_err(|_| Error::step("变量无法转换为 JavaScript 数据"))?;
    let value = context.with(|ctx| -> rquickjs::Result<String> {
        let init: Function = ctx.eval(INIT)?;
        let finish: Function = init.call((ctx.json_parse(raw)?, param))?;
        ctx.eval::<(), _>(source.as_bytes())?;
        finish.call(())
    });
    if opts.cancel.load(Ordering::Relaxed) {
        return Err(Error::new("CANCELLED", "动作已取消"));
    }
    if begin.elapsed() >= available {
        return Err(Error::new("TIMEOUT", "JavaScript 执行超时"));
    }
    let raw =
        value.map_err(|_| Error::step("JavaScript 运行失败，请检查语法、变量和 exec() 返回值"))?;
    if raw.len() > limit {
        return Err(Error::new("LIMIT", "脚本结果超过 8 MiB"));
    }
    let out: Output = serde_json::from_str(&raw)
        .map_err(|_| Error::step("脚本结果必须是有效的 JSON 数据和 32 位整数返回码"))?;
    if out.events.len() > 100 {
        return Err(Error::new("LIMIT", "脚本报告过多事件"));
    }
    let events = out
        .events
        .into_iter()
        .map(|(kind, message)| {
            if kind == "log" {
                Event::Log { message }
            } else {
                Event::Notify {
                    title: "JavaScript".into(),
                    message,
                    level: "Info".into(),
                }
            }
        })
        .collect();
    Ok(Outcome {
        code: out.code,
        changes: out.changes,
        events,
    })
}
