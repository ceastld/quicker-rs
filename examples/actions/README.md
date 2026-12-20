# 日常动作示例

这些 JSON 可以直接导入 Quicker Studio。每个动作都可单独使用，所有子程序随动作保存。命令行中的选区、剪贴板和通知都使用内存模拟，不接触当前桌面。

## 一次验证所有示例

在仓库根目录运行以下命令。需要 Rust 和 Node.js。

```powershell
cargo build -p quicker-engine --release --locked
node tools/check-examples.mjs
```

脚本使用合成输入。文件和二维码测试会新建临时目录，完成后删除本次创建的目录。脚本还会检查写入权限不足、文件已存在、链接无效和桌面能力不可用时的错误。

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

这两例需要本地工作目录的读写权限。下面的 PowerShell 命令创建独立目录，并保留结果以便查看。使用新的目标文件名或新的目录重复演示。

```powershell
$cli = ".\target\release\qk-run.exe"
$work = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
Set-Content -LiteralPath (Join-Path $work.FullName 'notes.md') -Encoding utf8 -Value @(
    '- [x] 准备材料'
    '- [ ] 核对数据'
    '* [ ] 提交报告'
)
& $cli run examples/actions/extract-tasks.json --workspace $work.FullName --write
& $cli run examples/actions/qr-roundtrip.json --workspace $work.FullName --write --selection 'https://example.test/meeting/42'
Get-ChildItem -LiteralPath $work.FullName
```

- [提取未完成任务](extract-tasks.json) 从 UTF-8 文件 `notes.md` 提取以 `- [ ]` 或 `* [ ]` 开头的行，保存到 `pending.txt`。可改输入变量「来源」和「目标」。没有匹配项或目标文件已存在时停止。
- [二维码回读](qr-roundtrip.json) 将选区编码成 `share.png`，重新读取文件并识别二维码，与输入逐字比较。「一致」为真表示核验通过。输入变量「目标」可另行指定 PNG 文件名。

## 仅限 Windows 桌面

[当前窗口信息](window-card.json) 读取触发时的前台窗口标题、程序路径、进程号和窗口句柄，显示在文本窗口。重复运行会更新已有窗口。请通过 Windows 桌面宿主在需要查看的窗口上触发。离线 CLI 和浏览器均不提供真实前台窗口，自动测试只验证权限拒绝，不会伪造窗口内容。
