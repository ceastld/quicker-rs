// 使用普通 Playwright 做交付文件的离线验收，不依赖开发服务器。
const { chromium } = require("playwright");
const { pathToFileURL } = require("node:url");
const path = require("node:path");
const fs = require("node:fs");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");

async function verify() {
  const root = path.resolve(__dirname, "..");
  const dir = path.join(root, "output", "playwright");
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
    const file = pathToFileURL(path.join(root, "dist", "Quicker-Studio.html")).href;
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
verify().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
