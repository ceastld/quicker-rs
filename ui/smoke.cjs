// 使用普通 Playwright 做交付文件的离线验收，不依赖开发服务器。
const { chromium } = require("playwright");
const { pathToFileURL } = require("node:url");
const path = require("node:path");
const fs = require("node:fs");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");

async function verify() {
  const root = path.resolve(__dirname, "..");
  const dir = process.env.QK_STUDIO_TEST_DIR || path.join(root, "output", "playwright");
  fs.mkdirSync(dir, { recursive: true });
  const browser = await chromium.launch({ channel: "chrome" });
  try {
    const page = await browser.newPage({ viewport: { width: 1360, height: 880 }, offline: true });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("request", (req) => {
      if (/^https?:/.test(req.url())) errors.push("外部请求 " + req.url());
    });
    page.setDefaultTimeout(5000);
    const button = (name) => page.getByRole("button", { name, exact: typeof name === "string" });
    const capture = (name) => page.screenshot({ path: path.join(dir, name + ".png") });
    const dist = process.env.QK_STUDIO_TEST_DIR || path.join(root, "dist");
    const file = pathToFileURL(path.join(dist, "Quicker-Studio.html")).href;
    await page.goto(file);
    await button("动作设计器").waitFor();
    await capture("designer");
    await button("动作执行器").click();
    await page.getByText("运行成功", { exact: true }).waitFor();
    const clean = "设计评审\n接口联调\n回归测试\n更新文档";
    const normalize = (s) => s.replace(/\r\n/g, "\n");
    assert.equal(normalize(await page.locator(".returned").innerText()), clean);
    assert.equal(await page.locator(".trace").count(), 8);
    const input = await page.getByLabel("模拟选中文本").inputValue();
    await page.mouse.move(4, 4);
    await capture("runner");
    await button(/03 列表去重/).click();
    await page.locator("summary").filter({ hasText: "输入列表" }).click();
    await page.locator("summary").filter({ hasText: "去重" }).click();
    await capture("step");
    await button("编辑此步骤").click();
    await page.getByLabel("操作方式").selectOption("sortAsc");
    await page.keyboard.press("F5");
    await page.getByText("运行成功", { exact: true }).waitFor();
    const sorted = normalize(await page.locator(".returned").innerText());
    assert.equal(sorted, input.split("\n").filter(Boolean).sort().join("\n"));
    const download = page.waitForEvent("download");
    await button("导出").click();
    const exported = path.join(dir, "sorted.json");
    await (await download).saveAs(exported);
    const exe = path.join(
      root,
      "target",
      "release",
      process.platform === "win32" ? "qk-run.exe" : "qk-run",
    );
    const native = JSON.parse(
      execFileSync(exe, ["run", exported, "--selection", input], { encoding: "utf8" }),
    );
    assert.equal(normalize(native.returnValue), sorted);
    console.log("离线示例和步骤快照通过，修改动作后浏览器与命令行结果一致");
    await button("新建").click();
    await page.getByLabel("动作名称").fill("离线验收");
    await page.getByRole("dialog").getByRole("button", { name: "新建" }).click();
    await button("获取选中文本").click();
    await button("结束并返回").click();
    await button("运行 F5").click();
    await page.getByText("运行成功", { exact: true }).waitFor();
    assert.equal(normalize(await page.locator(".returned").innerText()), input);
    await page.locator("#file").setInputFiles(exported);
    await button(/02 正则提取/).click();
    await page.getByLabel("正则表达式", { exact: true }).fill("[");
    await page.getByLabel("未匹配时停止").check();
    await button("运行 F5").click();
    await button("回到设计器").click();
    assert.match(await page.locator(".node.chosen").innerText(), /正则提取/);
    await button("恢复示例").click();
    await button("在条件成立内添加步骤").click();
    await page.getByRole("dialog").getByRole("button", { name: "记录日志" }).click();
    assert.equal(await page.locator(".node").count(), 9);
    await button(/撤销/).click();
    assert.equal(await page.locator(".node").count(), 8);
    const nodes = page.locator(".node");
    await nodes.nth(0).dragTo(nodes.nth(2));
    assert.match(await nodes.first().innerText(), /正则提取/);
    await button(/撤销/).click();
    await button("动作执行器").click();
    await page.getByLabel("模拟选中文本").fill("甲\n乙\n甲");
    await button("运行 F5").click();
    await page.getByText("运行成功", { exact: true }).waitFor();
    assert.equal(normalize(await page.locator(".returned").innerText()), "甲\n乙");
    await button("动作设计器").click();
    const expected = fs
      .readFileSync(path.join(root, "crates/engine/src/model.rs"), "utf8")
      .split("];")[0];
    const keys = [...expected.matchAll(/"([a-z0-9_-]+)"/g)].map((match) => match[1]);
    assert.deepEqual(
      (
        await page
          .locator("#items button[data-add]")
          .evaluateAll((rows) => rows.map((el) => el.dataset.add))
      ).sort(),
      keys.sort(),
    );
    const add = (key) => page.locator('#items [data-add="' + key + '"]').click();
    const newAction = async (name) => {
      await button("新建").click();
      await page.getByLabel("动作名称").fill(name);
      await page.getByRole("dialog").getByRole("button", { name: "新建" }).click();
    };
    const saveModal = () =>
      page.getByRole("dialog").getByRole("button", { name: "确定", exact: true }).click();
    await newAction("子程序参数往返");
    await button("新建子程序").click();
    await page.locator("#subname").fill("计算总价");
    await saveModal();
    for (const [name, output] of [
      ["单价", false],
      ["总价", true],
    ]) {
      await button("新建变量").click();
      await page.locator("#varname").fill(name);
      await page.locator("#vartype").selectOption("1");
      await page.locator(output ? "#isout" : "#isin").check();
      await saveModal();
    }
    await add("compute");
    await page.locator('[data-field="expression"]').fill("{单价} * 3");
    await page.locator('[data-field="output"]').selectOption("总价");
    await page.locator("#scope").selectOption("-1");
    await add("subprogram");
    await page.locator('[data-field="var:单价"]').fill("7");
    await button("新建并绑定变量 · 总价").click();
    await saveModal();
    await add("stop");
    await page.locator('[data-field="return"]').selectOption("总价");
    await button(/01 调用子程序/).click();
    await capture("subprogram");
    await button("运行 F5").click();
    await page.getByText("运行成功", { exact: true }).waitFor();
    assert.equal(await page.locator(".returned").innerText(), "21");
    await page.locator(".trace").filter({ hasText: "计算表达式" }).click();
    await button("编辑此步骤").click();
    assert.equal(await page.locator("#scope").inputValue(), "0");
    await newAction("离线编辑本地步骤");
    await page.locator("#query").fill("HTTP");
    await add("http");
    await page.locator(".native-note").waitFor();
    assert.equal(await page.locator('[data-field="body"]').count(), 0);
    await page.locator('[data-field="method"]').selectOption("POST");
    await page.locator('[data-field="body"]').waitFor();
    await capture("http");
    await button("运行 F5").click();
    await page.getByText("运行失败", { exact: true }).waitFor();
    await button("回到设计器").click();
    await newAction("截图识别文字");
    await add("screencapture");
    await page.locator("#query").fill("OCR");
    await add("basic-ocr");
    await page.locator(".native-note").waitFor();
    assert.equal(await page.locator('[data-field="operation"]').inputValue(), "WindowsOcr");
    assert.equal(await page.locator('[data-field="imgVar"]').inputValue(), "图片");
    assert.equal(await page.locator('[data-field="content"]').inputValue(), "识别文本");
    await page.locator('[data-field="lang"]').selectOption("ENG");
    await capture("ocr");
    await newAction("文档与模型表单验收");
    const inputField = (name) => page.locator('[data-direction="in"][data-field="' + name + '"]');
    const outputField = (name) => page.locator('[data-direction="out"][data-field="' + name + '"]');
    await add("ai");
    await inputField("prompt").fill("生成两句简短问候");
    await inputField("maxTokens").fill("80");
    assert.equal(await inputField("apiKey").count(), 0);
    await add("aitext");
    await inputField("operation").selectOption("translate");
    await inputField("text").fill("欢迎");
    await inputField("targetLanguage").fill("英文");
    await inputField("instructions").fill("保持简洁");
    await capture("ai-text");
    await add("aiclassify");
    await inputField("text").fill("请明天提交会议纪要");
    await inputField("categories").fill("Task=待办事项\nOther=其他");
    await inputField("defaultKey").fill("Other");
    await add("aiextract");
    await inputField("text").fill("三次");
    await inputField("jsonSchema").fill(
      '{"type":"object","properties":{"count":{"type":"integer"}},"required":["count"]}',
    );
    await add("aivision");
    await inputField("question").fill("画面里有几个人？");
    await inputField("image").waitFor();
    await add("excelreadwrite");
    await inputField("operation").selectOption("newWorkbook");
    await inputField("sheetName").fill("订单");
    await add("excelreadwrite");
    await inputField("operation").selectOption("setCell");
    assert.equal(await inputField("workbook").inputValue(), "工作簿");
    await inputField("cellAddress").fill("B2");
    await inputField("cellType").selectOption("Numeric");
    await inputField("cellValue").fill("42");
    await capture("excel");
    await add("excelreadwrite");
    await inputField("operation").selectOption("save");
    await inputField("filePath").fill("订单.xlsx");
    await add("pdf");
    await inputField("operation").selectOption("rotatePages");
    await inputField("pdfSource").fill("材料.pdf");
    await inputField("pages").fill("1,3-5");
    await inputField("pageRotation").selectOption("180");
    await inputField("outputPath").fill("调整后.pdf");
    assert.equal(await outputField("documentInfo").count(), 0);
    await capture("pdf");

    await add("audiocontrol");
    await inputField("operation").selectOption("SetDeviceVolume");
    await inputField("volume").fill("0.35");
    assert.equal(await inputField("mute").count(), 0);
    assert.equal(await inputField("operation").locator('[value="SetDefaultDeviceById"]').count(), 0);
    await add("textselecttools");
    await inputField("operation").selectOption("SelectLocationPoint");
    assert.equal(await inputField("operation").locator("option").count(), 8);
    await add("inputscript");
    await inputField("data").fill("delay:100\ninput:Hello");
    await add("jsscript");
    assert.equal(await inputField("allClr").count(), 0);
    await inputField("script").fill('function exec() {\n  log("离线校验");\n  return 0;\n}');
    await capture("script");
    const officeDownload = page.waitForEvent("download");
    await button("导出").click();
    const officeFile = path.join(dir, "local-steps.json");
    await (await officeDownload).saveAs(officeFile);
    const office = JSON.parse(fs.readFileSync(officeFile, "utf8")).operationPayload;
    const steps = office.steps.map((s) => s.inputParams);
    assert.equal(steps[0].modelSource, "global");
    assert.equal(steps[0].maxTokens, 80);
    assert.equal(steps[1].targetLanguage, "英文");
    assert.equal(steps[2].defaultKey, "Other");
    assert.equal(JSON.parse(steps[3].jsonSchema).required[0], "count");
    assert.equal(steps[4].question, "画面里有几个人？");
    assert.equal(steps[5].sheetName, "订单");
    assert.equal(steps[6].cellValue, "42");
    assert.equal(steps[7].filePath, "订单.xlsx");
    assert.equal(steps[8].pageRotation, "180");
    assert.equal(steps[8].outputPath, "调整后.pdf");
    assert.equal(steps[9].volume, 0.35);
    assert.equal(steps[10].operation, "SelectLocationPoint");
    assert.equal(steps[11].data, "delay:100\ninput:Hello");
    assert.match(steps[12].script, /function exec\(\)/);
    assert(!steps[12].allClr);
    for (const p of steps.slice(0, 5))
      assert(!Object.keys(p).some((key) => /^(apiKey|apiUrlFormat|apiOrg|model)$/i.test(key)));
    await page.locator("#file").setInputFiles(officeFile);
    await page.locator(".node").filter({ hasText: "PDF 处理" }).click();
    assert.equal(await inputField("pages").inputValue(), "1,3-5");
    console.log("AI、XLSX、PDF、音频、选择工具与脚本表单编辑、导出及重新导入通过");
    await verifyCompatibility({ page, dir, exe, inputField, outputField, button });

    await button("恢复示例").click();
    await button("动作执行器").click();
    await page.getByText("运行成功", { exact: true }).waitFor();
    await button("动作设计器").click();
    console.log(keys.length + " 项步骤、子程序传参、运行定位、本地模块隔离通过");
    for (const width of [1280, 1024, 768, 390]) {
      await page.setViewportSize({ width, height: 800 });
      for (const name of ["动作执行器", "动作设计器"]) {
        await button(name).click();
        if (name === "动作执行器") await page.getByText("运行成功", { exact: true }).waitFor();
        const overflow = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth);
        assert.equal(overflow, false, name + " 在 " + width + "px 溢出");
      }
    }
    assert.deepEqual(errors, []);
    console.log("新建、导入、错误回跳、分支编辑、撤销和四档宽度通过，无外部请求");
  } finally {
    await browser.close();
  }
}
async function verifyCompatibility({ page, dir, exe, inputField, outputField, button }) {
  const upload = async (text) =>
    page.locator("#file").setInputFiles({
      name: "兼容动作.json",
      mimeType: "application/json",
      buffer: Buffer.from(text),
    });
  const exported = path.join(dir, "compat.json");
  const download = async () => {
    const event = page.waitForEvent("download");
    await button("导出").click();
    await (await event).saveAs(exported);
    return fs.readFileSync(exported, "utf8");
  };
  // 层次与字母大小写刻意不同。用原始数字记号比较，不能让测试自己的 JSON.parse 舍入。
  const number = "9007199254740993";
  const payload = (replacement) => JSON.stringify({
    Variables: [
      { Key: "原文", VarType: 0, DefaultValue: "A-B" },
      { Key: "结果", Type: 0, IsOutput: true },
    ],
    Steps: [
      {
        StepRunnerKey: "SYS:StrReplace",
        Inputs: { "Input.VaR": "原文", Old: { Value: "-" }, NEW: { Value: replacement, hint: "保留" } },
        Outputs: { Output: { VarKey: "结果", note: "保留" } },
      },
      { StepRunnerKey: "sys:stop", InputParams: { Return: { VarKey: "结果" } } },
    ],
    unknownNumber: "large",
  }).replace('"large"', number);
  const asItem = (data) => ({
    ItemData: JSON.stringify({
      OperationType: "xAction",
      Presentation: { Title: "多层 JSON 往返" },
      OperationPayload: JSON.stringify({ Data: data, note: "外层" }),
    }),
    source: "synthetic",
  });
  const original = asItem(" " + payload("/") + "\n");
  await upload("\uFEFF" + JSON.stringify(original));
  await page.getByText("多层 JSON 往返", { exact: true }).waitFor();
  assert.equal(await inputField("input").inputValue(), "原文");
  assert.equal(await outputField("output").inputValue(), "结果");
  assert.deepEqual(JSON.parse(await download()), original);
  await inputField("new").fill("·");
  await page.locator('[data-do="undo"]').click();
  assert.deepEqual(JSON.parse(await download()), original);
  await page.locator('[data-do="redo"]').click();
  const edited = await download();
  assert.deepEqual(JSON.parse(edited), asItem(payload("·")));
  const result = JSON.parse(execFileSync(exe, ["run", exported], { encoding: "utf8" }));
  assert.equal(result.outputs.结果, "A·B");
  assert.equal(result.returnValue, "A·B");
  await upload(edited);
  await page.locator("#toast").filter({ hasText: "已导入动作" }).waitFor();
  await page.keyboard.press("F5");
  await page.getByText("运行成功", { exact: true }).waitFor();
  assert.equal(await page.locator(".returned").innerText(), result.returnValue);
  await button("动作设计器").click();

  const aliases = {
    presentation: { title: "保留别名" },
    operationPayload: {
      data: {
        variables: [{ Name: "数值", varType: 12, Default: "large" }],
        steps: [
          { Key: "sys:assign", Inputs: { "Input.var": "数值" }, outputs: { "output.VAR": "数值" } },
          { key: "sys:stop", inputs: { "return.var": "数值" } },
        ],
      },
    },
  };
  const aliasText = JSON.stringify(aliases).replace('"large"', number);
  await upload(aliasText);
  await page.getByText("保留别名", { exact: true }).waitFor();
  assert.equal(await inputField("input").inputValue(), "数值");
  assert.equal(await outputField("output").inputValue(), "数值");
  await page.locator('[data-kind="input"]').click();
  await inputField("input").fill("42");
  const changed = await download();
  assert(changed.includes('"Default": ' + number));
  const step = JSON.parse(changed).operationPayload.data.steps[0];
  assert.deepEqual(step, { ...aliases.operationPayload.data.steps[0], Inputs: { Input: "42" } });
  await page.locator('[data-kind="input"]').click();
  assert.equal((await download()).replace(/\s+/g, ""), aliasText);
  await page.locator('[data-do="vars"]').click();
  await page.locator('[data-do="var-0"]').click();
  assert.equal(await page.locator("#vardefault").inputValue(), number);
  await page.locator("#isout").check();
  await page.getByRole("dialog").getByRole("button", { name: "确定", exact: true }).click();
  const flagged = await download();
  assert(flagged.includes('"Default": ' + number));
  assert.deepEqual(JSON.parse(flagged.replace(number, '"large"')).operationPayload.data.variables[0], {
    Name: "数值", varType: 12, Default: "large", isOutput: true,
  });
  await page.locator('[data-do="undo"]').click();
  await upload('{"steps":[{"stepRunnerKey":"sys:assign","inputs":{},"InputParams":{}}]}');
  await page.getByText(/无法无损编辑重复字段/).waitFor();
  await upload('{"steps":[{"stepRunnerKey":"sys:assign","inputs":{"input":1,"Input.Var":"x"}}]}');
  await page.getByText(/无法无损编辑重复参数/).waitFor();
  await upload('{"steps":[],"metadata":1e500}');
  await page.getByText(/无法无损编辑此大数/).waitFor();
  assert.equal((await download()).replace(/\s+/g, ""), aliasText);
  console.log("嵌套字符串、大小写、紧凑参数、大整数、冲突拒绝与撤销通过，重新导入后 CLI 与浏览器结果一致");
}
verify().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
