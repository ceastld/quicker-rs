function rows(scope = body()) {
  const result = [];
  function visit(block, prefix = "", depth = 0) {
    block.forEach((s, index) => {
      const path = prefix + (index + 1);
      result.push({ s, block, index, path, depth });
      if (s.ifSteps) visit(s.ifSteps, path + ".", depth + 1);
      if (s.elseSteps) visit(s.elseSteps, path + "·否则.", depth + 1);
    });
  }
  visit(scope.steps);
  return result;
}
function library(query = "") {
  const filter = query.trim().toLowerCase().replace(/^sys:/, "");
  return (
    groups
      .map(([label, keys]) => {
        const matches = keys.filter((k) =>
          (
            label +
            specs[k][0] +
            k +
            (desktopOnly.has(k) ? "本地" : "") +
            (k === "listoperations" ? "去重排序" : "")
          )
            .toLowerCase()
            .includes(filter),
        );
        return matches.length
          ? `<section><h3>${label}</h3>${matches.map((k) => `<button data-add="${k}" draggable="true" title="添加${specs[k][0]}">${badge({ stepRunnerKey: k })}${specs[k][0]}${desktopOnly.has(k) ? '<small aria-hidden="true" class="native">本地</small>' : ""}${ico("plus", 16)}</button>`).join("")}</section>`
          : "";
      })
      .join("") || '<p class="empty">未找到匹配的步骤</p>'
  );
}
const pill = (v) => `<span class="pill">${esc(v)}</span>`;
function sketch(s) {
  const p = Object.fromEntries(Object.entries(s.inputParams || {}).map(([k, v]) => [
    k.toLowerCase().replace(/\.var$/, ""), compactRef(k) ? V(v) : v,
  ]));
  const o = s.outputParams || {};
  const src = p.list ?? p.data ?? p.text ?? p.return ?? p.content ?? p.input;
  const to = unwrap(
    param(o, "output") ?? param(o, "value") ?? param(o, "matches") ??
      Object.entries(o).find(([key]) => outputApplies(s, key))?.[1],
  );
  const mode = spec(s)[3].operation?.[2]?.[unwrap(p.operation)];
  const from = src?.varKey ? pill(src.varKey) : typeof mode === "string" ? esc(mode) : "";
  if (op(s) === "subprogram") return esc(findProgram(callKey(s))?.name || "选择子程序");
  if (op(s) === "comment") return esc(unwrap(p.note));
  if (["if", "simpleif"].includes(op(s)))
    return `<code>${esc(String(unwrap(p.condition)).replace(/^\$=/, ""))}</code>`;
  if (op(s) === "repeat") return `重复 ${esc(unwrap(p.count))} 次`;
  if (op(s) === "notify") return esc(String(unwrap(p.msg) || "").replace(/^\$\$/, ""));
  if (op(s) === "log") return esc(unwrap(p.message));
  return (
    from + (to ? ico("arrow", 14) + pill(to) : "") ||
    esc(unwrap(src ?? p.path ?? p.prompt ?? p.title ?? p.expression ?? p.url ?? p.type) || "")
  );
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
       ${op(s) === "if" || s.elseSteps?.length ? branch("elseSteps", "否则") : ""}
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
  label = esc(label);
  const entry = out ? param(s.outputParams, key) : (param(s.inputParams, key) ?? def);
  const v = unwrap(entry);
  const missing =
    (out || entry?.varKey) &&
    v &&
    !body().variables.some((x) => x.key === v) &&
    !["quicker_in_param", "[cliptext]"].includes(v);
  const attrs = `data-field="${esc(key)}" data-direction="${out ? "out" : "in"}"`;
  const vars = Object.fromEntries(
    body().variables.map((x) => [x.key, x.key + "  ·  " + (kinds[x.type] || "通用")]),
  );
  let control;
  if (out || entry?.varKey) {
    control = `<select ${attrs} data-var="1">${out ? '<option value="">不保存</option>' : ""}${v && !Object.hasOwn(vars, v) ? options({ [v]: v + "（未声明）" }, v) : ""}${options(vars, v)}</select>`;
  } else if (choices) {
    control = `<select ${attrs}>${v && !Object.hasOwn(choices, v) ? options({ [v]: v }, v) : ""}${options(choices, v)}</select>`;
  } else if (typeof def === "boolean") {
    return `<label class="toggle">${label}<input type="checkbox" ${attrs} ${/^(1|true)$/i.test(String(v)) ? "checked" : ""}></label>`;
  } else if (typeof def === "number") {
    control = `<input type="number" step="any" ${attrs} value="${esc(v)}">`;
  } else {
    const text =
      key === "separator" ? String(v).replace(/\r/g, "\\r").replace(/\n/g, "\\n") : readable(v);
    control = `<textarea rows="${key === "script" || op(s) === "inputscript" ? 8 : ["pattern", "condition", "items", "content", "sql", "body", "formDef", "formForDictDef", "dynamicFormForDictDef", "menuData", "note", "question", "prompt", "text", "instructions", "jsonSchema", "categories", "systemPrompt", "pdfSource", "readDataMap", "replacePrefixSuffix"].includes(key) ? 3 : 1}" ${attrs} spellcheck="false">${esc(text)}</textarea>`;
  }
  const create = `<button data-bind="${esc(key)}" data-out="${out ? 1 : 0}" title="新建并绑定变量" aria-label="新建并绑定变量 · ${label}">${ico("plus", 16)}</button>`;
  const toggle = out
    ? create
    : choices
      ? ""
      : `<button class="link" data-kind="${esc(key)}">${entry?.varKey ? "改为常量" : "选择变量"}</button>${entry?.varKey ? create : ""}`;
  return `<div class="field"><div class="field-title"><label for="f-${out}-${esc(key)}">${label}</label>${toggle}</div>${control.replace("data-field=", `id="f-${out}-${esc(key)}" data-field=`)}${missing ? '<small class="invalid">变量未声明，请重新绑定或新建。</small>' : ""}${key === "separator" ? "<small>用 \\n 表示换行，\\r\\n 表示 Windows 换行</small>" : ""}</div>`;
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
            `<div class="varitem">${ico("variable")}<b>${esc(v.key)}</b><small>${esc(kinds[v.type] || v.type)} ${v.isInput ? " · 输入" : ""}${v.isOutput ? " · 输出" : ""}</small>${btn("var-" + n, "write", "编辑变量")}</div>`,
        )
        .join("")}<button class="outline wide" data-do="addvar">${ico("plus")}新建变量</button></div>`
    );
  if (!r) return tabs + '<p class="empty">从步骤库添加一个步骤</p>';
  const { s, block, index } = r,
    [name, , , inputs, outputs] = spec(s);
  const fields = Object.entries(inputs)
    .filter(([key]) => applies(s, key))
    .map(([key, d]) => field(s, key, d))
    .join("");
  return (
    tabs +
    `<div class="inspector">
   <div class="propname">${badge(s)}<div><h2>${esc(name)}</h2><small>${esc(s.stepRunnerKey)}</small></div><label title="启用步骤"><input aria-label="启用步骤" type="checkbox" id="enabled" ${!s.disabled && s.enabled !== false ? "checked" : ""}></label></div>
   ${desktopOnly.has(op(s)) ? `<div class="native-note">${ico("shield", 16)}需要本地执行。浏览器仅支持编辑和导出此步骤。</div>` : ""}
   ${op(s) === "subprogram" && !programs().length ? '<button data-do="newSub" class="outline wide">新建子程序</button>' : ""}
   ${instructions[op(s)] ? `<small class="hint">${esc(instructions[op(s)])}</small>` : ""}
   ${fields ? "<h3>输入参数</h3>" + fields : ""}
   ${
     outputs && Object.keys(outputs).length
       ? "<h3>输出变量</h3>" +
         Object.entries(outputs)
           .filter(([k]) => outputApplies(s, k))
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
  ${scopeToolbar()}<div id="canvas">${canvas()}</div></section>
 <aside class="side">${props()}</aside>`;
}
function add(key, where) {
  const s = { stepRunnerKey: "sys:" + key, inputParams: {}, outputParams: {} };
  const [, , , inputs, outputs] = specs[key];
  change(() => {
    const vars = body().variables;
    const ensure = (name, type) => {
      let candidate = name;
      for (let n = 2; ; n++) {
        const existing = vars.find((v) => v.key === candidate);
        if (!existing) {
          vars.push({ key: candidate, type });
          return candidate;
        }
        if (existing.type === type) return candidate;
        candidate = name + n;
      }
    };
    for (const [k, def] of Object.entries(inputs)) {
      const v = def[1];
      if (v?.varKey) {
        const prev =
          key === "excelreadwrite"
            ? null
            : key === "aivision"
              ? vars.findLast((x) => x.type === 99 && x.key.includes("图片"))
              : suggestedVariable(def);
        const choice = key === "stop" ? vars.find((x) => x.key === "结果") || vars.at(-1) : prev;
        s.inputParams[k] = V(choice?.key || ensure(v.varKey, variableType(def)));
      } else if (k === "subProgram")
        s.inputParams[k] = programs().length ? programKey(programs()[0]) : "";
      else s.inputParams[k] = v;
    }
    for (const [k, [, type, name]] of Object.entries(outputs || {}))
      if (name) s.outputParams[k] = ensure(name, type);
    if (key === "if") {
      const boolean = vars.find((v) => v.type === 2);
      if (boolean) s.inputParams.condition = V(boolean.key);
      else if (!vars.some((v) => v.key === "行数")) s.inputParams.condition = "$=true";
    }
    if (key === "form") ensure("姓名", 0);
    if (key === "ai") s.inputParams.modelSource = "global";
    if (["if", "repeat", "group", "simpleif", "each"].includes(key)) s.ifSteps = [];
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
  let value = el.type === "checkbox" ? el.checked : el.value;
  if (el.type === "number") {
    try {
      value = parseDocument(el.value || "0");
    } catch (error) {
      el.value = String(unwrap(param(s.inputParams, k)) ?? "");
      return toast(error.message);
    }
  }
  if (k === "separator" && !el.dataset.var && !unwrap(param(s.inputParams, "escapeSeparator")))
    value = value.replace(/\\r/g, "\r").replace(/\\n/g, "\n");
  change(
    () => {
      if (el.id === "enabled") {
        s.disabled = !el.checked;
        delete s.enabled;
      } else if (k === "subProgram") {
        s.inputParams = { subProgram: value };
        s.outputParams = {};
        delete s.subProgram;
      } else {
        const out = el.dataset.direction === "out";
        setParam(s, k, !out && el.dataset.var ? V(value) : value, out);
      }
    },
    k !== "subProgram" && k !== fieldModes[op(s)]?.[0] && !(op(s) === "pdf" && k === "pageSize"),
    el.matches("textarea") ? el : undefined,
  );
}
