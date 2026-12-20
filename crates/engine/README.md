# Quicker 动作执行引擎

`quicker-engine` 将组合动作 JSON 编译为可复用的程序。`qk-run` 是命令行宿主，默认在内存中模拟桌面。两者均可单独构建，无需 GPUI、WebView、Node.js、.NET 或账号服务。

## 两分钟跑通

在仓库根目录用 PowerShell 和 Rust 1.95 或更高版本执行。示例会取模拟选区、删除空行和重复行，保留行内空格，写入内存剪贴板并返回处理结果。

```powershell
cargo build --locked --release -p quicker-engine
$qk = '.\target\release\qk-run.exe'
& $qk run .\crates\engine\examples\clean-lines.json --selection " 甲`r`n乙`r`n 甲 " --trace
& $qk modules
```

预期 `outputs.行数` 为 2，`returnValue` 为 `甲\r\n乙`。标准输出只有 JSON，轨迹和错误写到标准错误。错误退出码为 1。可用 `run -` 从标准输入读取 JSON，也可把 `--selection` 或 `--clipboard` 设为 `-` 从标准输入读取文本，一次只能使用一处。

| 参数 | 作用 |
| --- | --- |
| `--inputs '{"名称":"内容"}'` 或 `--inputs '@input.json'` | 按声明的输入变量名传入 JSON 值 |
| `--param 文本` | 设置 `quicker_in_param` |
| `--selection 文本`、`--clipboard 文本` | 设置内存选区和剪贴板，不读写真实桌面 |
| `--library 子程序.json` | 加载一个公共子程序，可重复指定 |
| `--action 动作.json` | 注册一个同步调用的动作，可重复指定 |
| `--trace` | 成功后逐行输出步骤号、作用域、路径、执行器和调用深度 |
| `--max-steps 100000`、`--timeout 30000` | 单次运行的总步数与毫秒上限，循环迭代也计入预算 |
| `--allow-dir 目录` | 兼容模式，仅枚举指定目录顶层的普通文件、查询长度和 SHA-256 等基本信息 |
| `--workspace 目录` | 允许读取指定目录及子目录。与 `--allow-dir` 互斥 |
| `--write` | 需同时指定 `--workspace`，允许在工作区内创建、追加、复制、移动、压缩或解压文件 |
| `--allow-origin https://example.org` | 允许指定来源的 HTTP 请求和下载。多个来源分别指定，可重复使用 |
| `--ai-config <文件或->` | 读取本次运行的模型配置 JSON。仍需独立传入匹配的 `--allow-origin` |
| `--allow-js` | 仅为本次动作开启 QuickJS 脚本步骤 |

模型配置使用 `endpoint`、`model` 和可选的 `apiKey`。接口地址必须是完整的 HTTPS Chat Completions 地址，回环服务支持 HTTP。推荐从标准输入提供含凭据的配置，不要把密钥写进动作。命令行传入的来源授权也适用于该动作的普通 HTTP 步骤。Windows 管理页的模型授权与普通 HTTP 分开确认。

```json
{"endpoint":"http://127.0.0.1:11434/v1/chat/completions","model":"local-model"}
```

JavaScript 步骤每次启动独立的 QuickJS 上下文，限制脚本大小 512 KiB、内存 32 MiB、单步时限 5 秒，并受动作取消和总时限约束。必须定义 `exec()`，返回整数 0 或不返回值表示成功。`quickerGetVar` 读取当前作用域，`quickerSetVar` 只写已声明的变量，结果先验证再提交。`log` 和 `alert` 产生事件。宿主未注册文件、网络、CLR 或 Node 接口，脚本仍可为后续步骤提供输入，只应授权可信动作。

运行结果包含 `returnValue`、`outputs`、`variables`、`events`、`steps` 和 `warnings`。错误对象包含 `code` 和 `message`，步骤错误还包含 `scope`、`path` 和 `runner`。结果可能包含选区、剪贴板或其他私有内容，请勿将实际数据提交到仓库。

## 操作示例

下面的命令沿用上文的 `$qk`。第一个动作只查询示例文件，`returnValue` 应为 `true`。相对路径从工作区根目录解析。

```powershell
@'
{
  "variables": [{"key":"found","type":2}],
  "steps": [
    {"stepRunnerKey":"sys:checkpathexists",
     "inputParams":{"path":"clean-lines.json"},
     "outputParams":{"isFile":"found"}},
    {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"found"}}}
  ]
}
'@ | & $qk run - --workspace .\crates\engine\examples
```

