// 只列出运行内核已接入的操作。第三个输出参数为空时，由用户按需绑定。
const line = (label, value = "") => [label, value];
const choose = (label, choices, value = Object.keys(choices)[0]) => [label, value, choices];
const binding = (label, varKey, type = 0) => [label, V(varKey), null, type];
const result = (label, type = 0, name = null) => [label, type, name];
const choices = (values) => Object.fromEntries(values.split(" ").map((v) => [v, v]));
const columns = (labels, type = 0) =>
  Object.fromEntries(Object.entries(labels).map(([k, v]) => [k, result(v, type)]));
const desktopOnly = new Set();
function category(label, color, platform = false) {
  const keys = [];
  groups.push([label, keys]);
  return (key, name, icon, inputs = {}, outputs = {}) => {
    keys.push(key);
    if (platform) desktopOnly.add(key);
    specs[key] = [name, icon, color, inputs, outputs];
  };
}
function extend(key, inputs, outputs) {
  Object.assign(specs[key][3], inputs);
  if (outputs) Object.assign((specs[key][4] ??= {}), outputs);
}
const errorOptions = { stopIfFail: line("失败后停止", true) };
const success = { isSuccess: result("是否成功", 2), errorMessage: result("错误信息") };
const bool = (label, value = false) => line(label, value);
const compare = {
  "=": "等于",
  "!=": "不等于",
  ">": "大于",
  ">=": "大于或等于",
  "<": "小于",
  "<=": "小于或等于",
};
const flow = category("流程编排", "amber");
flow("comment", "步骤注释", "write", { note: line("说明") });
flow("group", "步骤分组", "layers", { skipErr: bool("遇到错误继续") }, success);
flow("simpleif", "单分支判断", "branch", { condition: line("条件表达式", "$=true") });
flow(
  "each",
  "遍历列表",
  "list",
  { input: binding("输入列表", "行", 4), stopCondition: line("提前结束条件", "false") },
  { item: result("当前项", 99, "当前项"), count: result("索引", 12, "索引") },
);
flow("continue", "继续下一轮", "next");
flow("break", "跳出循环", "return");
flow("delay", "等待", "clock", { delayMs: line("等待时长（毫秒）", 100) });
flow("subprogram", "调用子程序", "flow", { subProgram: line("子程序") });
flow(
  "runaction",
  "调用动作",
  "play",
  {
    type: choose("操作", {
      StartAction: "同步运行",
      GetRunningActionCount: "查询运行数",
      StartCurrentAction: "重新调用当前动作",
    }),
    actionId: line("动作 ID"),
    inputParam: line("传入参数"),
  },
  {
    output: result("返回值", 0, "动作结果"),
    count: result("运行数量", 12),
    actionTitle: result("动作名称"),
  },
);
desktopOnly.add("runaction");
extend(
  "repeat",
  { startIndex: line("起始索引", 0), stopCondition: line("提前结束条件", "false") },
  { count: result("当前索引", 12, "索引") },
);
extend("stop", { showMessage: line("结束提示"), isError: bool("以错误结束") });
extend("notify", {
  type: choose("通知类型", { Info: "信息", Success: "成功", Warning: "警告", Error: "错误" }),
});
extend("outputtext", { appendReturn: bool("末尾追加回车") });
extend("getselectedtext", { useActionParam: bool("优先读取动作参数") });
extend(
  "regexextract",
  {
    getGroup: choose("提取内容", { 0: "完整匹配", 1: "首次匹配的各组", 2: "按捕获组分列" }),
    ignoreCase: bool("忽略大小写"),
    multiLine: bool("按行匹配行首行尾"),
    singleLine: bool("点号匹配换行"),
  },
  columns(
    { match1: "匹配 1", match2: "匹配 2", match3: "匹配 3", match4: "匹配 4", match5: "匹配 5" },
    99,
  ),
);
extend("strreplace", {
  ignoreCase: bool("忽略大小写"),
  multiLine: bool("多行模式"),
  singleLine: bool("点号匹配换行", true),
  escapeOld: bool("解析查找转义"),
  replaceEscapes: bool("解析替换转义", true),
});
Object.assign(specs.stringprocess[3].method[2], {
  trimStart: "去除开头空白",
  trimEnd: "去除结尾空白",
  length: "计算字符数",
});
Object.assign(specs.listoperations[3].type[2], {
  append: "添加项",
  remove: "移除匹配项",
  removeAt: "按位置移除",
  clear: "清空",
  getAt: "按位置取值",
  setAt: "按位置修改",
  indexOf: "查找索引",
});
extend(
  "listoperations",
  { pos: line("位置（从 0 开始）", 0), item: line("列表项") },
  { index: result("匹配索引", 12), isEmpty: result("是否为空", 2) },
);
specs.compute[4].output = result("计算结果", 99, "数字");
specs.assign[4].output = result("写入变量", 99, "赋值结果");
Object.assign(kinds, { 6: "日期时间", 9: "枚举", 98: "对象" });
const dataSteps = category("比较与数据转换", "teal");
dataSteps(
  "numcompare",
  "数字比较",
  "bars",
  { param1: line("左侧数字", 0), type: choose("比较方式", compare), param2: line("右侧数字", 0) },
  { value: result("判断结果", 2, "判断结果") },
);
dataSteps(
  "strcompare",
  "文本比较",
  "text",
  {
    param1: line("左侧文本"),
    type: choose("比较方式", { ...compare, contains: "包含", startsWith: "开头是", endsWith: "结尾是" }),
    param2: line("右侧文本"),
    case: bool("区分大小写"),
  },
  { value: result("判断结果", 2, "判断结果") },
);
dataSteps(
  "formatstring",
  "格式化文本",
  "text",
  { formatString: line("模板", "{0}"), ...columnsFor("p", "参数") },
  { output: result("文本", 0, "结果") },
);
function columnsFor(prefix, name) {
  return Object.fromEntries(Array.from({ length: 5 }, (_, i) => [prefix + i, line(name + " " + i)]));
}
dataSteps(
  "dictoperations",
  "词典操作",
  "layers",
  {
    dict: binding("词典", "词典", 10),
    type: choose("操作", { setOriginValue: "写入原值", set: "写入文本", get: "取值", keyList: "列出键" }),
    key: line("键"),
    value: line("值"),
    defaultValue: line("缺省值"),
  },
  { value: result("取值结果", 99, "词典值") },
);
dataSteps(
  "jsonextract",
  "JSON 提取",
  "code",
  {
    data: line("JSON 文本", '{"name":"示例"}'),
    ...columnsFor("p", "路径"),
    p0: line("路径 0", "$.name"),
  },
  {
    v0: result("值 0", 99, "提取结果"),
    ...columns({ v1: "值 1", v2: "值 2", v3: "值 3", v4: "值 4", rootToken: "根对象" }, 99),
  },
);
dataSteps(
  "tableoperation",
  "数据表操作",
  "list",
  {
    table: binding("数据表", "表格", 13),
    type: choose("操作", { info: "表格信息", export_text: "导出 CSV", addRow: "添加一行" }),
    rowData: binding("行数据", "词典", 10),
  },
  { csvExportData: result("CSV 文本", 0, "CSV"), rowCount: result("行数", 12) },
);
dataSteps(
  "statestorage",
  "读写状态",
  "layers",
  {
    type: choose("操作", {
      readActionState: "读取动作状态",
      saveActionState: "保存动作状态",
      readGlobalState: "读取全局状态",
      saveGlobalState: "保存全局状态",
    }),
    key: line("状态键"),
    value: line("保存值"),
    defaultValue: line("缺省值"),
  },
  { value: result("读取结果", 99, "状态值"), isEmpty: result("是否为空", 2) },
);
dataSteps(
  "textcounter",
  "文本统计",
  "bars",
  { content: binding("文本", "原文") },
  {
    char: result("字符数", 12, "字数"),
    ...columns({ line: "行数", visableChar: "可见字符", cnChar: "汉字数" }, 12),
  },
);
dataSteps(
  "charinfo",
  "字符信息",
  "text",
  { char: line("字符", "中") },
  { unicodeNum: result("Unicode 编码", 12, "字符编码"), unicodeHex: result("十六进制") },
);
dataSteps(
  "numberprocess",
  "数字处理",
  "bars",
  {
    operation: choose("操作", { toString: "格式化", toInteger: "取整", baseConversion: "转换进制" }),
    srcNumber: line("数字", 0),
    decimalPlace: line("小数位", 2),
    srcNumberStr: line("数字文本", "0"),
    srcBase: line("来源进制（0 自动）", 0),
  },
  {
    rtnF: result("小数文本", 0, "格式化结果"),
    rtnInteger: result("整数", 12),
    ...columns({
      rtnN: "千位分隔",
      rtnPercent: "百分数",
      resultHex: "十六进制",
      resultOctal: "八进制",
      resultBin: "二进制",
    }),
  },
);
dataSteps(
  "color",
  "颜色转换",
  "layers",
  {
    type: line("输入类型", "fromString"),
    colorStr: line("颜色", "#007A6B"),
    format: choose("输出格式", choices("HEX_RGB HEX_ARGB rgb rgba DOT_RGB DOT_RGBA DOT_ARGB float_rgba")),
  },
  {
    textValue: result("颜色文本", 0, "颜色"),
    ...columns({ A: "透明度", R: "红", G: "绿", B: "蓝", Hue: "色相", HslS: "饱和度", HslL: "亮度" }, 1),
  },
);
dataSteps(
  "enc",
  "文本摘要",
  "shield",
  {
    operation: choose("算法类型", { hash: "散列", hash_hmac: "HMAC" }),
    input: line("内容"),
    hashType: choose("摘要算法", choices("SHA256 SHA384 SHA512 SHA1 MD5")),
    hmacAlgorithm: choose("HMAC 算法", choices("HMACSHA256 HMACSHA384 HMACSHA512 HMACSHA1")),
    key: line("密钥变量"),
  },
  {
    resultHex: result("十六进制", 0, "摘要"),
    resultLowerHex: result("小写十六进制"),
    resultBase64: result("Base64"),
  },
);
dataSteps(
  "newguid",
  "生成 GUID",
  "variable",
  { format: choose("格式", choices("D N B P")), upper: bool("大写") },
  { output: result("标识符", 0, "标识符") },
);
dataSteps(
  "randomnum",
  "随机数",
  "bars",
  { min: line("最小值", 0), max: line("最大值", 100) },
  { output: result("整数", 12, "随机数") },
);
const timeSteps = category("日期与时间", "violet");
const delta = {
  addMonths: line("增加月数", 0),
  addDays: line("增加天数", 0),
  addHours: line("增加小时", 0),
  addMinutes: line("增加分钟", 0),
  addSeconds: line("增加秒数", 0),
};
timeSteps(
  "getcurrenttime",
  "获取日期时间",
  "clock",
  {
    source: choose("来源", {
      currTime: "现在",
      fromString: "解析字符串",
      fromVar: "日期变量",
      fromUnixTimeStamp: "Unix 秒",
      Source_UnixTimeStampMs: "Unix 毫秒",
    }),
    format: line("输出格式", "yyyy-MM-dd HH:mm:ss"),
    useUtc: bool("使用 UTC"),
    timeStr: line("日期文本"),
    inputFormat: line("解析格式"),
    timeStampStr: line("时间戳"),
    timeVar: line("日期变量"),
    ...delta,
  },
  {
    strValue: result("格式化日期", 0, "日期文本"),
    output: result("日期时间", 6),
    ...columns(
      {
        timeStamp: "秒时间戳",
        timeStampMs: "毫秒时间戳",
        year: "年",
        month: "月",
        day: "日",
        hour: "时",
        minute: "分",
        second: "秒",
        dayOfWeek: "星期",
        dayOfYear: "年内序号",
      },
      12,
    ),
  },
);
timeSteps(
  "computetime",
  "日期运算",
  "clock",
  {
    type: choose("操作", { getdate: "提取日期", endtime: "偏移日期", timespan: "时间差" }),
    time1: line("日期一"),
    time2: line("日期二"),
    addYears: line("增加年数", 0),
    ...delta,
  },
  {
    resultTime: result("日期结果", 6, "日期结果"),
    textValue: result("文本"),
    ...columns(
      { totalDays: "天数", totalHours: "小时数", totalMinutes: "分钟数", totalSeconds: "秒数" },
      1,
    ),
  },
);

