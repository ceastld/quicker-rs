const $ = (selector) => document.querySelector(selector);
const esc = (value) =>
  String(value ?? "").replace(
    /[&<>"']/g,
    (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c],
  );
const icons = {
  design: "M5 15V9m4-4h6m4 4v6M9 19h6M2 2h6v6H2zM16 2h6v6h-6zM2 16h6v6H2zM16 16h6v6h-6z",
  terminal: "M3 5h18v14H3z M7 9l3 3-3 3m6 0h4",
  play: "M6 4l13 8-13 8z",
  stop: "M6 6h12v12H6z",
  folder: "M3 7V4h7l2 3h9v3M2 10h20l-2 10H4z",
  download: "M4 15v5h16v-5M12 3v12m-5-5 5 5 5-5",
  reset: "M3 4v6h6M4 9a9 9 0 1 1 0 7",
  undo: "M9 5 3 11l6 6M4 11h10q7 0 7 8",
  redo: "M15 5l6 6-6 6m5-6H10q-7 0-7 8",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0m-2 5 6 6",
  plus: "M5 12h14m-7-7v14",
  close: "M5 5l14 14M5 19 19 5",
  arrow: "M4 12h16m-6-6 6 6-6 6",
  up: "m6 14 6-6 6 6",
  down: "m6 9 6 6 6-6",
  next: "m9 6 6 6-6 6",
  prev: "m15 6-6 6 6 6",
  select: "M3 8V4h4m10 0h4v4M3 16v4h4m10 0h4v-4M9 8h6m-3 0v8m-2 0h4",
  clip: "M9 5H5v16h14V5h-4M9 3h6v4H9zM9 12h6m-6 4h4",
  regex: "M4 18v.5m10-15v13m-6-10 12 7m0-7-12 7",
  list: "M3 6h1m4 0h12M3 12h1m4 0h12M3 18h1m4 0h12",
  filter: "M3 4h18l-7 8v6l-4 2v-8z",
  join: "M3 5h4c4 0 4 7 8 7h6m-5-5 5 5-5 5M3 19h4c4 0 4-7 8-7",
  split: "M3 12h5c4 0 4-7 8-7h5m-3-3 3 3-3 3M8 12c4 0 4 7 8 7h5m-3-3 3 3-3 3",
  replace: "M4 8h15l-5-5m6 13H5l5 5",
  text: "M4 8V4h16v4m-8-4v16m-4 0h8",
  write: "M12 4H4v16h16v-8M10 14l1-4 8-8 3 3-8 8z",
  branch:
    "M6 7v10M6 14c0-5 12 0 12-7M9 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0M9 19a3 3 0 1 1-6 0 3 3 0 0 1 6 0M21 5a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
  bell: "M4 17h16c-2-2-2-4-2-7a6 6 0 1 0-12 0c0 3 0 5-2 7m6 3q2 2 4 0M12 2v2",
  return: "M20 5v8H4l6-6m-6 6 6 6",
  variable: "M7 3C2 3 8 12 3 12c5 0-1 9 4 9M17 3c5 0-1 9 4 9-5 0 1 9-4 9M10 10l4 4m-4 0 4-4",
  code: "m7 7-5 5 5 5m10-10 5 5-5 5M14 4l-4 16",
  copy: "M8 8h12v13H8zM4 16V3h11",
  trash: "M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15m-9 5v5m4-5v5",
  check: "m5 12 4 4L19 6",
  grip: "M9 5h.1M15 5h.1M9 12h.1m6 0h.1M9 19h.1m6 0h.1",
  bolt: "m14 2-11 12h8l-1 8 11-13h-8z",
  clock: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 7v5l3 2",
  warn: "M12 3 2 20h20zM12 9v4m0 3v.2",
  layers: "m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5",
  shield: "M12 2 4 5v6q0 7 8 11 8-4 8-11V5zM8 12l3 3 5-6",
  keyboard: "M2 5h20v14H2zM6 9h.1m4 0h.1m4 0h.1m4 0h.1M8 15h8",
  flow: "M3 3h7v6H3zM14 15h7v6h-7zM6.5 9v9H14",
  bars: "M4 19V9m6 10V4m6 15v-7m5 7V7",
};
function ico(name, size = 18) {
  return `<svg aria-hidden="true" class="ic ${name}" width="${size}" height="${size}" viewBox="0 0 24 24" fill="${name === "play" || name === "stop" ? "currentColor" : "none"}" stroke="currentColor" stroke-width="${name === "grip" ? 3 : 1.8}" stroke-linejoin="round" stroke-linecap="round"><path d="${icons[name] || icons.code}"/></svg>`;
}
const btn = (key, icon, label, disabled = false) =>
  `<button data-do="${key}" aria-label="${label}" title="${label}" ${disabled ? "disabled" : ""}>${ico(icon, 17)}</button>`;
const V = (varKey) => ({ varKey });
const groups = [
  ["输入与输出", ["getselectedtext", "getclipboardtext", "writeclipboard", "outputtext", "notify"]],
  ["文本处理", ["regexextract", "strreplace", "stringprocess", "splitstring", "joinlist"]],
  ["数据操作", ["listoperations", "assign", "compute"]],
  ["流程控制", ["if", "repeat", "stop", "log"]],
];
// 名称、图标、分类色、可编辑输入（标签、初值、可选项）、输出（标签、类型、建议变量名）。
const specs = {
  getselectedtext: [
    "获取选中文本",
    "select",
    "blue",
    { trim: ["去除首尾空白", false] },
    { output: ["选中文本", 0, "原文"] },
  ],
  getclipboardtext: [
    "读取剪贴板",
    "clip",
    "blue",
    { trim: ["去除首尾空白", false] },
    { output: ["剪贴板文本", 0, "剪贴板"] },
  ],
  writeclipboard: ["写入剪贴板", "clip", "blue", { text: ["写入内容", V("结果")] }],
  outputtext: ["输出文本", "write", "blue", { content: ["文本内容", V("结果")] }],
  notify: ["显示通知", "bell", "blue", { title: ["标题", ""], msg: ["通知内容", "处理完成"] }],
  regexextract: [
    "正则提取",
    "regex",
    "violet",
    { data: ["源文本", V("原文")], pattern: ["正则表达式", "\\S+"], stopIfFail: ["未匹配时停止", true] },
    { matches: ["匹配列表", 4, "行"] },
  ],
  strreplace: [
    "替换文本",
    "replace",
    "violet",
    {
      input: ["源文本", V("原文")],
      old: ["查找内容", " "],
      new: ["替换为", ""],
      useRegex: ["使用正则表达式", false],
    },
    { output: ["替换后文本", 0, "结果"] },
  ],
  stringprocess: [
    "处理文本",
    "text",
    "violet",
    {
      data: ["源文本", V("原文")],
      method: [
        "处理方式",
        "trim",
        {
          trim: "去除首尾空白",
          toUpper: "转大写",
          toLower: "转小写",
          removeEmptyLine: "删除空行",
          reverse: "反转文本",
        },
      ],
    },
    { output: ["处理后文本", 0, "结果"] },
  ],
  splitstring: [
    "拆分文本",
    "split",
    "violet",
    { data: ["源文本", V("原文")], separator: ["分隔符", "\n"], removeEmpty: ["去除空项", true] },
    { output: ["拆分列表", 4, "行"] },
  ],
  joinlist: [
    "合并文本",
    "join",
    "violet",
    { list: ["输入列表", V("去重")], separator: ["分隔符", "\r\n"] },
    { output: ["合并后文本", 0, "结果"] },
  ],
  listoperations: [
    "列表操作",
    "list",
    "teal",
    {
      list: ["输入列表", V("行")],
      type: [
        "操作方式",
        "distinct",
        {
          distinct: "去重（保留首次出现）",
          sortAsc: "升序排列",
          sortDesc: "降序排列",
          reverse: "反转顺序",
          none: "保留原列表",
        },
      ],
    },
    { value: ["结果列表", 4, "去重"], length: ["项目数量", 12, "行数"] },
  ],
  assign: [
    "变量赋值",
    "variable",
    "teal",
    { input: ["赋值内容", ""] },
    { output: ["写入变量", 0, "文本"] },
  ],
  compute: [
    "计算表达式",
    "code",
    "teal",
    { expression: ["表达式", "1 + 1"] },
    { output: ["计算结果", 12, "数字"] },
  ],
  if: ["条件判断", "branch", "amber", { condition: ["条件表达式", "$={行数} > 0"] }],
  repeat: ["重复执行", "reset", "amber", { count: ["重复次数", 2], repeatDelayMs: ["间隔（毫秒）", 0] }],
  stop: ["结束并返回", "return", "rose", { return: ["返回值", V("结果")] }],
  log: ["记录日志", "terminal", "amber", { message: ["日志内容", "记录"] }],
};
const op = (s) => {
  const key = (s.stepRunnerKey || "").replace(/^sys:/i, "").toLowerCase();
  return key === "loop" ? "each" : key === "if-only" ? "simpleif" : key;
};
const spec = (s) =>
  op(s) === "subprogram" ? callSpec(s) : specs[op(s)] || [op(s) || "未知步骤", "code", "gray", {}];
const badge = (s) => `<span class="badge ${spec(s)[2]}">${ico(spec(s)[1], 19)}</span>`;
const unwrap = (v) => v?.varKey ?? v?.value ?? v;
const title = (s) =>
  op(s) === "listoperations"
    ? { distinct: "列表去重", sortAsc: "列表升序", sortDesc: "列表降序", reverse: "反转列表" }[
        unwrap(param(s.inputParams, "type"))
      ] || spec(s)[0]
    : spec(s)[0];
const kinds = {
  0: "文本",
  1: "数字",
  2: "布尔",
  4: "列表",
  10: "词典",
  12: "整数",
  13: "表格",
  99: "通用",
};