第二个动作使用 SQLite 内存库和命名参数，无需文件或网络授权，`returnValue` 应为 `42`。

```powershell
@'
{
  "variables": [{"key":"n","type":12}],
  "steps": [
    {"stepRunnerKey":"sys:dboperation",
     "inputParams":{"dbType":"sqlite","connectionString":"Data Source=:memory:",
                    "operationType":"ExecuteScalar","sql":"select :x + 1","sqlParam":{"x":41}},
     "outputParams":{"scalarResult":"n"}},
    {"stepRunnerKey":"sys:stop","inputParams":{"return":{"varKey":"n"}}}
  ]
}
'@ | & $qk run -
```

下载需要同时授予网络来源和工作区写入权限。例如，若动作 `download.json` 从 `https://example.org` 下载并保存到已有的 `.\out` 目录，可执行 `& $qk run .\download.json --allow-origin https://example.org --workspace .\out --write`。`savePath` 填工作区内的目录，`saveName` 只填文件名。默认遇到重名会失败，`autoRename` 可尝试追加数字后缀。

## 已实现的范围

`qk-run modules` 输出当前版本登记的执行器名，实际可用的操作取决于宿主、参数和授权。命令行只记录文本输出、通知、发送按键和打开网址等事件，不操作真实桌面。

| 范围 | 可用操作与主要限制 |
| --- | --- |
| 流程和变量 | 分组、条件、循环、跳出与继续、延迟、停止、内嵌与公共子程序、同步动作调用。支持 `varKey`、旧式 `.var`、`var:`、词典字段、`[cliptext]` 和 `quicker_in_param` |
| 表达式 | 支持 `$$共 {行数} 行` 插值和 `$={文本}.Trim().Length > 0` 等受限表达式。支持短路、`?.`、`?[]`、按 UTF-16 计数的字符串、列表与词典方法、部分日期格式及 Convert、Math 方法，见[可执行示例](tests/expressions.rs)。外部输入字符串按数据处理 |
| 文本与数据 | 正则、列表、词典、JSON 路径、表格筛选和更新、CSV/JSON 导入、时间计算、进制、颜色、摘要与 HMAC 等 |
| 文件 | 文本读写、路径组合、文件属性与摘要、目录筛选、复制与移动、ZIP、一次性文件监控。支持 UTF-8、UTF-16、UTF-32、ASCII、GBK 等。写入已有文本文件需明确指定 `appendMode`。不支持覆盖、删除、回收站或加密 ZIP |
| 图片 | 读写图片、查看 EXIF、缩放、旋转、灰度、反色、生成图标、转换 Base64 和处理二维码。图片变量以 `data:image/...` URL 传递 |
| 网络和 HTML | `http`、`download` 使用 HTTP(S)，自动重定向限同源。支持文本、JSON 和表单请求体。不允许跳过证书校验，暂不支持 SSE 或强制代理。`htmlextract` 可直接解析已有 HTML，支持 CSS 选择器和简单 XPath |
| SQLite | `dboperation` 支持 `Execute`、`Query` 和 `ExecuteScalar`。同次运行共享内存库，已有文件库只读加载。`timeoutSeconds` 留空或填 0 时默认 5 秒，最多 30 秒 |
| Windows 桌面 | 窗口与进程、键鼠、真实剪贴板、资源管理器、表单、截图、图像查找、本机 OCR、进度显示等。部分操作要求目标窗口仍处于前台，OCR 依赖已安装的识别语言 |

## 权限与运行限制

原生宿主的工作簿步骤支持 XLSX 的新建、读取、工作表、单元格、数据表、合并区域、冻结和筛选。句柄仅在一次动作内有效。保存时构建一个新文件，复杂样式、图表和宏不会保留。PDF 支持未加密文件的创建、信息读写、图片转页、合并、拆分、提取、删除及旋转页面。页面重建可能移除表单、书签和批注。两个模块都要求使用新文件名，拆分中断时已写好的独立页面会保留。