const dialogSteps = category("窗口与交互", "blue", true);
const titleField = { title: line("标题") },
  topMost = { topMost: bool("置顶显示") };
const locationField = {
  winLocation: choose("显示位置", {
    CenterScreen: "屏幕中间",
    WithMouse1: "指针附近",
    WithMouse2: "指针右下",
    TopLeft: "左上角",
    TopRight: "右上角",
    BottomLeft: "左下角",
    BottomRight: "右下角",
  }),
};
const pathField = { path: line("路径") },
  fileOut = { path: result("选择结果", 0, "路径") };
dialogSteps(
  "userinput",
  "用户输入",
  "write",
  {
    type: choose("输入类型", { text: "文本", multiline: "多行", number: "数字", date_time: "日期时间" }),
    prompt: line("提示", "请输入内容"),
    defaultValue: line("默认值"),
    isRequired: bool("必填"),
    pattern: line("正则验证"),
    restoreFocus: bool("恢复焦点", true),
    ...topMost,
    ...locationField,
  },
  {
    textValue: result("输入文本", 0, "输入文本"),
    numberValue: result("数字", 1),
    datetimeValue: result("日期时间", 6),
    isEmpty: result("是否为空", 2),
  },
);
dialogSteps(
  "select",
  "列表选择",
  "list",
  {
    type: choose("选择方式", { single: "单选", multi: "多选" }),
    prompt: line("标题", "请选择"),
    items: line("选项（每行 标题|值）", "选项一|1\n选项二|2"),
    note: line("提示"),
    defaultValue: line("预选值"),
    defaultValueMulti: line("预选值（每行一个）"),
    showFilter: choose("筛选框", { auto: "自动", 0: "隐藏", 1: "显示" }, "auto"),
    filterContent: line("筛选词"),
    enableQuickConfirm: bool("单击即确认", true),
    allowOkWhenEmpty: bool("允许空选"),
    autoCloseSeconds: line("自动关闭秒数", 0),
    operations: line("附加操作"),
    stopIfCancel: bool("取消时停止", true),
  },
  {
    textValue: result("首项值", 0, "选择结果"),
    selectedIndex: result("索引", 12),
    selectedIndexList: result("索引列表", 4),
    multiSelected: result("所有选中值", 4),
    selectedFullItems: result("完整选项", 99),
    ...columns({ selectedItemTitle: "选中标题", extraOperation: "附加操作", filterContent: "筛选词" }),
  },
);
dialogSteps(
  "showtext",
  "显示文本",
  "text",
  {
    type: choose("操作", {
      NO_WAIT: "显示后继续",
      WAIT: "等待关闭",
      CLOSE_WINDOW: "关闭",
      GET_WIN_INFO: "读取内容",
      APPEND_TEXT: "追加内容",
      ACTIVATE_WINDOW: "激活",
      WAIT_CLOSE: "等待现有窗口关闭",
      GET_ACTION_WINDOWS: "列出本动作窗口",
    }),
    text: line("文本"),
    title: line("窗口标题", "文本窗口"),
    autoCloseKey: line("窗口标识", "="),
    operations: line("操作（每行 标题|值）"),
    updateIfExists: bool("已有窗口时更新"),
    caretPosition: line("光标位置", 0),
    ...topMost,
    ...locationField,
  },
  {
    ...columns({
      resultText: "最终文本",
      selectedText: "选中文字",
      selectedOperation: "选择的操作",
      windowPosition: "窗口位置",
    }),
    isWindowExists: result("窗口存在", 2),
    windowHandle: result("窗口句柄", 12),
    allWindows: result("窗口列表", 10),
  },
);
dialogSteps(
  "selectfile",
  "选择文件",
  "folder",
  {
    type: choose("操作", {
      openFile: "打开文件",
      openMultiFile: "打开多个文件",
      saveFile: "选择保存位置",
    }),
    filter: line("筛选器", "所有文件|*.*"),
    defaultExt: line("默认扩展名"),
    initFileName: line("初始文件名"),
    initDir: line("初始目录"),
    ...titleField,
  },
  { ...fileOut, pathList: result("全部路径", 4) },
);
dialogSteps(
  "selectfolder",
  "选择文件夹",
  "folder",
  { prompt: line("提示", "请选择文件夹"), initDir: line("初始目录") },
  fileOut,
);
dialogSteps("managelist", "管理列表", "list", {
  list: binding("列表", "行", 4),
  winTitle: line("标题", "管理列表"),
  note: line("提示"),
  allowAdd: bool("允许添加", true),
  allowEdit: bool("允许编辑", true),
  allowDelete: bool("允许删除", true),
  stopIfFail: bool("取消时停止"),
});
dialogSteps(
  "showmenu",
  "弹出菜单",
  "list",
  { menuData: line("菜单（每行 标题|值）", "选项一|1\n选项二|2"), waitMenuClose: bool("等待选择", true) },
  {
    selectedItemData: result("选中值", 0, "菜单选择"),
    selectedItem: result("选项", 99),
    clickButton: result("按键"),
  },
);
const formTemplate = '[{"key":"姓名","title":"姓名","isRequired":true}]';
dialogSteps(
  "form",
  "填写表单",
  "write",
  {
    operation: choose("编辑对象", { variables: "动作变量", dict: "词典", dict_dynamic: "动态词典" }),
    title: line("标题", "填写表单"),
    formDef: line("变量定义（JSON）", formTemplate),
    dictVar: line("词典变量"),
    formForDictDef: line("词典定义（JSON）", formTemplate),
    dynamicFormForDictDef: line("动态定义（JSON）", formTemplate),
    help: line("说明"),
    confirm: line("确定按钮"),
    customButtons: line("自定义按钮"),
    ...topMost,
  },
  { button: result("按钮返回值", 0, "按钮") },
);
dialogSteps(
  "msgbox",
  "消息框",
  "bell",
  {
    message: line("内容", "操作完成"),
    ...titleField,
    buttons: choose("按钮", choices("OK OKCancel YesNo")),
    icon: choose("图标", choices("Information Warning Error Question")),
  },
  { okOrYes: result("确认", 2, "已确认"), result: result("点击的按钮") },
);
const files = category("文件与目录", "teal", true);
const encoding = { encoding: choose("编码", choices("utf-8 gbk ascii")) };
const overwrite = { overwrite: bool("覆盖已有目标") };
files(
  "readfile",
  "读取文件",
  "folder",
  { ...pathField, type: choose("内容", { text: "文本", image: "图片" }), ...encoding },
  { txt: result("文本", 0, "文件内容"), image: result("图片", 99) },
);
files("writetextfile", "写入文本文件", "write", {
  filePath: line("文件路径"),
  content: binding("内容", "结果"),
  ...encoding,
  appendMode: bool("追加"),
  addNewLine: bool("追加换行"),
  addUtf8Bom: bool("写入 UTF-8 BOM"),
});
files(
  "fileoperation",
  "文件操作",
  "folder",
  {
    type: choose("操作", {
      enumFiles: "列出文件",
      makeDir: "创建目录",
      createFile: "新建文件",
      copyTo: "复制",
      copyInto: "复制到目录",
      moveFile: "移动文件",
      moveInto: "移到目录",
      rename: "重命名",
      deleteEmptyFolder: "删除空目录",
      deleteFile: "删除文件",
    }),
    ...pathField,
    dstPath: line("目标路径"),
    searchPattern: line("匹配模式", "*"),
    isAll: bool("包含子目录"),
    ...overwrite,
  },
  { files: result("文件列表", 4, "文件列表"), resultPath: result("目标路径") },
);
files(
  "pathextraction",
  "处理路径",
  "split",
  {
    operation: choose("操作", {
      getInfo: "拆分路径",
      combine: "拼接",
      changeExt: "修改扩展名",
      changeName: "修改文件名",
      changeDir: "更换目录",
    }),
    ...pathField,
    path2: line("路径 2"),
    path3: line("路径 3"),
    newExtension: line("新扩展名"),
    newFileName: line("新文件名"),
    newDir: line("新目录"),
  },
  {
    resultPath: result("结果路径", 0, "结果路径"),
    ...columns({ name: "文件名", ext: "扩展名", nameNoExt: "基本名称", path: "目录" }),
  },
);
files("checkpathexists", "检查路径", "check", pathField, {
  isExists: result("是否存在", 2, "存在"),
  isFile: result("文件", 2),
  isFolder: result("文件夹", 2),
  fileLength: result("字节数", 12),
  editTime: result("修改时间", 6),
});
files(
  "zip",
  "压缩与解压",
  "layers",
  {
    type: choose("操作", { Zip: "压缩", Unzip: "解压" }),
    sourcePath: line("源路径"),
    targetZipFile: line("目标 ZIP"),
    sourceZipFile: line("源 ZIP"),
    outputPath: line("解压目录"),
    keepBaseFolder: bool("保留基础目录"),
    ...overwrite,
  },
  { resultPath: result("结果路径", 0, "结果路径") },
);
files(
  "filesystemwatch",
  "等待文件变化",
  "clock",
  {
    ...pathField,
    filter: line("筛选器", "*"),
    waitEvents: choose("事件", { created: "创建", changed: "修改", renamed: "改名", deleted: "删除" }),
    includeSubdirectories: bool("包括子文件夹", true),
    waitSeconds: line("等待秒数", 10),
  },
  columns({ fullPath: "文件路径", changedType: "事件", oldFullPath: "旧路径" }),
);
files(
  "getfolderpath",
  "系统文件夹",
  "folder",
  {
    folder: choose(
      "目录",
      choices(
        "Desktop Downloads MyDocuments MyPictures MyMusic MyVideos UserProfile LocalApplicationData ApplicationData Windows System Fonts",
      ),
    ),
  },
  { path: result("路径", 0, "目录") },
);
files(
  "gentempfilepath",
  "临时文件路径",
  "folder",
  { ext: line("扩展名", ".txt") },
  { filePath: result("临时路径", 0, "临时路径") },
);
const web = category("网络与数据库", "violet", true);
const urlField = { url: line("网址", "https://") },
  headers = { header: line("请求头"), expireSeconds: line("超时（秒）", 30) };
