// 主流程与根级子程序共用步骤画布，变量按作用域独立声明。
let scopeIndex = -1;
const rootBody = () => action.operationPayload;
const programs = () => rootBody().subPrograms || [];
const programKey = (sub) => sub.id || sub.name;
function scopeToolbar() {
  return `<div class="scopebar">
    ${ico("flow", 16)}
    <select id="scope" aria-label="当前流程">
      <option value="-1">主流程</option>
      ${programs()
        .map(
          (sub, i) =>
            `<option value="${i}" ${i === scopeIndex ? "selected" : ""}>子程序 · ${esc(sub.name || sub.id)}</option>`,
        )
        .join("")}
    </select>
    ${scopeIndex >= 0 ? btn("renameSub", "write", "重命名子程序") + btn("deleteSub", "trash", "删除子程序") : ""}
    <div class="spacer"></div>
    <button data-do="newSub" class="link">${ico("plus", 15)}新建子程序</button>
  </div>`;
}
function switchScope(index) {
  scopeIndex = index;
  selected = body().steps.length ? 0 : -1;
  varsTab = false;
  render();
  $("#canvas").scrollTop = 0;
}
function callKey(step) {
  return unwrap(param(step.inputParams, "subProgram") ?? step.subProgram) || "";
}
function findProgram(key) {
  const id = String(key).toLowerCase();
  return programs().find((s) => [s.id, s.name].some((k) => k && k.toLowerCase() === id));
}
function visitCalls(sub, callback) {
  for (const owner of [rootBody(), ...programs()]) {
    for (const { s } of rows(owner)) {
      if (op(s) === "subprogram" && findProgram(callKey(s)) === sub) callback(s);
    }
  }
}
function editProgram(sub) {
  show(
    sub ? "重命名子程序" : "新建子程序",
    `<label>子程序名称<input id="subname" maxlength="80" required value="${esc(sub?.name)}" autocomplete="off" autofocus></label>
     <small>子程序有独立变量。在变量页勾选输入和输出，再从主流程添加“调用子程序”。</small>`,
    () => {
      const name = $("#subname").value.trim();
      if (
        !name ||
        name === rootBody().name ||
        name.startsWith("%%") ||
        programs().some((p) => p !== sub && (p.name || p.id).toLowerCase() === name.toLowerCase())
      )
        throw Error("请输入不重复的子程序名称");
      change(() => {
        if (sub) {
          visitCalls(sub, (step) => {
            if (step.subProgram != null && param(step.inputParams, "subProgram") == null)
              step.subProgram = sub.id || name;
            else setParam(step, "subProgram", sub.id || name);
          });
          sub.name = name;
        } else {
          const subs = (rootBody().subPrograms ??= []);
          scopeIndex = subs.push({ name, id: crypto.randomUUID(), steps: [], variables: [] }) - 1;
          selected = -1;
          varsTab = true;
        }
      });
    },
  );
}
function removeProgram() {
  const sub = body();
  let used = false;
  visitCalls(sub, () => {
    used = true;
  });
  if (used) return toast("请先删除或更改对此子程序的调用");
  show(
    "删除子程序",
    `<p>确认删除“${esc(sub.name)}”及其 ${sub.steps.length} 个步骤？</p>`,
    () => {
      change(() => {
        programs().splice(scopeIndex, 1);
        scopeIndex = -1;
        selected = body().steps.length ? 0 : -1;
        varsTab = false;
      });
    },
    "删除",
  );
}
function callSpec(step) {
  const [name, icon, color] = specs.subprogram;
  const choices = Object.fromEntries(programs().map((sub) => [programKey(sub), sub.name || sub.id]));
  const key = callKey(step);
  const sub = findProgram(key);
  if (key && !Object.hasOwn(choices, key)) choices[key] = sub?.name || key + "（未找到）";
  const inputs = { subProgram: choose("子程序", { "": "请选择子程序", ...choices }, key) };
  const outputs = {};
  for (const v of sub?.variables || []) {
    const id = "var:" + v.key;
    if (v.isInput) inputs[id] = [v.key, v.defaultValue ?? "", null, v.type];
    if (v.isOutput) outputs[id] = result(v.key, v.type);
  }
  return [name, icon, color, inputs, { ...outputs, ...success }];
}
const variableType = (def) =>
  def[3] ?? (typeof def[1] === "number" ? 1 : typeof def[1] === "boolean" ? 2 : 0);
