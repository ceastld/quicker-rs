# Quicker RS 常驻执行器

`quicker-daemon.exe` 由 Rust 和 Win32 构建。默认静默启动到通知区域，左击图标才打开管理窗口。关闭窗口继续监听。右键菜单可打开快捷面板、启动同目录的 `Quicker-Studio.html`、刷新账号、暂停、恢复、重载配置和退出。未成功创建托盘图标时会显示管理窗口，避免无法操作。

## 快捷面板

没有触发配置时，若 Ctrl + Alt + Q 被占用，会自动改用 Ctrl + Alt + F8。两个都被占用时可从托盘打开面板。被占用的默认测试键会跳过，其余组合仍可用。保存自己的配置后以文件为准。

首次启动用 **Ctrl + Alt + Q** 在鼠标附近调出面板。按前台场景、应用绑定、全局绑定和本地动作排序并去重。输入名称、别名或 ID 搜索，按方向键选择，Enter 运行高亮项。搜索框为空时可按 `1–9`、`0`、`-`、`=` 直接运行对应动作。滚轮、PageUp 和 PageDown 翻页。切去其他窗口可收起面板，Esc 先清空搜索再收起。

已有 `triggers.json` 时不追加任何默认绑定。可把「快捷动作面板」绑定到任意空闲组合键，也可以直接使用 `--panel`。本地面板内容来自同一配置目录的 `actions.json`，没有文件时使用[内置动作](../../assets/default.json)。编辑后重载。

## 绑定

左击托盘图标打开 GPUI 管理窗口。在动作列表选择动作，点「录入」按一个空闲组合键，或手动输入触发条件。点「保存绑定」生效。可用「新增绑定」为同一动作添加第二个组合，也可以点垃圾桶图标并确认移除。默认时间通知绑定为 `Ctrl+Alt+F9` 和 `Ctrl+Alt+Middle`。若启动时发现冲突会暂停，修改后点「恢复」。编辑期间新键注册失败时保留旧键。

运行一个已有绑定无需界面进程。打开管理页或快捷面板需要同目录的 `quicker-ui.exe`。界面复用一个 GPUI 进程，经父子进程匿名管道读写展示数据和指令。后台保管登录凭据、解析动作，校验配置与触发器冲突。账号登录与文件选择使用 Windows 对话框。

- 全局快捷键至少带一个修饰键，支持 Ctrl、Shift、Alt、Win 和单个字母、数字、F1–F24 等主键。使用 Windows RegisterHotKey，长按不重复触发。
- 鼠标支持 Middle、X1、X2、RButton、WheelUp、WheelDown，可叠加修饰键，例如 `Ctrl+Shift+X2`。不拦截鼠标原有功能。为滚轮和右键加上修饰键能减少误触。
- 鼠标手势例子有 `Ctrl+Right:DL`（按住 Ctrl 和右键，向下再向左拖动）、`X1:Double`（双击侧键）、`Middle:Hold`（中键按住至少 600 毫秒后松开）。UDLR 表示上下左右，最多 8 段。手势在松开时判定，超 3 秒或窗口切换会取消。绑定双击时，同一按键的单击需要等系统双击间隔结束。默认不绑定手势。
- 进程名填 `notepad.exe` 等文件名。相同组合下先匹配触发时的前台进程，再匹配全局绑定。按键通过 Windows 全局注册，即使限定进程，在其他应用中也可能占用该按键。
- 输入的动作参数传给组合动作的 `quicker_in_param`。文字和按键只投递给触发时的前台窗口。修饰键未释放、焦点转移或 Windows 拒绝输入时可能失败。普通打开目标与网址需要确认。
- 一次执行一个动作，忙碌时忽略额外触发，避免过时的输入落到其他窗口。暂停会释放注册并请求取消运行中的组合动作。已产生的桌面操作无法撤回，正在阻塞的系统对话框仍需关闭。
- 对 Next 组合动作会预检可识别的依赖和权限。标为「未支持」的动作可查看原因。已通过预检的动作仍可能遇到不支持的操作参数或宿主条件。

## 权限与状态

首次访问文件资源时按提示为本次运行选择工作目录。写入需要额外同意。HTTP 和下载按来源单独授权。授权只对本次动作有效。已发出的网络请求和已经完成的写入不能靠取消撤销。启动程序、打开路径或网址也可能请求确认。请只执行可信动作，并为文件步骤选择尽量小的工作目录。

动作通过 `saveState` 或 `statestorage` 明确要求保存的状态，在成功运行后用 DPAPI 加密提交到配置目录下的 `state-v1`，按本地文件路径或账号作用域隔离。退出登录会清理对应账号状态。损坏的状态文件或并发冲突会报告错误。

## 文件和进程

`%APPDATA%\QuickerRS\next.bin` 与面板共用，受当前 Windows 用户的 DPAPI 保护。未记住登录时，重启仍可离线运行快照，刷新需要重新登录。管理窗口支持登录、切换、拉取和退出。面板更新或清除缓存后，执行器会检查变更并重新加载。新快照按同一账号和动作 ID 更新绑定，动作内容可能改变，请只使用可信数据。

`triggers.json` 位于同一目录，在第一次修改时写入。每条绑定使用 `trigger`、`target`、`app`、`param` 四个字段。Next 目标由工作台地址、账号的作用域标识与动作 ID 构成。本地目标使用 `file:` 加 JSON 绝对路径。绑定与参数是明文，请勿放入密码。它们不会写回 Next。修改本地 JSON 后点「重载」重新编译。

```powershell
cargo build --release --locked -p quicker-windows --bin quicker-daemon -p quicker-rs --bin quicker-ui
.\target\release\quicker-daemon.exe
.\target\release\quicker-daemon.exe --panel
.\target\release\quicker-daemon.exe --manage
.\target\release\quicker-daemon.exe --reload
.\target\release\quicker-daemon.exe --quit
```

无参数与 `--background` 都会静默启动。再次无参数运行不会打开窗口。`--manage` 打开管理窗口，`--panel` 调出快捷面板。`--profile 目录` 可隔离账号、状态和绑定，控制命令需使用同一个目录。不同实例仍共享桌面全局快捷键。

## 联调

无需账号即可执行 `cargo test --release --locked -p quicker-windows`。测试使用独立临时目录和高位功能键，向自己的隐藏窗口投递热键消息。鼠标测试检查原始事件标志、修饰键解析、作用域与工作线程，不合成桌面点击。

完整账号联调需要本地 Quicker Next 检出及其 Node.js 依赖。先用 Node.js 22+ 运行 `node tools/next-resident-demo.mjs <quicker-next 源码目录>`。此脚本在端口 5098 启动模拟工作台，加入 Next 自带的组合动作和公共子程序示例，数据保存在内存中。另一个终端执行以下命令。

```powershell
cargo test --workspace --release --locked -- --include-ignored
```

自动联调包含真实登录路由、下载、加密缓存、按 ID 搜索、保存绑定、常驻执行、暂停释放、恢复注册及退出登录后的失效处理。可在独立配置下手动连接 `http://127.0.0.1:5098`，使用本地测试令牌 `one-shot`。