web(
  "http",
  "HTTP 请求",
  "arrow",
  {
    ...urlField,
    method: choose("方法", choices("GET POST HEAD PATCH PUT DELETE")),
    bodyType: choose("正文类型", choices("JSON Text FORM")),
    body: line("正文"),
    ...headers,
    noAutoRedirect: bool("禁止自动重定向"),
    resultType: choose("响应类型", { Text: "文本", Image: "图片" }),
  },
  {
    content: result("响应正文", 0, "响应"),
    statusCode: result("状态码", 12),
    respHeaders: result("响应头", 10),
    imgResult: result("图片", 99),
  },
);
web(
  "download",
  "下载文件",
  "download",
  {
    ...urlField,
    savePath: line("保存目录"),
    saveName: line("文件名"),
    autoRename: bool("自动重命名"),
    ...headers,
  },
  {
    savedPath: result("保存路径", 0, "保存路径"),
    contentMd5: result("MD5"),
    downloadSize: result("下载大小"),
  },
);
web(
  "htmlextract",
  "HTML 提取",
  "filter",
  {
    source: line("HTML"),
    xpath: line("CSS 或简单 XPath", "body"),
    operation: choose("操作", { extractText: "提取内容", extractTable: "提取表格" }),
    selectTarget: choose("匹配", { single: "首个", all: "全部" }),
    returnType: choose("返回", {
      InnerText: "文本",
      InnerHtml: "内部 HTML",
      OuterHtml: "完整 HTML",
      Attribute: "属性",
    }),
    attribute: line("属性名"),
  },
  { value: result("提取结果", 99, "提取结果") },
);
web(
  "dboperation",
  "SQLite 数据库",
  "layers",
  {
    connectionString: line("连接或文件路径", ":memory:"),
    operationType: choose("操作", { Query: "查询", ExecuteScalar: "首个值", Execute: "执行语句" }),
    sql: line("SQL", "SELECT 1 AS value"),
    sqlParam: line("参数（JSON）"),
  },
  {
    dataTableResult: result("结果表", 13, "查询结果"),
    scalarResult: result("首个值", 99),
    rowCount: result("行数", 12),
    rowsAffected: result("影响行数", 12),
  },
);