function suggestedVariable(def) {
  const vars = body().variables;
  const compatible = (v) => v.type === variableType(def) || v.type === 99 || variableType(def) === 99;
  return vars.find((v) => v.key === def[1]?.varKey && compatible(v)) || vars.find(compatible);
}
function bindVariable(step, key, out) {
  const def = spec(step)[out ? 4 : 3][key];
  const type = out ? def[1] : variableType(def);
  const suggested = out ? def[2] || def[0] : def[1]?.varKey || def[0];
  variable(undefined, { step, key, out, type, suggested });
}
function assertScope(payload, depth = 0) {
  if (depth > 16 || !Array.isArray(payload?.steps)) throw Error("请检查子程序层数和步骤数组");
  payload.steps.forEach((s) => validateStep(s));
  payload.variables ??= [];
  if (
    !Array.isArray(payload.variables) ||
    payload.variables.some((v) => typeof v?.key !== "string" || !v.key.trim())
  )
    throw Error("变量名称不能为空");
  if (new Set(payload.variables.map((v) => v.key)).size !== payload.variables.length)
    throw Error("同一流程中有重名变量");
  if (payload.subPrograms != null) {
    if (!Array.isArray(payload.subPrograms)) throw Error("子程序列表必须是数组");
    for (const sub of payload.subPrograms) {
      if (typeof (sub?.name || sub?.id) !== "string" || (sub.id != null && typeof sub.id !== "string"))
        throw Error("子程序需要名称或标识");
      assertScope(sub, depth + 1);
    }
  }
}
function runnerScope(frame) {
  if (!frame || frame.depth === 1 || !frame.scope || frame.scope === rootBody().name) return -1;
  return programs().findIndex((sub) => sub.name === frame.scope);
}
function variable(i, binding) {
  const old = body().variables[i];
  const suggested = binding?.suggested || "";
  const originalType = String(old?.type ?? binding?.type ?? 0);
  const types = Object.hasOwn(kinds, originalType) ? kinds : { ...kinds, [originalType]: originalType };
  const flag = (v) => v === true || v === 1 || v === "true";
  const originalValue = readable(old?.defaultValue).replace(/\r\n?/g, "\n");
  show(
    old ? "编辑变量" : "新建变量",
    `<label>名称<input id="varname" maxlength="64" required value="${esc(old?.key ?? suggested)}" ${old ? "readonly" : ""}></label>
    <label>类型<select id="vartype">${options(types, originalType)}</select></label>
    <label>默认值<textarea id="vardefault" rows="2" spellcheck="false"></textarea></label>
    <small>列表、词典和表格填写 JSON，未设置时留空。默认值会随动作导出。</small>
    <label class="toggle">用作输入<input type="checkbox" id="isin" ${flag(old?.isInput) ? "checked" : ""}></label>
    <label class="toggle">用作输出<input type="checkbox" id="isout" ${flag(old?.isOutput) ? "checked" : ""}></label>`,
    () => {
      const key = old?.key ?? $("#varname").value.trim();
      const nextType = $("#vartype").value;
      const type = Number(nextType);
      if (!key || body().variables.some((v) => v !== old && v.key.toLowerCase() === key.toLowerCase()))
        throw Error("请输入不重复的变量名");
      const v = { ...old, key };
      if (!old || nextType !== originalType) v.type = type;
      if (!old || flag(old.isInput) !== $("#isin").checked) v.isInput = $("#isin").checked;
      if (!old || flag(old.isOutput) !== $("#isout").checked) v.isOutput = $("#isout").checked;
      const raw = $("#vardefault").value;
      // 切换输入输出标记不应顺带更改默认值的 JSON 类型、换行或整数精度。
      if (raw !== originalValue || nextType !== originalType) {
        if (
          raw !== "" &&
          [1, 12].includes(type) &&
          (!Number.isFinite(Number(raw)) || (type === 12 && !Number.isSafeInteger(Number(raw))))
        )
          throw Error("默认值需要有效数字");
        if (!raw) delete v.defaultValue;
        else if (type === 2 && !/^(true|false|1|0)$/i.test(raw)) throw Error("布尔值请填写 true 或 false");
        else if ([4, 10, 13].includes(type)) {
          const parsed = parseDocument(raw);
          if (!parsed || typeof parsed !== "object" || Array.isArray(parsed) === (type === 10))
            throw Error(type === 10 ? "词典需要 JSON 对象" : "请使用 JSON 数组");
          v.defaultValue = parsed;
        } else v.defaultValue = raw;
      }
      change(() => {
        if (old) {
          if (layouts.has(old)) layouts.set(v, layouts.get(old));
          body().variables[i] = v;
        } else body().variables.push(v);
        if (binding) {
          const { step, key: field, out } = binding;
          setParam(step, field, out ? key : V(key), out);
        }
      });
    },
  );
  $("#vardefault").value = originalValue;
  if (!old) $("#varname").select();
}
