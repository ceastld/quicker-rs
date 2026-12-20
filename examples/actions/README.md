# 日常动作示例

这些 JSON 可以直接导入 Quicker Studio。每个动作都可单独使用，所有子程序随动作保存。命令行中的选区、剪贴板和通知都使用内存模拟，不接触当前桌面。

## 一次验证所有示例

在仓库根目录运行以下命令。需要 Rust 和 Node.js。

```powershell
cargo build -p quicker-engine --release --locked
node tools/check-examples.mjs
```

脚本使用合成输入。文件、Excel、PDF 和二维码测试会新建临时目录，完成后删除本次创建的目录。脚本还会检查未授权 JavaScript、写入权限不足、文件已存在、链接无效和桌面能力不可用时的错误。

## 选区与剪贴板

在设计器中导入文件后，切到动作执行器，在「选区」「剪贴板」或「变量」中填入对应输入，再按 F5。也可使用下列命令，查看返回报告中的 `returnValue` 和 `events`。

| 动作 | 输入与效果 |
| --- | --- |
| [清理链接](clean-link.json) | 选中一个 HTTP 或 HTTPS 链接。内置子程序逐项过滤 `utm_*`、`gclid`、`dclid`、`fbclid`、`msclkid`，保留其他参数的顺序、重复键和锚点。只处理文本，不访问链接。 |
| [整理清单](unique-clipboard.json) | 从剪贴板逐行读取，去掉首尾空白和空行，按首次出现的顺序去重。没有有效行时不写剪贴板。 |
| [引用选区](quote-selection.json) | 将选区每行转换为 Markdown 引用，保留段落间的空行。 |
| [会议起止时间](meeting-range.json) | 选中 `2026-12-31 23:40` 这样的本地日期时间，默认增加 45 分钟。可通过输入变量「分钟数」调整时长。 |
| [JSON 转 CSV](json-csv.json) | 剪贴板放入同结构的对象数组，用第一行的键作列名。导出含表头的 CSV，保留逗号和引号。 |

```powershell
$cli = ".\target\release\qk-run.exe"
& $cli run examples/actions/clean-link.json --selection 'https://example.test/docs?utm_source=chat&id=8#part'
& $cli run examples/actions/unique-clipboard.json --clipboard "采购`n复核`n采购"
& $cli run examples/actions/quote-selection.json --selection "第一段`n`n第二段"
& $cli run examples/actions/meeting-range.json --selection '2026-12-31 23:40'
'[{"项目":"设计","数量":2},{"项目":"测试","数量":3}]' | & $cli run examples/actions/json-csv.json --clipboard -
```

桌面宿主实际运行这些动作时，会将结果写入系统剪贴板。不要把包含敏感信息的链接或数据当作演示输入。

## 文件和图片

以下示例需要本地工作目录的读写权限。下面的 PowerShell 命令创建独立目录，并保留结果以便查看。使用新的目标文件名或新的目录重复演示。

```powershell
$cli = ".\target\release\qk-run.exe"
$work = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
Set-Content -LiteralPath (Join-Path $work.FullName 'notes.md') -Encoding utf8 -Value @(
    '- [x] 准备材料'
    '- [ ] 核对数据'
    '* [ ] 提交报告'
)
& $cli run examples/actions/extract-tasks.json --workspace $work.FullName --write
& $cli run examples/actions/tasks-to-excel.json --workspace $work.FullName --write
& $cli run examples/actions/qr-roundtrip.json --workspace $work.FullName --write --selection 'https://example.test/meeting/42'
Get-ChildItem -LiteralPath $work.FullName
```