const images = category("图片与二维码", "rose", true);
const bitmap = (label = "图片") => binding(label, "图片", 99);
const imgResult = { img: result("图片", 99, "图片") };
images(
  "basic-ocr",
  "本地 OCR 文字识别",
  "text",
  {
    operation: choose("识别引擎", { WindowsOcr: "Windows 内置 OCR", LocalOcr: "本地 OCR（兼容）" }),
    imgVar: bitmap("待识别图片"),
    lang: choose("识别语言", {
      "": "系统语言",
      CHN_ENG: "中英混合",
      ENG: "英语",
      CHT: "繁体中文",
      JAP: "日语",
      KOR: "韩语",
      ARA: "阿拉伯语",
    }),
    mergeChapter: choose("合并段落", { no: "保留换行", merge: "合并连续行" }),
    punctuationType: choose("标点转换", { no: "保留原样", sbc: "全角", dbc: "半角" }),
  },
  {
    content: result("识别文本", 0, "识别文本"),
    textList: result("逐行文字", 4),
    rawObject: result("含词框位置的结果", 99),
    rawData: result("结果 JSON"),
  },
);
images(
  "imageinfo",
  "图片信息",
  "layers",
  {
    sourceType: choose("来源", { var: "图片变量", file: "文件" }),
    bmpVar: bitmap(),
    bmpFile: line("图片路径"),
  },
  {
    width: result("宽度", 12, "宽度"),
    height: result("高度", 12, "高度"),
    fileTypeFromData: result("文件类型"),
    exifData: result("EXIF 信息", 10),
  },
);
images(
  "imgtobase64",
  "图片与 Base64",
  "code",
  {
    type: choose("操作", { imgToBase64: "图片转文本", base64ToImg: "文本转图片" }),
    img: bitmap(),
    base64: line("编码文本"),
    addHeader: bool("添加类型前缀"),
  },
  { code: result("编码结果", 0, "编码"), img: result("解码图片", 99) },
);
images(
  "imgprocess",
  "处理图片",
  "layers",
  {
    img: bitmap(),
    type: choose("处理方式", {
      resize_percent: "比例缩放",
      resize_pixel: "限制尺寸",
      GrayScale: "灰度",
      Invert: "反色",
      Rotate: "旋转",
      Clone: "复制",
      GenerateIco: "生成图标",
    }),
    resizePercent: line("缩放百分比", 50),
    maxWidth: line("最大宽度", 640),
    maxHeight: line("最大高度", 0),
    rotation: line("顺时针角度", 90),
    iconFilePath: line("图标文件"),
  },
  { result: result("结果图片", 99, "处理后图片") },
);
images(
  "createqrcode",
  "生成二维码",
  "design",
  {
    code: line("内容", "Quicker"),
    pixelsPerModule: line("模块像素", 4),
    darkColor: line("深色", "#FF000000"),
    lightColor: line("浅色", "#FFFFFFFF"),
    drawQuietZones: bool("保留白边", true),
  },
  { ...imgResult, svg: result("SVG 源码"), ascii: result("字符画") },
);
images(
  "readqrcode",
  "识别二维码",
  "select",
  { img: bitmap() },
  { code: result("文本", 0, "扫码内容"), codeList: result("识别列表", 4) },
);
images("writeimagefile", "保存图片", "download", {
  content: bitmap(),
  filePath: line("保存路径", "image.png"),
  quality: line("质量", 95),
});
images("getclipboardimage", "读取剪贴板图片", "clip", {}, { output: result("图片", 99, "图片") });
images(
  "screencapture",
  "屏幕截图",
  "select",
  {
    type: choose("区域", {
      MainScreen: "主屏",
      AllScreens: "所有屏幕",
      fixed_area: "指定矩形",
      CurrentWindow: "当前窗口",
      select: "拖选",
    }),
    area: line("矩形坐标"),
    delay: line("延迟", 0),
    toClip: bool("写入剪贴板"),
  },
  { ...imgResult, rect: result("截图区域") },
);
images(
  "screencapturepro",
  "区域截图",
  "select",
  {
    preSelectArea: line("预设区域"),
    delay: line("延迟", 0),
    toClip: bool("写入剪贴板"),
    saveDirectory: line("保存目录"),
  },
  { ...imgResult, rect: result("截图区域"), savedPath: result("保存路径") },
);
images(
  "showimage",
  "显示图片",
  "layers",
  {
    source: choose("来源", {
      var: "变量",
      file: "文件",
      clipboard: "剪贴板",
      getState: "查询窗口",
      closeWindow: "关闭窗口",
    }),
    imgVar: bitmap(),
    ...pathField,
    scale: line("缩放比例", 1),
    autoCloseKey: line("窗口标识"),
    autoCloseTime: line("自动关闭", 0),
    waitClose: bool("等待关闭"),
    topMost: bool("置顶", true),
  },
  { hwnd: result("窗口句柄", 12), isExists: result("是否存在", 2) },
);
images(
  "pinimage",
  "图片贴图",
  "layers",
  { mode: choose("来源", { variable: "变量", clipboard: "剪贴板" }), imgVar: bitmap() },
  { hwnd: result("窗口句柄", 12) },
);
images(
  "searchbmp",
  "查找图片或颜色",
  "search",
  {
    type: choose("查找方式", {
      locateByColor: "颜色",
      locateByBitmapVar: "图片变量",
      locateByBitmap: "图片文件",
    }),
    color: line("目标颜色", "#FF0000"),
    bmpVar: bitmap("模板"),
    bmp: line("模板路径"),
    targetBitmap: line("目标图片"),
    searchRect: line("搜索矩形"),
    bmpColorError: line("颜色容差", 10),
    maxFindCount: line("结果上限", 1),
  },
  {
    firstPoint: result("首个位置", 0, "位置"),
    allPoints: result("全部位置", 4),
    bestSimilarity: result("相似度", 1),
  },
);
const sysSteps = category("系统与窗口", "blue", true);
sysSteps(
  "getsysinfo",
  "系统信息",
  "bars",
  {},
  columns({ machineName: "机器名", primaryScreenRes: "主屏分辨率", startupSeconds: "开机秒数" }),
);
const processOut = { pid: result("进程 ID", 12), procName: result("进程名"), path: result("文件路径") };
sysSteps(
  "getwindowtitle",
  "活动窗口信息",
  "layers",
  {},
  {
    output: result("标题", 0, "窗口标题"),
    handle: result("窗口句柄", 12),
    ...processOut,
    rect: result("矩形"),
  },
);
sysSteps("getactiveprocessinfo", "活动进程信息", "layers", {}, processOut);
sysSteps(
  "run",
  "启动程序",
  "play",
  { ...pathField, arg: line("参数"), waitExit: bool("等待退出") },
  { pid: result("进程 ID", 12, "进程号"), stdout: result("标准输出"), exitCode: result("退出代码", 12) },
);
sysSteps(
  "checkprocessexists",
  "检查进程",
  "search",
  { process: line("进程名") },
  {
    isExists: result("是否存在", 2, "运行中"),
    pid: result("进程 ID", 12),
    pidList: result("进程列表", 4),
  },
);
sysSteps(
  "activateprocessmainwindow",
  "激活程序窗口",
  "layers",
  { process: line("进程名"), windowTitle: line("标题"), className: line("窗口类名") },
  { pid: result("进程 ID", 12), mainWinHandle: result("主窗口句柄", 12) },
);
sysSteps(
  "waitwindow",
  "等待窗口",
  "clock",
  {
    waitFor: choose("等待条件", {
      appeared: "出现",
      disappeared: "消失",
      foreground: "成为前台",
      visible: "可见",
      hidden: "隐藏",
      minimized: "最小化",
    }),
    titleContains: line("标题包含"),
    processName: line("进程名"),
    className: line("窗口类名"),
    timeoutSeconds: line("超时秒数", 10),
  },
  { hWnd: result("窗口句柄", 12, "窗口句柄"), outcome: result("结果"), title: result("标题") },
);
sysSteps(
  "windowoperations",
  "窗口操作",
  "layers",
  {
    type: choose("操作", {
      move: "移动",
      show: "切换状态",
      toggleTopMost: "切换置顶",
      SET_FOREGROUND: "激活",
    }),
    hWnd: line("窗口句柄"),
    x: line("横坐标", 100),
    y: line("纵坐标", 100),
    width: line("宽度", 500),
    height: line("高度", 500),
    showCmd: choose("状态", { 3: "最大化", 6: "最小化", 9: "还原" }),
  },
  { isTopmost: result("已置顶", 2) },
);
sysSteps("restoreactivewindow", "恢复活动窗口", "undo");
sysSteps(
  "imecontrol",
  "输入法状态",
  "keyboard",
  {
    operation: choose("操作", {
      GET_STATE: "读取状态",
      ENABLE: "启用",
      DISABLE: "停用",
      RESTORE: "恢复",
    }),
  },
  { isEnabled: result("已开启", 2, "已开启") },
);
sysSteps("selectfileinexplorer", "定位文件", "folder", pathField);
sysSteps(
  "shelloperation",
  "文件关联操作",
  "folder",
  {
    operation: choose("操作", { getverb: "列出操作", execverb: "按标识执行", execbytitle: "按标题执行" }),
    pathOrExt: line("路径或扩展名", ".txt"),
    pathList: line("路径列表"),
    verb: line("操作标识"),
    ...titleField,
  },
  columns({ verbs: "操作标识", titles: "操作标题" }, 4),
);
sysSteps("playsound", "播放提示音", "bell", {
  localSound: choose("提示音", { info: "信息", succeed: "成功", warning: "警告", error: "错误" }),
});
sysSteps(
  "getclipboardfiles",
  "读取剪贴板文件",
  "clip",
  {},
  { output: result("文件路径", 4, "文件列表") },
);
sysSteps("waitclipboardchange", "等待剪贴板变化", "clock", { maxWaitSeconds: line("最长等待秒数", 10) });
const eventSteps = category("桌面事件", "blue");
eventSteps("sendkeys", "发送按键", "keyboard", { keys: line("组合键", "Ctrl+C") });
eventSteps("openurl", "打开网址", "arrow", urlField);
const inputSteps = category("键盘与鼠标", "blue", true);
inputSteps("keyinput", "模拟按键", "keyboard", {
  keys: line("按键", "Ctrl+C"),
  repeat: line("次数", 1),
  interval: line("间隔毫秒", 1),
  holdMs: line("按住毫秒", -1),
});
inputSteps(
  "keyoperation",
  "按键状态",
  "keyboard",
  {
    type: choose("操作", { get_key_state: "读取状态", key_down: "按下", key_up: "松开" }),
    key: line("按键", "Shift"),
    keepMs: line("持续毫秒", 1000),
  },
  { isDown: result("是否按下", 2, "按键状态"), isToggled: result("是否切换", 2) },
);
inputSteps(
  "waitkeyboard",
  "等待按键",
  "clock",
  {
    operation: choose("操作", { waitKeyDown: "等待按下", waitAllKeyUp: "全部松开" }),
    waitingKeys: line("等待按键", "Enter"),
    maxWaitSeconds: line("超时秒数", 10),
    waitKeyUp: bool("等待松开"),
  },
  {
    keyCode: result("按键", 0, "按键"),
    keyValue: result("键值", 12),
    holdTimeMs: result("持续毫秒", 12),
  },
);
inputSteps(
  "mouse",
  "鼠标操作",
  "select",
  {
    type: choose("操作", {
      getMouseCurrentPosition: "读取位置",
      getMouseOriginPosition: "初始位置",
      restore: "恢复位置",
      move: "相对移动",
      moveTo: "移动到坐标",
      click: "单击",
      dbclick: "双击",
      scroll: "滚轮",
    }),
    btn: choose("按键", { left: "左键", right: "右键", middle: "中键" }),
    x: line("X", 0),
    y: line("Y", 0),
    restoreMousePos: bool("恢复位置"),
  },
  { mouseLocation: result("坐标", 0, "鼠标位置"), mouseX: result("X", 12), mouseY: result("Y", 12) },
);
sysSteps("filetoclipboard", "复制文件到剪贴板", "clip", {
  file: line("文件路径"),
  list: line("路径列表"),
});
sysSteps(
  "getselectedfiles",
  "获取选中文件",
  "select",
  { operation: line("操作", "getSelection") },
  {
    files: result("文件列表", 4, "文件列表"),
    firstFile: result("首个路径"),
    fileCount: result("数量", 12),
    fileNames: result("文件名列表", 4),
  },
);
sysSteps(
  "getexplorerpath",
  "资源管理器路径",
  "folder",
  { operation: line("操作", "getPath") },
  { output: result("目录", 0, "目录"), allPathList: result("所有目录", 4) },
);
sysSteps(
  "quickeroperations",
  "面板操作",
  "design",
  {
    type: choose("操作", { showPanel: "显示面板", showSearch: "显示搜索", GetActionInfo: "查询动作" }),
    actionId: line("动作 ID"),
    searchText: line("搜索文字"),
  },
  { actionTitle: result("动作标题") },
);
sysSteps(
  "dependencycheck",
  "检查依赖",
  "check",
  { packageName: line("包名"), packageVersion: line("版本") },
  { packagePath: result("位置", 0, "依赖位置") },
);
dialogSteps(
  "showwaitwin",
  "等待提示窗",
  "clock",
  {
    mode: choose("操作", {
      show: "显示",
      update: "更新",
      close: "关闭",
      waitClose: "等待关闭",
      showAndWaitClose: "显示并等待",
    }),
    ...titleField,
    prompt: line("提示"),
    btnText: line("按钮", "完成"),
    progress: line("进度"),
    autoCloseSeconds: line("自动关闭秒数", 0),
  },
  { isClosed: result("是否关闭", 2) },
);
dialogSteps(
  "reportprogress",
  "报告进度",
  "bars",
  {
    type: choose("操作", { REQUEST_ID: "申请编号", UPDATE_PROGRESS: "更新", REMOVE: "移除" }),
    progressId: line("进度编号", 0),
    ...titleField,
    percentage: line("百分比", 0),
    text: line("文字"),
  },
  { progressId: result("进度编号", 12, "进度编号") },
);
Object.assign(specs.tableoperation[3].type[2], {
  importCsv: "导入 CSV",
  importJson: "导入 JSON",
  select: "筛选",
  update: "更新行",
  deleteRows: "删除行",
  deleteColumns: "删除列",
  clear: "清空",
});
extend(
  "tableoperation",
  {
    dataText: line("导入数据"),
    filterExpression: line("筛选表达式"),
    sort: line("排序规则"),
    deleteColumns: line("删除列名"),
    exportColumns: line("导出列名"),
  },
  { rows: result("数据行", 4), firstRow: result("首行", 99), affectedRowCount: result("受影响行数", 12) },
);
const models = category("AI 模型", "violet", true);
const modelHint = "在 Windows 管理器左侧的「模型设置」配置接口、模型名和密钥。此处只编辑任务。";
const usageOutputs = {
  model: result("实际模型"),
  invocationId: result("调用标识"),
  resolvedUseCaseId: result("实际任务场景"),
  useCaseFallbackUsed: result("是否回退场景", 2),
  finishReason: result("结束原因"),
  ...columns(
    {
      inputTokens: "输入 Token",
      outputTokens: "输出 Token",
      cachedInputTokens: "命中缓存 Token",
      totalTokens: "总 Token",
    },
    12,
  ),
};
const taskSource = {
  useCaseId: line("任务场景", "text.general"),
  missingUseCaseBehavior: choose("场景缺失时", { UseBaseUseCase: "使用基础场景", Fail: "停止并报错" }),
};
const maxOutputTokens = line("输出 Token 上限（0 不设置）", 0);
const optionalTemperature = line("温度（0–2，可留空）");
const aiTextModes = {
  summarize: "总结",
  rewrite: "改写",
  shorten: "精简",
  expand: "扩写",
  translate: "翻译",
  proofread: "校对",
  tone: "调整语气",
  title: "生成标题",
  keywords: "提取关键词",
  custom: "自定义",
};
models(
  "ai",
  "AI 对话",
  "flow",
  {
    prompt: line("提问"),
    systemPrompt: line("系统提示词"),
    historyMessages: line("历史消息（JSON 数组或变量）"),
    globalUseCaseId: line("任务场景", "text.general"),
    maxTokens: line("输出 Token 上限（0 不设置）", 0),
    temperature: line("温度（0–2）", 0.2),
    topP: line("Top P（0–1）", 1),
    expireSeconds: line("超时秒数", 120),
    respFormat: line("响应格式（可填 json_object）"),
    stop: line("停止符（每行一个）"),
    extraProps: line("附加参数（JSON）"),
  },
  {
    result: result("回答", 0, "回答"),
    historyMessages: result("更新后的消息", 4),
    actualModel: result("实际模型"),
    reasoningContent: result("服务返回的推理内容"),
    rawResponse: result("原始响应"),
    invocationId: result("调用标识"),
    finishReason: result("结束原因"),
    ...columns(
      { promptTokens: "提示 Token", completionTokens: "响应 Token", totalTokens: "总 Token" },
      12,
    ),
  },
);
models(
  "aitext",
  "AI 文本处理",
  "text",
  {
    operation: choose("任务", aiTextModes),
    text: line("原文"),
    targetLanguage: line("目标语言", "中文"),
    instructions: line("补充要求"),
    systemPrompt: line("完整系统提示词"),
    temperature: optionalTemperature,
    maxOutputTokens,
    ...taskSource,
  },
  { result: result("生成结果", 0, "生成结果"), ...usageOutputs },
);
models(
  "aiclassify",
  "AI 文本分类",
  "filter",
  {
    text: line("待分类文本"),
    categories: line("分类（每行 键=说明）", "Task=待办事项\nOther=其他"),
    defaultKey: line("未知分类时使用的键"),
    instructions: line("判断标准"),
    maxOutputTokens: line("输出 Token 上限", 512),
    ...taskSource,
  },
  {
    categoryKey: result("分类键", 0, "分类键"),
    reason: result("分类理由"),
    resultJson: result("结果 JSON"),
    usedDefaultKey: result("是否使用默认键", 2),
    ...usageOutputs,
  },
);
models(
  "aiextract",
  "AI 结构化提取",
  "code",
  {
    text: line("原始材料"),
    jsonSchema: line(
      "字段定义（JSON Schema）",
      JSON.stringify(
        {
          type: "object",
          properties: { name: { type: "string" } },
          required: ["name"],
          additionalProperties: false,
        },
        null,
        2,
      ),
    ),
    instructions: line("提取要求"),
    maxOutputTokens,
    ...taskSource,
  },
  { resultObject: result("结果对象", 10, "提取字段"), resultJson: result("结果 JSON"), ...usageOutputs },
);
models(
  "aivision",
  "AI 图片理解",
  "select",
  {
    image: bitmap("图片变量"),
    question: line("问题"),
    contextText: line("背景材料"),
    systemPrompt: line("系统提示词"),
    temperature: optionalTemperature,
    maxOutputTokens,
    ...taskSource,
    useCaseId: line("任务场景", "image.understanding"),
  },
  { result: result("回答", 0, "图片回答"), ...usageOutputs },
);
const documentSteps = category("表格与文档", "teal", true);
const excelActions = {
  load: "打开工作簿",
  newWorkbook: "新建工作簿",
  save: "另存为",
  getSheet: "获取工作表",
  createSheet: "创建工作表",
  getRow: "获取行信息",
  getCellByValue: "按值查找",
  getCell: "读取单元格",
  setCell: "写入单元格",
  writeData: "写入表格",
  mergeCells: "合并单元格",
  freezePane: "冻结窗格",
  autoFilter: "设置自动筛选",
  readData: "批量提取",
  batchReplace: "批量替换",
};
const pdfActions = {
  readInfo: "读取信息",
  merge: "合并",
  split: "拆成单页",
  keepSequence: "按顺序提取页面",
  delete: "移除指定页",
  rotatePages: "旋转页面",
  createBlank: "新建空白文档",
  imagesToPdf: "图片转 PDF",
  setInfoField: "修改文档信息",
};
documentSteps(
  "excelreadwrite",
  "Excel 读写",
  "list",
  {
    operation: choose("操作", excelActions),
    filePath: line("文件路径（.xlsx）"),
    workbook: binding("工作簿", "工作簿", 99),
    worksheet: line("工作表变量（可选）"),
    sheetName: line("工作表名称"),
    sheetIndex: line("表名或序号（从 0 开始）"),
    createSheetIfNotExist: bool("不存在时创建工作表"),
    names: line("名称定义（JSON 对象）"),
    cellAddress: line("单元格地址（如 B3）"),
    rowIndex: line("行号（从 0 开始）", 0),
    cellIndex: line("列号（从 0 开始）", 0),
    cellType: choose("单元格类型", {
      "": "自动",
      String: "文本",
      Numeric: "数字",
      Boolean: "布尔",
      Formula: "公式",
      Blank: "清空",
    }),
    cellValue: line("单元格值"),
    dataFormat: line("数据格式"),
    cellRange: line("区域（如 A1:C3）"),
    readDataMap: line("提取规则（每行 字段:[表名]A1）"),
    sourceData: line("源数据（选择表格、列表或工作表变量）"),
    columnMapping: line("列映射（每行 字段:标题）"),
    writeTitleRow: bool("写入表头", true),
    replaceDict: line("替换词典变量"),
    replacePrefixSuffix: line("占位符前缀和后缀（两行）", "{{\n}}"),
  },
  {
    workbook: result("工作簿", 99, "工作簿"),
    sheet: result("工作表", 99, "工作表"),
    worksheetNameList: result("工作表名称列表", 4),
    ...columns(
      {
        numberOfSheets: "工作表数量",
        firstRow: "首行",
        lastRow: "末行",
        firstCellNum: "首列",
        lastCellNum: "末列",
        maxColumnNum: "最大列号",
      },
      12,
    ),
    hasValue: result("是否有值", 2),
    cellValue: result("单元格值", 99),
    dictData: result("提取结果", 10),
    ...columns({
      names: "名称数据",
      cellTextValue: "文本值",
      cellType: "单元格类型",
      cellFormula: "公式",
      cellDataFormatString: "数据格式",
      cellAddress: "单元格地址",
    }),
    cellAddressList: result("匹配地址列表", 4),
  },
);
documentSteps(
  "pdf",
  "PDF 处理",
  "layers",
  {
    operation: choose("操作", pdfActions),
    pdfSource: line("PDF 路径（合并时每行一个）"),
    imageSource: line("图片变量或路径列表"),
    pages: line("页码（如 1,3-5、odd 或 last）", "all"),
    pageRotation: choose("旋转角度", { 90: "90°", 180: "180°", 270: "270°" }),
    blankPageCount: line("页数", 1),
    pageSize: choose("页面尺寸", {
      a4: "A4",
      a3: "A3",
      letter: "Letter",
      custom: "自定义",
      image: "使用图片尺寸（转 PDF）",
    }),
    orientation: choose("页面方向", { auto: "自动", portrait: "纵向", landscape: "横向" }),
    customPageWidthMm: line("页面宽度（毫米）", 210),
    customPageHeightMm: line("页面高度（毫米）", 297),
    imageLayout: choose("图片布局", { contain: "完整显示", cover: "填满裁切", stretch: "拉伸" }),
    pageMarginMm: line("页边距（毫米）", 0),
    preventUpscale: bool("不放大小图"),
    infoField: choose("信息字段", {
      title: "标题",
      author: "作者",
      subject: "主题",
      keywords: "关键词",
      creator: "创建工具",
    }),
    infoValue: line("字段值"),
    outputPath: line("新文件路径（.pdf）"),
    outputFolder: line("拆分页输出目录"),
  },
  {
    pageCount: result("页数", 12, "页数"),
    documentInfo: result("文档信息", 10),
    resultPath: result("输出路径"),
    resultPaths: result("拆分文件列表", 4),
  },
);
sysSteps(
  "audiocontrol",
  "音频设备",
  "bars",
  {
    operation: choose("操作", {
      GetOutputDeviceList: "列出输出设备",
      GetOutputDefaultDevice: "默认输出设备",
      GetInputDeviceList: "列出输入设备",
      GetInputDefaultDevice: "默认输入设备",
      GetDeviceById: "查询设备",
      SetDeviceMute: "设置静音",
      SetDeviceVolume: "调节音量",
    }),
    id: line("设备 ID"),
    mute: choose("静音设置", { true: "静音", false: "取消静音", toggle: "切换静音" }),
    volume: line("音量（0–1）", 0.1),
    returnAll: bool("包括非活动设备"),
  },
  {
    deviceList: result("设备列表", 4, "音频设备"),
    deviceId: result("设备 ID"),
    deviceName: result("设备名称"),
    deviceState: result("设备状态"),
    mute: result("是否静音", 2),
    volume: result("当前音量", 1),
    isPlaying: result("是否播放", 2),
    masterPeakValue: result("实时峰值", 1),
    deviceObject: result("设备信息", 99),
    deviceObjectList: result("全部设备信息", 4),
  },
);
inputSteps("inputscript", "模拟输入脚本", "keyboard", { data: line("输入指令（每行一条）") });
dialogSteps(
  "textselecttools",
  "文本选择工具",
  "select",
  {
    operation: choose("选择器", {
      SelectSingleFile: "文件",
      SelectMultiFile: "多个文件",
      SelectSingleFolder: "文件夹",
      SelectSavePath: "保存路径",
      SelectProcessPath: "进程路径",
      SelectProcessName: "进程名",
      SelectWindowHandle: "窗口句柄",
      SelectLocationPoint: "屏幕坐标",
    }),
    currValue: line("当前值"),
  },
  { output: result("选择结果", 0, "选择内容") },
);
const scripts = category("本地脚本", "amber", true);
scripts(
  "jsscript",
  "JavaScript 脚本",
  "code",
  {
    script: line("脚本内容", 'function exec() {\n  log("已执行");\n  return 0;\n}'),
  },
  { return: result("返回值", 12, "脚本返回值") },
);
for (const key of [
  ...desktopOnly,
  "assign",
  "compute",
  "listoperations",
  "jsonextract",
  "subprogram",
  "getcurrenttime",
  "computetime",
  "dictoperations",
]) {
  if (key !== "select" && key !== "subprogram" && !specs[key][3].stopIfFail)
    specs[key][3] = { ...specs[key][3], ...errorOptions };
  specs[key][4] = { ...specs[key][4], ...success };
}

