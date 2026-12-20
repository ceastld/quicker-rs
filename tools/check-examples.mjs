// 只在临时工作区运行合成数据。qk-run 把剪贴板、通知等记录为内存事件。
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const cli = join(root, "target", "release", process.platform === "win32" ? "qk-run.exe" : "qk-run");
if (!existsSync(cli)) throw Error("请先执行 cargo build -p quicker-engine --release --locked");
const base = resolve(tmpdir());
const workspace = mkdtempSync(join(base, "quicker-examples-"));
const normalize = (value) => value.replaceAll("\r\n", "\n");
const verified = new Set();
function run(key, args, expectedError) {
  const file = join(root, "examples", "actions", key + ".json");
  const command = spawnSync(cli, ["run", file, ...args], {
    cwd: workspace,
    encoding: "utf8",
    maxBuffer: 8 * 1024 * 1024,
    timeout: 20000,
  });
  if (command.error) throw command.error;
  if (expectedError) {
    assert.equal(command.status, 1, key + " 应在未授权或输入无效时停止");
    const error = JSON.parse(command.stderr);
    assert.equal(error.code, expectedError, command.stderr);
    return error;
  }
  assert.equal(command.status, 0, key + " " + command.stderr);
  const report = JSON.parse(command.stdout);
  assert.equal(report.ok, true);
  assert.deepEqual(report.warnings, [], key + " 不应有警告");
  verified.add(key);
  return report;
}
function copied(key, args, expected) {
  const report = run(key, args);
  assert.equal(normalize(report.returnValue), expected, key);
  assert.deepEqual(
    report.events.filter((e) => e.kind === "clipboard").map((e) => normalize(e.text)),
    [expected],
  );
  return report;
}
try {
  for (const [url, expected] of [
    [
      "https://example.test/a?utm_source=email&id=5&gclid=6&page=3#doc",
      "https://example.test/a?id=5&page=3#doc",
    ],
    ["https://example.test/?FBCLID=x&utm_medium=x#part", "https://example.test/#part"],
    [
      "https://example.test/?a=1&a=2&next=a%26b#fbclid=z",
      "https://example.test/?a=1&a=2&next=a%26b#fbclid=z",
    ],
    ["https://example.test/#x", "https://example.test/#x"],
  ])
    copied("clean-link", ["--selection", url], expected);
  run("clean-link", ["--selection", "这不是链接"], "STEP_FAILED");
  const list = copied(
    "unique-clipboard",
    ["--clipboard", "  采购  \r\n   \r\n复核\n采购\n归档\n复核"],
    "采购\n复核\n归档",
  );
  assert.equal(list.outputs.数量, 3);
  assert.deepEqual(run("unique-clipboard", ["--clipboard", "  \r\n "]).events, []);
  copied("quote-selection", ["--selection", "第一段\n\n第二段"], "> 第一段\n> \n> 第二段");
  copied(
    "meeting-range",
    ["--selection", "2024-02-29 23:40", "--inputs", JSON.stringify({ 分钟数: "35" })],
    "会议时间 2024-02-29 23:40 至 2024-03-01 00:15",
  );
  const data = JSON.stringify([
    { 项目: "调研,复核", 数量: 3 },
    { 项目: '验收"完成"', 数量: 4 },
  ]);
  const table = run("json-csv", ["--clipboard", data]);
  assert.equal(table.outputs.行数, 2);
  assert.equal(normalize(table.returnValue).trimEnd(), '项目,数量\n"调研,复核",3\n"验收""完成""",4');
  assert.equal(table.events.find((e) => e.kind === "clipboard").text, table.returnValue);
  const source = join(workspace, "notes.md");
  const tasks = join(workspace, "pending.txt");
  const sample = "# 会议纪要\n- [x] 准备材料\n- [ ] 核对数据\n* [ ] 提交报告\n";
  const jsInput = ["--selection", sample];
  const jsDenied = run("js-summary", jsInput, "PERMISSION");
  assert.match(jsDenied.runner, /jsscript/);
  const summary = run("js-summary", ["--allow-js", ...jsInput]);
  assert.equal(summary.outputs.返回码, 0);
  assert.equal(summary.outputs.任务数, 3);
  assert.equal(summary.outputs.已完成, 1);
  assert.equal(summary.outputs.待办数, 2);
  assert.deepEqual(summary.outputs.预览, ["1. 核对数据", "2. 提交报告"]);
  assert.equal(normalize(summary.returnValue), "已完成 1 / 3，待办 2\n1. 核对数据\n2. 提交报告");
  assert.equal(summary.returnValue, summary.outputs.摘要);
  assert.deepEqual(summary.events, []);
  const limited = run("js-summary", [
    "--allow-js", "--selection", "- [X] 复核\r\n+ [ ] 归档\r\n  - [ ] 发布",
    "--inputs", JSON.stringify({ 显示上限: 1 }),
  ]);
  assert.equal(normalize(limited.returnValue), "已完成 1 / 3，待办 2\n1. 归档");
  assert.equal(run("js-summary", ["--allow-js", "--selection", "没有清单"]).returnValue, "已完成 0 / 0，待办 0");
  run("js-summary", ["--allow-js", ...jsInput, "--inputs", JSON.stringify({ 显示上限: 0 })], "STEP_FAILED");
  writeFileSync(source, sample);
  const access = ["--workspace", workspace];
  const blank = join(workspace, "demo-pages.pdf");
  const rotated = join(workspace, "demo-rotated.pdf");
  run("pdf-workflow", [], "PERMISSION");
  run("pdf-workflow", access, "PERMISSION");
  assert(!existsSync(blank) && !existsSync(rotated));
  const pdf = run("pdf-workflow", [...access, "--write"]);
  assert.equal(pdf.returnValue, rotated);
  assert.equal(pdf.outputs.源文件, blank);
  assert.equal(pdf.outputs.旋转文件, rotated);
  assert.equal(pdf.outputs.页数, 3);
  assert.equal(pdf.outputs.校验通过, true);
  assert.deepEqual([pdf.outputs.第一页角度, pdf.outputs.第二页角度, pdf.outputs.第三页角度], [0, 90, 0]);
  const originals = [blank, rotated].map(path => readFileSync(path));
  for (const bytes of originals) assert.equal(bytes.subarray(0, 5).toString(), "%PDF-");
  assert.notDeepEqual(originals[0], originals[1]);
  run("pdf-workflow", [...access, "--write"], "ACTION_FAILED");
  assert.deepEqual([blank, rotated].map(path => readFileSync(path)), originals);
  run("extract-tasks", access, "PERMISSION");
  assert(!existsSync(tasks));
  const file = run("extract-tasks", [...access, "--write"]);
  assert.equal(normalize(file.returnValue), "- [ ] 核对数据\n* [ ] 提交报告");
  assert.equal(normalize(readFileSync(tasks, "utf8")).trimEnd(), normalize(file.returnValue));
  assert.equal(readFileSync(source, "utf8"), sample);
  run("extract-tasks", [...access, "--write"], "STEP_FAILED");
  const xlsx = join(workspace, "tasks.xlsx");
  run("tasks-to-excel", access, "PERMISSION");
  assert(!existsSync(xlsx));
  const workbook = run("tasks-to-excel", [...access, "--write"]);
  assert.equal(workbook.returnValue, "tasks.xlsx");
  assert.equal(workbook.outputs.任务数, 2);
  assert.deepEqual(workbook.outputs.回读, { 首项: "核对数据", 状态: "待办" });
  const original = readFileSync(xlsx);
  assert.equal(original.subarray(0, 4).toString("hex"), "504b0304");
  run("tasks-to-excel", [...access, "--write"], "STEP_FAILED");
  assert.deepEqual(readFileSync(xlsx), original);
  assert.equal(readFileSync(source, "utf8"), sample);
  const text = "https://example.test/event?id=42";
  const qr = run("qr-roundtrip", ["--selection", text, ...access, "--write"]);
  assert.equal(qr.outputs.一致, true);
  assert.equal(qr.returnValue, text);
  assert.equal(
    readFileSync(join(workspace, "share.png")).subarray(0, 8).toString("hex"),
    "89504e470d0a1a0a",
  );
  const denied = run("window-card", [], "PERMISSION");
  assert.match(denied.runner, /getwindowtitle/);
  const noModel = run("meeting-actions", ["--selection","明天评审"], "PERMISSION");
  assert.match(noModel.runner, /aiextract/);
  console.log(verified.size + " 个动作通过真实 CLI 验收，未授权的桌面和模型动作按预期停止。");
} finally {
  if (dirname(workspace) === base && workspace.startsWith(join(base, "quicker-examples-")))
    rmSync(workspace, { recursive: true });
}
