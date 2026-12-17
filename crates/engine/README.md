# Quicker 动作执行引擎

`quicker-engine` 是纯 Rust 库。`qk-run` 是这个库的离线命令行宿主。两者均可单独构建，不需要 GPUI、WebView、Node.js、.NET 或账号服务。

## 两分钟跑通

在仓库根目录执行。示例会取模拟选区、删除空行和重复行，保留行内空格，写入内存剪贴板并返回处理结果。

```powershell
cargo build --locked --release -p quicker-engine
.\target\release\qk-run.exe run .\crates\engine\examples\clean-lines.json --selection " 甲`r`n乙`r`n 甲 " --trace
.\target\release\qk-run.exe modules
```

预期 `outputs.行数` 为 2，`returnValue` 为 `甲\r\n乙`。标准输出只有 JSON，轨迹和错误写到标准错误。错误退出码为 1。可用 `run -` 从标准输入读取 JSON，也可把 `--selection` 或 `--clipboard` 设为 `-` 从标准输入读取文本，一次只能使用一处。

| 参数 | 作用 |
| --- | --- |
| `--inputs '{"名称":"内容"}'` 或 `--inputs @input.json` | 按声明的输入变量名传入 JSON 值 |
| `--param 文本` | 设置 `quicker_in_param` |
| `--selection 文本`、`--clipboard 文本` | 设置内存选区和剪贴板，不读写真实桌面 |
| `--library 子程序.json` | 加载一个公共子程序，可重复指定 |
| `--action 动作.json` | 注册一个同步调用的动作，可重复指定 |
| `--trace` | 成功后逐行输出步骤号、作用域、路径、执行器和调用深度 |
| `--max-steps 100000`、`--timeout 30000` | 单次运行的总步数与毫秒上限，循环迭代也计入预算 |
| `--allow-dir 目录` | 允许枚举指定目录顶层的普通文件、读取大小和 SHA-256，不开放文件写入 |

运行结果包含 `returnValue`、`outputs`、`variables`、`events`、`steps` 和 `warnings`。错误对象包含 `code` 和 `message`，步骤错误还包含 `scope`、`path` 和 `runner`。结果可能包含选区、剪贴板或其他私有内容，请勿将实际数据提交到仓库。

## 嵌入 Rust 程序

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
2. 用 `register` 注册动作，用 `register_library` 注册公共子程序。检查依赖要等注册结束后再调用 `check`。桌面严格预检静态引用和文件能力，动态调用目标无法预判时不会自动执行。
3. 重复使用同一个 `Engine` 即可复用编译结果和静态正则。每次调用创建独立变量帧。需要取消时，调用方可保留 `Options.cancel` 的克隆并设为 true。取消和超时在步骤、迭代和等待边界检查，无法中断正在阻塞的宿主调用。
4. 通过 `Host` 提供剪贴板、选区、文件和输出事件。命令行只记录输出，Windows 客户端会执行已支持的桌面操作。扩展步骤时，在 [model.rs](src/model.rs) 的模块清单登记，在 [steps.rs](src/steps.rs) 或 [runtime.rs](src/runtime.rs) 实现语义，并增加回归测试。

## 已实现的范围

- 流程控制支持分组、条件、循环、跳出与继续、延迟、停止、内嵌及公共子程序和同步调用组合动作。支持禁用、步骤后延迟、stopIfFail、skipErr 与 forcestop。
- 变量支持文本、数字、整数、布尔、列表、词典、表格及通用值。支持 varKey、旧式 .var、var: 参数、词典字段、`[cliptext]` 和 `quicker_in_param`。saveState 和 statestorage 在同一个引擎实例中保留，整体成功时提交，不跨进程持久化。已发生的桌面操作不能回滚。
- 表达式支持 `$$共 {行数} 行` 插值和 `$={文本}.Trim().Length > 0` 等受限表达式，含算术、比较、短路、条件、索引和部分字符串及数学方法。不会把外部传入的字符串当代码二次执行。
- 文本和数据支持正则提取与替换、拆分、连接、格式化、列表、词典、简单 JSON 路径和部分表格操作。文件能力限于命令行手动授权的目录枚举、文件名、大小与摘要及 CSV 导出。
- 不执行任意脚本或 C# 表达式，不支持多线程步骤、异步调用、网络请求和启动外部程序。模块名表示已支持部分操作，具体边界见 [steps.rs](src/steps.rs)。未知执行器会在编译时被拒绝，即使位于未进入的分支。运行时仍可能因参数、权限或宿主条件失败。

## 验证

```powershell
cargo test --locked --release -p quicker-engine
cargo run --locked --release -p quicker-engine --example latency
```

性能示例测量同一进程内编译、首次执行、5000 次热运行的中位数和第 95 百分位，不含桌面 I/O 与进程启动。
