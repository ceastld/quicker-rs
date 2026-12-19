function rows() {
  const result = [];
  function visit(block, prefix = "", depth = 0) {
    block.forEach((s, index) => {
      const path = prefix + (index + 1);
      result.push({ s, block, index, path, depth });
      if (s.ifSteps) visit(s.ifSteps, path + ".", depth + 1);
      if (s.elseSteps) visit(s.elseSteps, path + "·否则.", depth + 1);
    });
  }
  visit(body().steps);
  return result;
}
function library(query = "") {
  const filter = query.trim().toLowerCase();
  return (
    groups
      .map(([label, keys]) => {
        const matches = keys.filter((k) =>
          (label + specs[k][0] + k + (k === "listoperations" ? "去重排序" : ""))
            .toLowerCase()
            .includes(filter),
        );
        return matches.length
          ? `<section><h3>${label}</h3>${matches.map((k) => `<button data-add="${k}" draggable="true" title="添加${specs[k][0]}">${badge({ stepRunnerKey: k })}${specs[k][0]}${ico("plus", 16)}</button>`).join("")}</section>`
          : "";
      })
      .join("") || '<p class="empty">未找到匹配的步骤</p>'
  );
}
const pill = (v) => `<span class="pill">${esc(v)}</span>`;
function sketch(s) {
  const p = s.inputParams || {},
    o = s.outputParams || {};
  const src = p.list ?? p.data ?? p.text ?? p.return ?? p.content ?? p.input;
  const to = unwrap(o.output ?? o.value ?? o.matches);
  let from = src?.varKey ? pill(src.varKey) : "";
  if (op(s) === "if") return `<code>${esc(String(unwrap(p.condition)).replace(/^\$=/, ""))}</code>`;
  if (op(s) === "repeat") return `重复 ${esc(unwrap(p.count))} 次`;
  if (op(s) === "notify") return esc(String(unwrap(p.msg) || "").replace(/^\$\$/, ""));
  if (op(s) === "log") return esc(unwrap(p.message));
  return from + (to ? ico("arrow", 14) + pill(to) : "") || esc(unwrap(src) || "");
}
function canvas() {
  const tree = rows();
  let i = 0;
  function block(steps) {
    return steps
      .map((s) => {
        const n = i++,
          r = tree[n],
          active = n === selected;
        const hasBranch = ["if", "repeat", "group", "each", "simpleif"].includes(op(s));
        const branch = (key, label) => `<div class="nested">
       <div class="branchlabel">${label}<button data-branch="${n}:${key}" aria-label="在${label}内添加步骤" title="添加到${label}">${ico("plus", 14)}</button></div>
       ${block(s[key] || [])}</div>`;
        return `<div class="flowrow">
       <button draggable="true" data-row="${n}" aria-pressed="${active}" class="node ${active ? "chosen" : ""} ${s.disabled || s.enabled === false ? "off" : ""}">
        <span class="idx">${num(n + 1)}</span>${badge(s)}<strong>${esc(title(s))}</strong>
        <span class="sketch">${sketch(s)}</span>${s.disabled || s.enabled === false ? "<small>已停用</small>" : ""}${ico("grip", 17)}
       </button>
       ${hasBranch ? branch("ifSteps", op(s) === "if" ? "条件成立" : "执行步骤") : ""}
       ${s.elseSteps?.length ? branch("elseSteps", "否则") : ""}
       </div>`;
      })
      .join("");
  }
  return `<div class="pipeline">${block(body().steps)}<button data-do="append" class="append">${ico("plus", 16)}添加步骤</button></div>`;
}
const options = (items, current) =>
  Object.entries(items)
    .map(
      ([k, v]) =>
        `<option value="${esc(k)}" ${String(current) === k ? "selected" : ""}>${esc(v)}</option>`,
    )
    .join("");