- [提取未完成任务](extract-tasks.json) 从 UTF-8 文件 `notes.md` 提取以 `- [ ]` 或 `* [ ]` 开头的行，保存到 `pending.txt`。可改输入变量「来源」和「目标」。没有匹配项或目标文件已存在时停止。
- [未完成任务导出 Excel](tasks-to-excel.json) 独立读取 `notes.md`，将未完成事项写入 `tasks.xlsx` 的「待办」工作表，生成序号、任务和状态三列，冻结首行并启用筛选。无需安装 Excel。上例输出的「任务数」应为 2，「回读」中的「首项」应为「核对数据」。可通过「来源」和「目标」改变相对路径。没有匹配项或目标已存在时停止。
- [二维码回读](qr-roundtrip.json) 将选区编码成 `share.png`，重新读取文件并识别二维码，与输入逐字比较。「一致」为真表示核验通过。输入变量「目标」可另行指定 PNG 文件名。

## 离线汇总 Markdown 任务

[汇总任务进度](js-summary.json) 识别选区中以 `-`、`*` 或 `+` 开头的 Markdown 复选框。勾选标记 `[x]` 和 `[X]` 计入已完成任务，`[ ]` 计入待办。普通段落不参与统计。默认列出前三条待办，声明的输入变量「显示上限」可设为 1 到 50。

```powershell
$cli = ".\target\release\qk-run.exe"
$notes = "- [x] 准备材料`n- [ ] 核对数据`n* [ ] 提交报告"
& $cli run examples/actions/js-summary.json --selection $notes --allow-js
```

这段选区有三项任务，返回的摘要列出两项待办。

```text
已完成 1 / 3，待办 2
1. 核对数据
2. 提交报告
```

脚本通过 `quickerGetVar` 读取「原文」和「显示上限」，再用 `quickerSetVar` 写回「任务数」「已完成」「待办数」和「预览」。后续步骤将预览列表拼成「摘要」，同时作为 `returnValue` 返回。没有任务时返回零计数。

只对已审阅的动作指定 `--allow-js`。本例在本地 QuickJS 中运行，无需联网或文件权限，不写入剪贴板。省略授权时 CLI 会拒绝调用 JavaScript。浏览器执行器不提供此步骤。

## 创建并检查 PDF

[旋转第二页](pdf-workflow.json) 先创建三页纵向 A4 文档 `demo-pages.pdf`，仅将第二页顺时针旋转 90°，另存为 `demo-rotated.pdf`。动作重新读取输出文件，检查页数为 3，三页的角度依次为 0°、90°、0°。通过后「校验通过」为真，`returnValue` 是旋转后文件的绝对路径。

```powershell
$cli = ".\target\release\qk-run.exe"
$work = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
& $cli run examples/actions/pdf-workflow.json --workspace $work.FullName --write
Get-ChildItem -LiteralPath $work.FullName
```

无需提供现成 PDF。使用 `--workspace` 指定独立工作目录，并用 `--write` 允许新建文件。任一同名文件已存在时动作会停止，不覆盖文件。命令执行后保留两个文件供检查，重复演示请使用新目录。此模块只处理未加密文档。

## 仅限 Windows 桌面

[当前窗口信息](window-card.json) 读取触发时的前台窗口标题、程序路径、进程号和窗口句柄，显示在文本窗口。重复运行会更新已有窗口。请通过 Windows 桌面宿主在需要查看的窗口上触发。离线 CLI 和浏览器均不提供真实前台窗口，自动测试只验证权限拒绝，不会伪造窗口内容。

## 选中会议记录，提取待办并核对 Excel

[会议待办](meeting-actions.json)读取选中文本，在 `aiextract` 步骤请求结构化结果，校验每项都有任务、负责人和期限三个文本字段，再用 `excelreadwrite` 创建工作簿、填入数据、另存并读回首行。没有任务时不会创建文件。需要核对任务事实和人员，字段完整并不能说明提取准确。

先在 Windows 管理页的「模型设置」指定兼容 Chat Completions 且支持结构化输出的服务，再导入示例。使用可公开的演示选区，例如「会议决定由小林在本周五完成原型评审。」运行时会确认模型服务、工作目录和写入权限。输出默认为 `会议待办.xlsx`，遇到同名文件会停止。

自动测试使用回环模拟服务，数据不出本机。

```powershell
cargo test --release --locked -p quicker-engine --test ai selected_meeting_text_to_checked_workbook
```