// 模式切换保留原始字段，只收起当前不适用的控件。
const sheetActions =
  "getRow getCellByValue getCell setCell writeData mergeCells freezePane autoFilter readData batchReplace";
const fieldModes = {
  audiocontrol: [
    "operation",
    {
      id: "GetDeviceById SetDeviceMute SetDeviceVolume",
      mute: "SetDeviceMute",
      volume: "SetDeviceVolume",
      returnAll: "GetOutputDeviceList GetInputDeviceList",
    },
  ],
  aitext: [
    "operation",
    {
      targetLanguage: "translate",
      systemPrompt: "custom",
      instructions: Object.keys(aiTextModes)
        .filter((k) => k !== "custom")
        .join(" "),
    },
  ],
  excelreadwrite: [
    "operation",
    {
      filePath: "load save readData",
      names: "newWorkbook",
      workbook: "save getSheet createSheet " + sheetActions,
      worksheet: sheetActions,
      sheetIndex: "getSheet " + sheetActions,
      sheetName: "newWorkbook createSheet getSheet",
      createSheetIfNotExist: "getSheet",
      readDataMap: "readData",
      cellAddress: "getCell setCell freezePane writeData",
      rowIndex: "getRow getCell setCell freezePane writeData",
      cellIndex: "getCell setCell freezePane writeData",
      cellRange: "mergeCells autoFilter",
      cellValue: "getCellByValue setCell",
      cellType: "setCell",
      dataFormat: "setCell",
      sourceData: "writeData",
      columnMapping: "writeData",
      writeTitleRow: "writeData",
      replaceDict: "batchReplace",
      replacePrefixSuffix: "batchReplace",
    },
  ],
  pdf: [
    "operation",
    {
      pdfSource: "readInfo merge split keepSequence delete rotatePages setInfoField",
      imageSource: "imagesToPdf",
      pages: "split keepSequence delete rotatePages",
      pageRotation: "rotatePages",
      blankPageCount: "createBlank",
      pageSize: "createBlank imagesToPdf",
      orientation: "createBlank imagesToPdf",
      customPageWidthMm: "createBlank imagesToPdf",
      customPageHeightMm: "createBlank imagesToPdf",
      imageLayout: "imagesToPdf",
      pageMarginMm: "imagesToPdf",
      preventUpscale: "imagesToPdf",
      infoField: "setInfoField",
      infoValue: "setInfoField",
      outputFolder: "split",
      outputPath: "merge keepSequence delete rotatePages createBlank imagesToPdf setInfoField",
    },
  ],

  listoperations: ["type", { pos: "getAt setAt removeAt", item: "append remove setAt indexOf" }],
  dictoperations: [
    "type",
    { key: "set setOriginValue get", value: "set setOriginValue", defaultValue: "get" },
  ],
  tableoperation: [
    "type",
    {
      rowData: "addRow update",
      dataText: "importCsv importJson",
      deleteColumns: "deleteColumns",
      exportColumns: "export_text",
      filterExpression: "select update deleteRows export_text",
      sort: "select export_text",
    },
  ],
  numberprocess: [
    "operation",
    {
      srcNumber: "toInteger toString",
      decimalPlace: "toString",
      srcNumberStr: "baseConversion",
      srcBase: "baseConversion",
    },
  ],
  statestorage: [
    "type",
    { defaultValue: "readActionState readGlobalState", value: "saveActionState saveGlobalState" },
  ],
  getcurrenttime: [
    "source",
    {
      inputFormat: "fromString",
      timeStr: "fromString",
      timeVar: "fromVar",
      timeStampStr: "fromUnixTimeStamp Source_UnixTimeStampMs",
    },
  ],
  select: ["type", { defaultValue: "single", defaultValueMulti: "multi", enableQuickConfirm: "single" }],
  form: [
    "operation",
    {
      formDef: "variables",
      dictVar: "dict dict_dynamic",
      formForDictDef: "dict",
      dynamicFormForDictDef: "dict_dynamic",
    },
  ],
  http: ["method", { body: "POST PUT PATCH DELETE", bodyType: "POST PUT PATCH DELETE" }],
  htmlextract: ["returnType", { attribute: "Attribute" }],
  fileoperation: [
    "type",
    {
      dstPath: "copyTo copyInto moveFile moveInto rename",
      isAll: "enumFiles",
      searchPattern: "enumFiles",
      overwrite: "copyTo copyInto moveFile moveInto rename",
    },
  ],
  pathextraction: [
    "operation",
    {
      newExtension: "changeExt",
      newFileName: "changeName",
      newDir: "changeDir",
      path2: "combine",
      path3: "combine",
    },
  ],
  zip: [
    "type",
    {
      sourcePath: "Zip",
      targetZipFile: "Zip",
      sourceZipFile: "Unzip",
      outputPath: "Unzip",
      keepBaseFolder: "Zip",
    },
  ],
  enc: ["operation", { key: "hash_hmac", hashType: "hash", hmacAlgorithm: "hash_hmac" }],
  imageinfo: ["sourceType", { bmpFile: "file", bmpVar: "var" }],
  imgprocess: [
    "type",
    {
      resizePercent: "resize_percent",
      maxWidth: "resize_pixel",
      maxHeight: "resize_pixel",
      rotation: "Rotate",
      iconFilePath: "GenerateIco",
    },
  ],
  imgtobase64: ["type", { img: "imgToBase64", base64: "base64ToImg", addHeader: "imgToBase64" }],
  searchbmp: ["type", { color: "locateByColor", bmpVar: "locateByBitmapVar", bmp: "locateByBitmap" }],
  windowoperations: ["type", { x: "move", y: "move", width: "move", height: "move", showCmd: "show" }],
};
function applies(step, key) {
  if (
    op(step) === "pdf" &&
    ["customPageWidthMm", "customPageHeightMm"].includes(key) &&
    unwrap(param(step.inputParams, "pageSize")) !== "custom"
  )
    return false;
  const rule = fieldModes[op(step)];
  if (!rule || !Object.hasOwn(rule[1], key)) return true;
  const value = param(step.inputParams, rule[0]) ?? spec(step)[3][rule[0]][1];
  return value?.varKey || rule[1][key].split(" ").includes(String(unwrap(value)));
}
const instructions = {
  jsscript: "使用 exec() 作为入口。仅开放 quickerGetVar、quickerSetVar、log 和 alert，不提供 CLR 访问。",
  inputscript:
    "每行写一条命令，例如 input:Hello、delay:100、hotkey:ctrl+shift+s 或 moveto:50%,50%。仅在确认目标窗口后触发。",
  audiocontrol: "音量用 0 到 1 的小数表示。调节前可查询默认设备，获取其设备 ID。",
  ai: modelHint,
  aitext: modelHint,
  aiclassify: modelHint,
  aiextract: modelHint,
  aivision: modelHint,
  pdf: "页码从 1 开始。仅处理未加密文档，输出必须使用新文件名。",
  excelreadwrite:
    "仅支持 .xlsx。请先打开工作簿，或新建并填写首张表名。可在同一次运行中传递工作簿，另存为时使用新文件名。",
  "basic-ocr":
    "请先添加截图、读取剪贴板图片或读取图片文件的步骤。识别仅使用本机已安装的 Windows 语言包。",
  subprogram: "从主流程调用已定义的子程序，输入和输出随子程序变量声明更新。",
  each: "每轮先更新当前项和索引，再检查结束条件。",
  repeat: "次数填 -1 可循环到条件成立或跳出循环。索引在每轮开始前更新。",
  if: "条件可绑定布尔变量，或写表达式，如 $={数量} > 0。",
  assign: "支持常量、变量和表达式。用 $$ 开头的文本可插入 {变量名}。",
  compute: "用花括号引用变量，例如 {单价} * {数量}。",
  regexextract: "完整匹配返回列表。分列模式可分别绑定前五个捕获组。",
  http: "不要把令牌写入动作。请将敏感请求头绑定到运行时输入变量。",
  enc: "密钥请绑定到运行时输入变量。常量会随动作导出。",
  form: "每个字段包含 key 和 title。变量模式的 key 应与动作变量同名。",
};

