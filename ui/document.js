// 表单统一使用内部字段名。导出时按对象还原名称和字符串层，移动步骤不会错配原格式。
const layouts = new WeakMap();
const isRecord = (v) => !!v && typeof v === "object" && !Array.isArray(v);

function parseDocument(text) {
  return JSON.parse(text.replace(/^\uFEFF/, ""), (_, v, ctx) => {
    if (typeof v !== "number" || (Number.isFinite(v) && Math.abs(v) <= Number.MAX_SAFE_INTEGER))
      return v;
    if (!JSON.rawJSON || !ctx?.source || !/^-?\d+$/.test(ctx.source))
      throw Error("当前浏览器无法无损编辑此大数，请使用支持无损 JSON 的新版浏览器或改为文本。");
    return BigInt(ctx.source);
  });
}
function documentJSON(value, space) {
  return JSON.stringify(value, (_, v) => {
    if (typeof v === "bigint") return JSON.rawJSON(String(v));
    const layout = layouts.get(v);
    if (!layout) return v;
    const result = Object.create(null);
    // 先占回导入时的位置，避免字段改名导致未编辑的内嵌字符串也被重新序列化。
    for (const key of layout.order) result[key] = undefined;
    for (const [key, field] of Object.entries(v)) {
      if (key === "variables" && layout.emptyVariables && !field.length) {
        if (layout.emptyVariables === "null") result[layout.names.get(key) ?? key] = null;
        continue;
      }
      const wrapped = layout.strings.get(key);
      const next = wrapped && documentJSON(field);
      result[layout.names.get(key) ?? key] = wrapped
        ? next === wrapped.baseline ? wrapped.original : next
        : field;
    }
    return result;
  }, space);
}

// 只识别动作结构字段。参数里的 JSON、词典键和未知元数据一律不递归改名。
function fields(obj, spec) {
  if (!isRecord(obj)) throw Error("动作、步骤和变量需要是 JSON 对象");
  const keys = Object.keys(obj);
  const layout = layouts.get(obj) ?? { names: new Map(), strings: new Map(), order: keys };
  for (const group of spec.split(" ")) {
    const [canonical, ...aliases] = group.split("|");
    const names = [canonical, ...aliases].map((k) => k.toLowerCase());
    const matches = keys.filter((k) => names.includes(k.toLowerCase()));
    if (matches.length > 1) throw Error("无法无损编辑重复字段 " + matches.join(" / "));
    const key = matches[0];
    if (!key || key === canonical) continue;
    layout.names.set(canonical, key);
    obj[canonical] = obj[key];
    delete obj[key];
  }
  layouts.set(obj, layout);
  return obj;
}
function expandField(parent, key) {
  const original = parent[key];
  if (typeof original === "string") {
    const value = parseDocument(original);
    layouts.get(parent).strings.set(key, { original, baseline: documentJSON(value) });
    parent[key] = value;
  }
  return parent[key];
}
function prepareStep(s, depth = 0) {
  if (depth > 32) throw Error("步骤嵌套层数超过上限");
  fields(s, "stepRunnerKey|key inputParams|inputs outputParams|outputs ifSteps elseSteps disabled enabled note subProgram");
  for (const params of [s.inputParams, s.outputParams]) {
    if (!isRecord(params)) continue;
    const seen = new Set();
    for (const [key, entry] of Object.entries(params)) {
      const name = key.toLowerCase().replace(/\.var$/, "");
      if (seen.has(name)) throw Error("无法无损编辑重复参数 " + name);
      seen.add(name);
      if (isRecord(entry)) fields(entry, "varKey value");
    }
  }
  for (const branch of [s.ifSteps, s.elseSteps])
    if (Array.isArray(branch)) for (const child of branch) prepareStep(child, depth + 1);
  return s;
}
function prepareScope(scope, depth = 0) {
  if (depth > 16) throw Error("子程序嵌套层数超过上限");
  fields(scope, "steps variables subPrograms id name isProtected");
  if ([true, "true", 1].includes(scope.isProtected)) throw Error("受保护的子程序无法在此编辑");
  if (scope.variables == null)
    layouts.get(scope).emptyVariables = scope.variables === null ? "null" : "missing";
  if (Array.isArray(scope.variables))
    for (const v of scope.variables) fields(v, "key|name type|varType defaultValue|default isInput isOutput");
  if (Array.isArray(scope.steps)) for (const s of scope.steps) prepareStep(s);
  if (Array.isArray(scope.subPrograms))
    for (const sub of scope.subPrograms) prepareScope(sub, depth + 1);
}
function decode(json) {
  const outer = fields(json, "itemData");
  const root = outer.itemData == null ? outer : expandField(outer, "itemData");
  fields(root, "operationPayload presentation");
  if (root.presentation != null) fields(root.presentation, "title");
  let payload = root.operationPayload == null ? root : expandField(root, "operationPayload");
  fields(payload, "steps");
  if (payload.steps == null) {
    fields(payload, "data");
    if (payload.data != null) payload = expandField(payload, "data");
  }
  prepareScope(payload);
  if (!Array.isArray(payload.steps)) throw Error("需要包含 steps 数组的 Quicker 组合动作");
  assertScope(payload);
  // 编辑器使用同一个载荷对象。保存 JSON 时保留外层 itemData、operationPayload 和 Data。
  return {
    get presentation() { return root.presentation; },
    set presentation(v) { root.presentation = v; },
    operationPayload: payload,
    toJSON: () => outer,
  };
}

const compactRef = (key) => /\.var$/i.test(key);
function parameterKey(params, key) {
  const lower = key.toLowerCase();
  return Object.keys(params || {}).find((k) => {
    const name = k.toLowerCase();
    return name === lower || name === lower + ".var";
  }) ?? key;
}
function param(params, key) {
  const id = parameterKey(params, key);
  const value = params?.[id];
  return compactRef(id) ? V(value) : value;
}
function setParam(step, key, value, out = false) {
  const prop = out ? "outputParams" : "inputParams";
  const params = (step[prop] ??= {});
  const id = parameterKey(params, key);
  const old = params[id];
  if (out && !value) {
    delete params[id];
  } else if (compactRef(id)) {
    if (out || value?.varKey) params[id] = out ? value : value.varKey;
    else {
      delete params[id];
      params[id.slice(0, -4)] = value;
    }
  } else if (isRecord(old) && (Object.hasOwn(old, "varKey") || Object.hasOwn(old, "value"))) {
    if (out || value?.varKey) {
      old.varKey = out ? value : value.varKey;
      delete old.value;
    } else {
      old.value = value;
      delete old.varKey;
    }
  } else if (value?.varKey && layouts.get(step)?.names.get(prop)?.toLowerCase() === "inputs") {
    delete params[id];
    params[id + ".var"] = value.varKey;
  } else params[id] = value;
}