function field(s, key, [label, def, choices], out = false) {
  const entry = out ? s.outputParams?.[key] : (s.inputParams?.[key] ?? def);
  const v = unwrap(entry);
  const attrs = `data-field="${esc(key)}" data-direction="${out ? "out" : "in"}"`;
  const vars = Object.fromEntries(
    body().variables.map((x) => [x.key, x.key + "  ·  " + (kinds[x.type] || "通用")]),
  );
  let control;
  if (out || entry?.varKey) {
    control = `<select ${attrs} data-var="1">${out ? '<option value="">不保存</option>' : ""}${v && !Object.hasOwn(vars, v) ? options({ [v]: v + "（未声明）" }, v) : ""}${options(vars, v)}</select>`;
  } else if (choices) {
    control = `<select ${attrs}>${options(choices, v)}</select>`;
  } else if (typeof def === "boolean") {
    return `<label class="toggle">${label}<input type="checkbox" ${attrs} ${v ? "checked" : ""}></label>`;
  } else if (typeof def === "number") {
    control = `<input type="number" ${attrs} value="${esc(v)}">`;
  } else {
    const text = key === "separator" ? String(v).replace(/\r/g, "\\r").replace(/\n/g, "\\n") : v;
    control = `<textarea rows="${key === "pattern" || key === "condition" ? 2 : 1}" ${attrs} spellcheck="false">${esc(text)}</textarea>`;
  }
  const toggle = out
    ? btn("addvar", "plus", "新建变量")
    : choices || typeof def === "number"
      ? ""
      : `<button class="link" data-kind="${esc(key)}">${entry?.varKey ? "改为文本" : "选择变量"}</button>`;
  return `<div class="field"><div class="field-title"><label for="f-${out}-${key}">${label}</label>${toggle}</div>${control.replace("data-field=", `id="f-${out}-${key}" data-field=`)}${key === "separator" ? "<small>用 \\n 表示换行，\\r\\n 表示 Windows 换行</small>" : ""}</div>`;
}
function props() {
  const r = rows()[selected];
  const tabs = `<div class="tabs"><button data-do="props" class="${!varsTab ? "active" : ""}">步骤属性</button><button data-do="vars" class="${varsTab ? "active" : ""}">变量 <small>${body().variables.length}</small></button></div>`;
  if (varsTab)
    return (
      tabs +
      `<div class="inspector">${body()
        .variables.map(
          (v, n) =>
            `<div class="varitem">${ico("variable")}<b>${esc(v.key)}</b><small>${esc(kinds[v.type] || v.type)} ${v.isOutput ? " · 输出" : ""}</small>${btn("var-" + n, "write", "编辑变量")}</div>`,
        )
        .join("")}<button class="outline wide" data-do="addvar">${ico("plus")}新建变量</button></div>`
    );
  if (!r) return tabs + '<p class="empty">从步骤库添加一个步骤</p>';
  const { s, block, index } = r,
    [name, , , inputs, outputs] = spec(s);
  const fields = Object.entries(inputs)
    .map(([key, d]) => field(s, key, d))
    .join("");
  return (
    tabs +
    `<div class="inspector">
   <div class="propname">${badge(s)}<div><h2>${esc(name)}</h2><small>${esc(s.stepRunnerKey)}</small></div><label title="启用步骤"><input aria-label="启用步骤" type="checkbox" id="enabled" ${!s.disabled && s.enabled !== false ? "checked" : ""}></label></div>
   ${fields ? "<h3>输入参数</h3>" + fields : ""}
   ${
     outputs
       ? "<h3>输出变量</h3>" +
         Object.entries(outputs)
           .map(([k, d]) => field(s, k, d, true))
           .join("")
       : ""
   }
   ${op(s) === "if" ? '<button class="outline wide" data-branch="' + selected + ':elseSteps">添加到否则分支</button>' : ""}
   <div class="stepbar">${btn("up", "up", "上移步骤", index === 0)}${btn("down", "down", "下移步骤", index === block.length - 1)}${btn("duplicate", "copy", "复制步骤")}${btn("stepjson", "code", "编辑步骤 JSON")}${btn("delete", "trash", "删除步骤")}</div>
 </div>`
  );
}
function designer() {
  return `<aside class="library"><h2>步骤库</h2><label class="search">${ico("search", 17)}<input type="search" placeholder="搜索步骤" aria-label="搜索步骤" id="query" value="${esc(query)}"><kbd>/</kbd></label><div id="items">${library(query)}</div></aside>
 <section class="board">
  <div class="toolbar"><button data-do="rename" title="修改动作名称"><h2>${esc(actionName())}</h2>${ico("write", 15)}</button><small>${rows().length} 个步骤</small><div class="spacer"></div>
  ${btn("undo", "undo", "撤销 (Ctrl+Z)", !past.length)}${btn("redo", "redo", "重做 (Ctrl+Y)", !future.length)}<span class="divider"></span><button data-do="json">${ico("code", 17)} JSON</button></div>
  <div id="canvas">${canvas()}</div></section>
 <aside class="side">${props()}</aside>`;
}
function add(key, where) {
  const s = { stepRunnerKey: "sys:" + key, inputParams: {}, outputParams: {} };
  const [, , , inputs, outputs] = specs[key];
  change(() => {
    const vars = body().variables;
    const ensure = (name, type) => {
      if (!vars.some((v) => v.key === name)) vars.push({ key: name, type });
      return name;
    };
    for (const [k, [, v]] of Object.entries(inputs)) {
      if (v?.varKey) {
        const type = k === "list" ? 4 : 0;
        const name = vars.find((x) => x.key === v.varKey)?.key || vars.find((x) => x.type === type)?.key;
        s.inputParams[k] = V(name || ensure(v.varKey, type));
      } else s.inputParams[k] = v;
    }
    for (const [k, [, type, name]] of Object.entries(outputs || {}))
      s.outputParams[k] = ensure(name, type);
    if (key === "if") {
      ensure("行数", 12);
      s.ifSteps = [];
    }
    if (key === "repeat") s.ifSteps = [];
    insert(s, where);
  });
}
function insert(s, where) {
  if (where?.branch) {
    const parent = where.parent;
    (parent[where.branch] ??= []).push(s);
  } else if (where?.block) {
    where.block.splice(where.index + (where.before ? 0 : 1), 0, s);
  } else body().steps.push(s);
  focusStep(s);
}
function focusStep(s) {
  selected = rows().findIndex((r) => r.s === s);
  varsTab = false;
  requestAnimationFrame(() => $(".chosen")?.scrollIntoView({ block: "nearest" }));
}
function editField(el) {
  const s = rows()[selected]?.s;
  if (!s) return;
  const k = el.dataset.field;
  let value = el.type === "checkbox" ? el.checked : el.type === "number" ? Number(el.value) : el.value;
  if (k === "separator" && !el.dataset.var && !s.inputParams?.escapeSeparator)
    value = value.replace(/\\r/g, "\r").replace(/\\n/g, "\n");
  change(() => {
    if (el.id === "enabled") {
      s.disabled = !el.checked;
      delete s.enabled;
    } else if (el.dataset.direction === "out") (s.outputParams ??= {})[k] = value;
    else (s.inputParams ??= {})[k] = el.dataset.var ? V(value) : value;
  }, true);
}
