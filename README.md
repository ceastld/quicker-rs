# Quicker RS

Windows 快捷动作面板，使用 Rust、[GPUI](https://www.gpui.rs/) 和 Win32 编写。按 **Ctrl + Alt + Space** 在鼠标旁打开面板，点击动作或按角标对应的键执行。

## Windows 常驻执行器

双击 **quicker-daemon.exe** 即可启动。第一次可以按 **Ctrl + Alt + F9** 或 **Ctrl + Alt + 鼠标中键**，内置动作会显示当前时间，管理窗口底部会显示执行步数和耗时。使用系统的专注模式时通知可能不弹出。

1. 点击「登录 / 账号」登录 Quicker Next 并拉取数据。已有 Quicker RS 缓存时会自动加载。按名称或 ID 搜索动作，选中后查看支持情况。
2. 在「快捷键或鼠标组合」里键入 `Ctrl+Alt+K`、`Shift+X1` 等，点击「绑定 / 更新」。需要同一动作使用多个触发方式，点击「新绑定」再填下一组。也可以选择「本地 JSON」打开设计器导出的动作。
3. 点击「收起到托盘」后切回目标程序触发。左击托盘图标管理绑定，右击可暂停、重载或退出。关闭管理窗口会继续监听。程序不会自行添加开机启动项。

执行器是单独构建的 Rust + Win32 程序，可独立于设计器和 GPUI 面板常驻。组合动作提前编译，触发时由原生线程运行。桌面动作可实际输入按键、文字和修改剪贴板，请只绑定可信动作。鼠标消息会继续传给原应用。

单独构建执行器用 `cargo build --locked --release -p quicker-windows --bin quicker-daemon`。详见 [绑定规则、缓存及联调](crates/windows/README.md)。

## Quicker Studio 离线预览

用 Edge 或 Chrome 打开 `dist/Quicker-Studio.html`，在顶部切换 **动作设计器** 和 **动作执行器**。页面内置 Rust 引擎的 WebAssembly 构建，打开后不需要服务、网络或账号。首次从源码构建需要 Rust 和 Node.js 22+。

```powershell
rustup target add wasm32-unknown-unknown
node ui/build.mjs
```

在设计器里选择第 3 步「列表去重」，把右侧的「操作方式」改成「升序排列」。按 **F5** 运行，示例会从返回 4 项变为返回 6 项。点执行轨迹里的第 3 步可以对照输入列表和变量，再点「编辑此步骤」回到设计器。按 **Ctrl + S** 导出 JSON，编辑内容只保留在当前页面，刷新或关闭前请先导出。

![动作设计器](docs/designer.png)

![动作执行器](docs/runner.png)

可从步骤库添加 17 种常用步骤，拖动调整顺序，也可以使用 **Alt + ↑ / ↓**。支持导入包含 `steps` 的动作或包装为 `operationPayload` 的 JSON。部分执行器只有 JSON 编辑方式。详情见 [Studio 说明](ui/README.md)。

预览使用模拟选区和内存剪贴板。按键、通知、网址等桌面操作只显示为事件，等待时间由虚拟时钟推进。只有点击「复制」才会将返回结果复制到系统剪贴板。

## 动作执行引擎

独立的 [quicker-engine](crates/engine/README.md) 可以直接运行 Quicker 组合动作 JSON。无需启动面板、安装 Node.js 或登录。命令行使用内存宿主，不修改系统剪贴板。

```powershell
cargo build --locked --release -p quicker-engine
.\target\release\qk-run.exe run .\crates\engine\examples\clean-lines.json --selection " 甲`r`n乙`r`n 甲 " --trace
```

面板会编译 Next 快照中的动作和公共子程序。也可在「添加 → 组合动作」中填写可信 JSON 文件的绝对路径，不依赖账号数据。下次执行时会检查文件版本，有变化就重新编译。本地文件可使用内嵌子程序，引用公共子程序时请在 Next 中同步整套动作或用命令行指定 `--library`。

**桌面宿主会执行真实操作。** 选区通过 Ctrl + C 获取，粘贴模式会写入剪贴板并发送 Ctrl + V。只从原窗口读取选区并检查输入焦点。打开网址前需要确认。桌面宿主未开放文件访问。新动作建议先用命令行和模拟数据检查输出。

![Quicker RS 在 Windows 上的面板截图](docs/panel.png)

## 使用自己的 Quicker 数据

1. 打开面板，点击 **登录** 或按 **Ctrl + L**。首次使用默认选择线上工作台 `https://quicker.alinko.cc`。如要连接本机服务，在 Quicker Next 目录执行 `npm start` 并选择 `http://127.0.0.1:5088`。登录信息会发送到所选工作台，请先核对地址。
2. 输入 Quicker 邮箱或用户名和密码，或者切换到「临时令牌」。点击「登录并拉取」。默认登录只在本次运行中有效。个人设备上可勾选「在本机记住登录」，最长 7 天，实际期限由工作台和 Quicker 授权决定。
3. 按 **F6** 或单击搜索栏里的标签切换视图。「场景」先显示前台进程的动作，再追加全局与公共动作。每个场景内置顶优先、按原顺序去重。没有匹配场景时显示全部账号动作。「全部」包括未放入面板的动作。「本地」保留独立的快捷动作列表。
4. 右键账号动作或选中后按 **F2**，点击「查看原文」检查 JSON。在本地绑定一个程序、快捷键或文本，保存后就能从原动作位置执行。绑定按工作台、账号和动作 ID 隔离。重新拉取、云端改名后仍然生效。点击「还原」删除绑定。

不支持的动作显示「待绑定」，点击会打开绑定窗口。云端动作请求打开文件、程序或网址时先展示目标供确认。拉取本身不执行任何动作，也不向账号写入动作或发布内容。

### 管理账号

点击 **账号** 或按 **Ctrl + L** 查看昵称、用户名、工作台地址、会话状态和最近拉取时间。按 **Ctrl + R** 或点击云朵图标直接刷新。刷新时先通过 `/api/session` 核验会话。过期后仍能查看离线面板，按 **Ctrl + R** 重新登录。

「切换账号」在新账号成功拉取后替换旧快照。登录失败会保留原来的动作。「退出登录」清除本机快照并请求工作台撤销会话。本地动作和绑定仍会保留。

<details>
<summary>查看 Windows 登录窗口</summary>

![登录 Quicker](docs/login.png)

</details>

### 读取范围与离线使用

- 通过会话接口 `/api/login` 登录，读取 `/api/catalog/refresh`、`/api/scenes` 和带有 key、etag 的 `/api/item`。拉取动作和公共子程序原文，按场景接口的投影排列动作。每次手动刷新检查目录，仅重新下载版本变化的正文。
- 本机只保留最近一次成功拉取的账号快照。断网、令牌无效、正文截断或版本冲突时保留上次快照。单个 HTTP 响应上限为 32 MiB，正文合计上限为 128 MiB。工作台跳过的场景会在摘要中标注。
- 快照位于 `%APPDATA%\QuickerRS\next.bin`，使用当前 Windows 用户的 DPAPI 加密。客户端不保存密码或临时令牌。只有勾选「记住登录」才会将会话 Cookie 和标签写入加密快照。未勾选时，重启后仍能用离线动作，但刷新需要重新登录。离线退出时服务端会话仍可能有效至过期。
- 本地动作和手动保存的绑定以明文写入 `actions.json`，清除快照时不会删除。请勿在绑定中存放密钥。工作台只在拉取或撤销会话时需要，使用离线面板无需启动 Next。

### 自己开发动作能力

普通动作从 [动作映射](src/next/mapping.rs) 的 `translate` 开始。组合动作从 [引擎步骤](crates/engine/src/steps.rs) 和 [运行时](crates/engine/src/runtime.rs) 开始。Windows 相关操作由 [桌面宿主](src/flow.rs) 处理，回归用例放在 [引擎测试](crates/engine/tests/runtime.rs) 或 [兼容测试](src/next/tests.rs)。

已接入普通文本、常用单组快捷键、单个 HTTP(S) 网址、无额外参数的启动或打开操作和部分动作链接。组合动作支持多步流程和受限表达式，具体范围见 [引擎文档](crates/engine/README.md)。自定义规则场景和任意脚本执行尚未实现。

如需模拟账号联调，按[联调步骤](crates/windows/README.md#联调)启动本机模拟服务，选择 `http://127.0.0.1:5098` 并使用模拟令牌 `one-shot`。

## 开始使用

双击 `quicker-rs.exe` 即可打开。需要安静启动时使用 `quicker-rs.exe --background`。再次启动会唤回已有实例。程序使用独立的托盘图标和配置目录，无需 .NET。

| 操作 | 方法 |
| --- | --- |
| 呼出或收起 | Ctrl + Alt + Space，或单击托盘图标打开 |
| 运行 | 单击、按 1 到 9、0、-、=，或方向键选择后按 Enter |
| 搜索 | 直接键入字母，例如 `jsq` 找计算器、`fz` 找复制。Backspace 删除，Esc 清空 |
| 翻页 | 滚轮、左右翻页按钮、Tab / Shift + Tab 或 PageUp / PageDown |
| 添加动作 | 点击「添加」或按 Ctrl + N |
| 编辑或删除 | 右键动作，或选中后按 F2 |
| 打开配置 | 点击「配置」、按 Ctrl + 逗号或使用托盘菜单 |
| 隐藏 | 无搜索内容时按 Esc、点击面板外部或右上角的 × |
| 退出 | 托盘图标右键菜单、Ctrl + Q 或 Alt + F4 |

首版内置 20 个动作。复制、粘贴等快捷键以及文本动作会先恢复呼出前的窗口。若焦点已切换、原窗口已关闭或修饰键仍按住，程序会取消输入。Windows 可能阻止普通进程向管理员窗口发送输入。

## 自定义动作

例如在编辑器中添加一个「常用签名」，选择「文本」，填入签名，进程填 `notepad.exe`，别名填 `qm`。切到记事本，在编辑区按热键，输入 `qm` 后回车。专属动作只在对应进程中显示，排在全局动作前面。程序按原进程的文件名匹配，留空即可全局显示。

设置保存在 `%APPDATA%\QuickerRS\actions.json`，首次运行自动生成。可以在界面中增删改，也可以直接调整 JSON 数组顺序。每次呼出都会重读文件，修改全局热键后可先从托盘打开一次。配置有误时会显示提示，保留上次成功加载的内容。完整示例见 [默认配置](assets/default.json)。

```json
{
  "hotkey": "Ctrl+Alt+Space",
  "middle_click": false,
  "actions": [
    { "name": "项目主页", "kind": "open", "value": "https://github.com/ceastld/quicker-rs", "alias": "home" },
    { "name": "保存", "kind": "keys", "value": "Ctrl+S", "app": "notepad.exe", "alias": "save" },
    { "name": "常用签名", "kind": "text", "value": "祝好！", "alias": "qm" }
  ]
}
```

- `open` 通过 Windows Shell 打开程序、文件、目录或网址。填目标本身，不加命令行参数。需要参数时可填 Windows 快捷方式（.lnk）的完整路径。
- `keys` 支持 Ctrl、Alt、Shift、Win 和单个主键。可用字母、数字、F1 到 F24、方向键、Space、Tab、Enter、Esc、Backspace、Delete、Insert、Home、End、PageUp、PageDown、-、=。
- `text` 使用 Unicode 输入，保留剪贴板。换行会发送回车，制表符会发送 Tab。内容以明文保存，请勿存放密码。只使用可信的配置文件。
- `flow` 指定本地组合动作 JSON 文件的绝对路径。使用内置引擎执行，不启动外部运行器。
- `alias` 可以填英文、拼音或首字母。内置别名可在默认配置中查看，自定义动作需要自己填写拼音。
- `middle_click` 设为 `true` 即可用鼠标中键呼出。程序只监听中键按下，原应用也会收到中键。和其他面板一起使用时建议保留默认值。

## 从源码构建

目标平台为 Windows x64。构建需要 Rust 1.95+ 的 MSVC 工具链、Visual Studio 2022 的「使用 C++ 的桌面开发」工作负载和 Windows SDK。运行需要 Direct3D 11 和 Visual C++ x64 运行库。

```powershell
cargo build --release --locked
.\target\release\quicker-rs.exe
```

如果机器上有多套 Rust，先用 `cargo -V` 检查版本。旧版 Cargo 在 PATH 中靠前时，可用 `rustup run stable cargo build --release --locked` 指定 rustup 安装的工具链。

检查改动可运行以下命令。

```powershell
cargo fmt --all -- --check
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
```

## 范围与许可

这是独立实现的早期版本。不会读取旧客户端的本地数据库，暂不支持动作包导入、完整组合动作运行时、账号写回或动作库发布。

本项目源码以 [MIT](LICENSE) 许可发布。第三方依赖适用各自的许可证。