function outputApplies(s, key) {
  const mode = unwrap(param(s.inputParams, "operation"));
  if (!mode || key === "isSuccess" || key === "errorMessage") return true;
  if (op(s) === "audiocontrol") {
    const list = mode === "GetOutputDeviceList" || mode === "GetInputDeviceList";
    return list === (key === "deviceList" || key === "deviceObjectList");
  }
  if (op(s) === "pdf") {
    if (key === "pageCount") return true;
    return (
      key === (mode === "readInfo" ? "documentInfo" : mode === "split" ? "resultPaths" : "resultPath")
    );
  }
  if (op(s) !== "excelreadwrite") return true;
  const summary = ["firstRow", "lastRow", "firstCellNum", "lastCellNum", "maxColumnNum"];
  if (["load", "getSheet", "createSheet", "newWorkbook"].includes(mode))
    return [...summary, "workbook", "sheet", "worksheetNameList", "numberOfSheets", "names"].includes(
      key,
    );
  if (mode === "getRow") return summary.includes(key);
  if (mode === "readData") return key === "dictData";
  if (mode === "getCellByValue") return ["hasValue", "cellAddress", "cellAddressList"].includes(key);
  return (
    ["getCell", "setCell"].includes(mode) &&
    (key === "hasValue" || (key.startsWith("cell") && key !== "cellAddressList"))
  );
}