- 授权覆盖本次动作及其调用的子程序和其他动作。`--allow-origin` 按协议、主机和端口匹配，覆盖该来源下的所有路径。请只向可信动作开放必要的目录和网络来源，尤其注意同时获准读取文件和发送请求的动作。
- Windows 宿主会按需请求目录、写入和联网授权。`sys:run` 启动程序前显示程序路径、参数和工作目录，请逐项核对。仅支持当前普通用户和普通窗口模式。启动的程序可自行访问工作区外的资源。
- 工作区文件接口拒绝越界路径、链接和云盘占位文件。单次目录扫描或 ZIP 最多 10,000 项，ZIP 未压缩数据总量最多 128 MiB。文件监控支持 `wait`，最长 30 秒，轮询可能错过短暂变化。
- 文本读取、图片文件和 HTTP 响应各限 16 MiB。图片单边最多 16,384 像素，总面积最多 16,777,216 像素。SQLite 文件最多 32 MiB，单次查询结果最多 10,000 行且估算大小不超过 8 MiB。
- 默认总时限 30 秒，工作量预算 100,000，调用深度 32。循环迭代也消耗预算，`steps` 只统计执行的步骤。运行中计入预算的数据写入累计上限为 64 MiB。
- `stopIfFail=false` 或分组的 `skipErr=true` 可让部分失败继续执行。请检查 `isSuccess`、`errorMessage` 和报告中的 `warnings`。权限拒绝、运行取消和资源上限等错误仍会终止动作。
- 取消与超时会在步骤、循环、等待及原生读写边界检查。系统对话框可能需要用户先关闭，阻塞中的系统调用也可能延后返回。已发出的请求、已启动的程序和已发生的文件或桌面操作无法回滚。

## 保存动作状态

只有标记 `saveState` 的变量和 `statestorage` 显式写入的状态会进入状态存储。整次动作成功时提交变更。默认状态只在同一个 `Engine` 中保留，不同 `qk-run` 进程各自独立。

Windows 宿主通过 `StateStore` 接入当前用户的 DPAPI，默认保存在 `%APPDATA%\QuickerRS\state-v1`。常驻执行器指定 `--profile` 时使用相应配置目录。本地动作按文件路径隔离，Next 按账号作用域隔离，同账号的不同动作可共享全局键。不同键的并发变更会合并，同一键冲突返回 `STATE_CONFLICT`。单个状态文件上限为 16 MiB、10,000 条。

## 嵌入 Rust 程序

下面函数的 `source` 使用 [clean-lines.json](examples/clean-lines.json) 的内容。

```rust
use quicker_engine::{Engine, MemoryHost, Options, Program, Result};

fn run(source: &str) -> Result<()> {
    let mut engine = Engine::new();
    engine.register("clean", Program::compile(source)?)?;
    engine.check("clean", false)?;

    let mut host = MemoryHost {
        selection: Some(" A\n A\n B ".into()),
        ..Default::default()
    };
    let result = engine.run("clean", &Options::default(), &mut host)?;
    assert_eq!(result.return_value, "A\r\nB");
    Ok(())
}
```

1. 先用 `Program::compile` 解析动作。可接受 xAction、xSubProgram、裸 steps、Next 导出的 itemData、字符串化的 operationPayload 和旧 Data 包装。
2. 用 `register` 和 `register_library` 登记动作及公共子程序，然后调用 `Engine::check` 预检静态依赖。第二个参数控制预检是否允许文件步骤，实际权限由宿主在执行时检查。已禁用的步骤会跳过，未知执行器即使位于未进入的分支也会导致编译失败。
3. 可复用同一个 `Engine` 和静态正则，每次运行创建独立变量帧。通过 `Host` 提供选区、事件处理和桌面调用。需要自定义持久化时调用 `Engine::set_state_store`。
4. 每次运行用同一份 `Options` 创建 `native::Resources::for_run(&options)`，根据授权设置 `root`、`writable` 并调用 `allow_origin`。不要跨动作复用授权对象。浏览器构建不包含这些原生模块。
5. 保留 `Options.cancel` 的克隆，在其他线程调用 `cancel.store(true, std::sync::atomic::Ordering::Relaxed)` 可请求取消。自定义宿主应在确认框返回后、外部操作之前及等待循环中调用 `Resources::check`。

扩展执行器时，在 [model.rs](src/model.rs) 注册模块名，在 [steps.rs](src/steps.rs)、[runtime.rs](src/runtime.rs) 或对应宿主实现语义，并添加回归测试。可参考 [原生步骤测试](tests/native.rs) 和 [文件测试](tests/files.rs)。

## 验证

```powershell
cargo test --locked --release -p quicker-engine
cargo run --locked --release -p quicker-engine --example latency
```

性能示例测量同一进程内编译、首次执行、5000 次热运行的中位数和第 95 百分位，不含桌面 I/O 与进程启动。
