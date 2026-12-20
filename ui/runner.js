let worker,
  running = false,
  timer,
  report = null,
  current = -1,
  inputTab = "selection";
const examples = {
  selection: "设计评审\n接口联调\n设计评审\n\n回归测试\n更新文档\n接口联调",
  clipboard: "会议纪要\n会议纪要\n待办事项",
  param: "",
  inputs: "{}",
};
let data = { ...examples };
const readable = (v) => (v == null ? "" : typeof v === "object" ? documentJSON(v, 2) : String(v));
const brief = (v) =>
  Array.isArray(v)
    ? v.length + " 项"
    : v == null
      ? ""
      : typeof v === "object"
        ? "对象"
        : String(v).replace(/\r?\n/g, " ↵ ");
const eventTitle = {
  clipboard: "写入剪贴板",
  notify: "显示通知",
  log: "记录日志",
  sendKeys: "发送按键",
  openUrl: "打开网址",
  output: "输出文本",
};
function boot() {
  const url = URL.createObjectURL(new Blob([$("#worker").textContent], { type: "text/javascript" }));
  worker = new Worker(url);
  URL.revokeObjectURL(url);
  worker.onmessage = ({ data }) => {
    try {
      finish(data.json ? { ...parseDocument(data.json), ms: data.ms, virtual: data.virtual } : data);
    } catch (error) {
      finish({ ok: false, error: { message: error.message }, frames: [] });
    }
  };
  worker.onerror = () =>
    finish({
      ok: false,
      error: { message: "当前浏览器无法启动 WebAssembly，请用 Edge 或 Chrome 打开。" },
      frames: [],
    });
  worker.postMessage($("#wasm").textContent);
}
function finish(value) {
  clearTimeout(timer);
  running = false;
  report = value;
  current = -1;
  if (mode === "execute") render();
}
function cancel(message = "已停止执行") {
  worker?.terminate();
  worker = null;
  finish({ ok: false, error: { message }, frames: [] });
}
function run() {
  if (running) return cancel();
  mode = "execute";
  report = null;
  current = -1;
  running = true;
  render();
  try {
    const inputs = parseDocument(data.inputs || "{}");
    if (!inputs || Array.isArray(inputs) || typeof inputs !== "object")
      throw Error("输入变量需填写 JSON 对象");
    if (!worker) boot();
    timer = setTimeout(() => cancel("执行超过 12 秒，已终止工作线程"), 12000);
    worker.postMessage({ request: documentJSON({ ...data, inputs, action }) });
  } catch (e) {
    finish({ ok: false, error: { message: e.message }, frames: [] });
  }
}
function stepFor(f) {
  const node = rows(programs()[runnerScope(f)] ?? rootBody()).find((r) => r.path === f.path)?.s;
  return node?.stepRunnerKey === f.runner ? node : { stepRunnerKey: f.runner };
}
function summary(f) {
  const s = stepFor(f);
  if (f.error) return esc(f.error.message);
  if (!f.vars) return "快照已省略";
  if (op(s) === "if")
    return /^(1|true)$/i.test(String(f.inputs.condition).trim()) ? "条件成立" : "条件不成立";
  if (op(s) === "stop") return "返回结果";
  if (op(s) === "writeclipboard") return "已模拟写入";
  if (op(s) === "notify") return esc(f.inputs.msg);
  const dest = unwrap(Object.values(s.outputParams || {})[0]);
  if (dest && Object.hasOwn(f.vars, dest)) {
    const value = f.vars[dest];
    if (Array.isArray(value) && Array.isArray(f.inputs.list))
      return f.inputs.list.length + " 项 " + ico("arrow", 14) + " " + value.length + " 项";
    return (
      pill(dest) +
      esc(
        Array.isArray(value)
          ? brief(value)
          : typeof value === "string"
            ? value.length + " 字符"
            : brief(value),
      )
    );
  }
  return "完成";
}
function inputPanel() {
  const tabs = { selection: "选区", clipboard: "剪贴板", param: "参数", inputs: "变量" };
  return `<aside class="inputpanel"><div class="heading"><h2>运行输入</h2>${btn("resetinput", "reset", "重置此项输入")}</div>
   <div class="switch">${Object.entries(tabs)
     .map(
       ([key, name]) =>
         `<button data-input="${key}" class="${inputTab === key ? "active" : ""}">${name}</button>`,
     )
     .join("")}</div>
   <label for="testinput">${{ selection: "模拟选中文本", clipboard: "模拟剪贴板文本", param: "动作参数", inputs: "输入变量（JSON 对象）" }[inputTab]}</label>
   <textarea id="testinput" spellcheck="false" ${running ? "readonly" : ""} placeholder="输入测试数据">${esc(data[inputTab])}</textarea>
   <div class="linecount"><small id="lines">${countInput()}</small><button class="link" data-do="clear">清空</button></div>
   <div class="safety">${ico("shield", 18)}<div><b>本地模拟运行</b><p>输入只在页面内处理。剪贴板、通知和按键仅模拟。标有“本地”的步骤需导出到本地运行。</p></div></div>
   </aside>`;
}
function countInput() {
  const v = data[inputTab];
  return (v ? v.split(/\r?\n/).length : 0) + " 行 · " + v.length + " 字符";
}
function timeline() {
  const frames = report?.frames || [],
    err = report?.error;
  const status = running
    ? "正在运行"
    : !report
      ? "等待运行"
      : err
        ? "运行失败"
        : report.warnings?.length
          ? "完成，有警告"
          : "运行成功";
  const elapsed = report?.ms < 0.1 ? "< 0.1" : report?.ms?.toFixed(2);
  return `<section class="execution">
 <div class="toolbar"><h2>${esc(actionName())}</h2><div class="spacer"></div><button data-do="design">${ico("write", 16)}编辑动作</button></div>
 <div class="timeline">
 <div class="summary ${err ? "bad" : !report ? "idle" : ""}"><span class="resultIcon">${ico(err ? "warn" : report ? "check" : "clock", 21)}</span><div><h2>${status}</h2>
 <small>${report ? "已执行 " + frames.length + " 步" + (report.events ? " · " + report.events.length + " 个事件" : "") : "点击运行或按 F5"}</small></div><div class="spacer"></div>
 ${elapsed ? `<div class="elapsed">${ico("clock", 16)} ${esc(elapsed)} ms</div>` : ""}</div>
 ${err ? `<div class="errorbox" role="alert">${err.scope ? esc(err.scope) + " · " : ""}${err.path ? "步骤 " + esc(err.path) + " · " : ""}${esc(err.message)}${err.code === "PERMISSION" ? " 此步骤需要本地宿主，请导出动作后运行。" : ""} <button class="link" data-do="fix">回到设计器</button></div>` : ""}
 ${report?.virtual ? `<p>已模拟等待 ${Math.round(report.virtual)} ms</p>` : ""}
 <div class="heading"><h2>执行轨迹</h2><small>${frames.length ? "点击步骤查看快照" : ""}</small></div>
 ${frames
   .map(
     (f, n) => `<button class="trace ${n === current ? "chosen" : ""}" data-frame="${n}">
  <span class="check ${f.error ? "fail" : ""}">${ico(f.error ? "warn" : "check", 14)}</span><span class="idx">${num(n + 1)}</span>
  ${badge(stepFor(f))}<b>${esc(title(stepFor(f)))}</b><span class="sketch">${summary(f)}</span>${ico("next", 15)}</button>`,
   )
   .join("")}
 ${!report ? '<p class="empty">运行后可在这里检查每个步骤的输入与变量。</p>' : ""}
 </div></section>`;
}
function valuesTable(vars, labels = {}) {
  return Object.entries(vars || {})
    .map(
      ([k, v]) =>
        `<details><summary>${ico("next", 13)}<b>${esc(Object.hasOwn(labels, k) ? labels[k] : k)}</b><span>${esc(brief(v) || "空")}</span></summary><pre>${esc(readable(v))}</pre></details>`,
    )
    .join("");
}
function resultPanel() {
  const f = report?.frames[current];
  if (f) {
    const s = stepFor(f);
    const inputs = Object.fromEntries(
      Object.entries(spec(s)[3]).map(([k, [label]]) => [k.toLowerCase(), label]),
    );
    return `<aside class="outputPanel"><div class="heading"><button data-do="all" class="link">${ico("prev", 15)}全部结果</button>
  <div class="actions">${btn("prev", "prev", "上一步", current <= 0)}${btn("next", "next", "下一步", current >= report.frames.length - 1)}</div></div>
  <div class="propname">${badge(s)}<div><h2>${esc(title(s))}</h2><small>${f.scope ? esc(f.scope) + " · " : ""}步骤 ${esc(f.path)} · ${esc(f.runner)}</small></div></div>
  ${f.error ? `<p class="errorbox">${esc(f.error.message)}</p>` : ""}
  ${!f.vars ? "<p>快照超过大小限制，已省略。</p>" : `<h3>实际输入</h3>${valuesTable(f.inputs, inputs) || "<small>无输入参数</small>"}<h3>步骤完成时的变量</h3>${valuesTable(f.vars)}`}
  <button data-do="editstep" class="outline wide">${ico("write", 16)}编辑此步骤</button></aside>`;
  }
  if (!report?.ok)
    return '<aside class="outputPanel"><h2>运行结果</h2><p class="empty">完成后显示返回值、变量和事件</p></aside>';
  const result = report.returnValue ?? report.outputs;
  const events = report.events
    .map(
      (e) =>
        `<div class="event">${ico(e.kind === "clipboard" ? "clip" : e.kind === "notify" ? "bell" : "terminal", 17)}<div><b>${esc(eventTitle[e.kind] || e.kind)}</b><p>${esc(e.text ?? e.message ?? e.url ?? e.keys)}</p></div></div>`,
    )
    .join("");
  return `<aside class="outputPanel"><div class="heading"><h2>运行结果</h2><button data-do="copy" class="link">${ico("copy", 15)}复制</button></div>
  <h3>${report.returnValue == null ? "输出变量" : "返回值"}</h3><pre class="returned">${esc(readable(result))}</pre>
  <h3>最终变量 <small>${Object.keys(report.variables).length}</small></h3>${valuesTable(report.variables)}
  <h3>模拟事件 <small>${report.events.length}</small></h3>${events || "<small>无事件</small>"}</aside>`;
}
function runner() {
  return inputPanel() + timeline() + resultPanel();
}
