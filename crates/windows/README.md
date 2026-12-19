# Quicker RS 常驻执行器

`quicker-daemon.exe` 由 Rust 和 Win32 构建。工作台只在登录和主动拉取时需要联网。程序在 Windows 用户的交互会话中运行，关闭管理窗口会收起到通知区域。托盘图标右键菜单可暂停、恢复、重载配置和退出。

## 绑定

首次运行提供两个时间通知示例。选中右侧某条绑定后可以修改或移除。点击「新绑定」取消右侧选中，选择左侧动作，填写触发条件后点击「绑定 / 更新」。默认组合 `Ctrl+Alt+F9` 和 `Ctrl+Alt+Middle` 可自行替换。若启动时发现冲突会暂停，修改后点「恢复触发」。编辑期间新键注册失败时保留旧键。

- 全局快捷键至少带一个修饰键，支持 Ctrl、Shift、Alt、Win 和单个字母、数字、F1–F24 等主键。使用 Windows RegisterHotKey，长按不重复触发。
- 鼠标支持 Middle、X1、X2、WheelUp、WheelDown，可叠加修饰键，例如 `Ctrl+Shift+X2`。按下时触发，不拦截鼠标原有功能。普通滚动也会触发无修饰键的滚轮绑定，建议为滚轮加修饰键。
- 进程名填 `notepad.exe` 等文件名。相同组合下先匹配触发时的前台进程，再匹配全局绑定。按键通过 Windows 全局注册，即使限定进程，在其他应用中也可能占用该按键。
- 输入的动作参数传给组合动作的 `quicker_in_param`。文字和按键只投递给触发时的前台窗口。修饰键未释放、焦点转移或 Windows 拒绝输入时可能失败。普通打开目标与网址需要确认。
- 一次执行一个动作，忙碌时忽略额外触发，避免过时的输入落到其他窗口。暂停会释放注册并请求取消运行中的组合动作。已产生的桌面操作无法撤回，正在阻塞的系统对话框仍需关闭。
- 对 Next 组合动作会预检可识别的依赖和权限。标为「未支持」的动作可查看原因。已通过预检的动作仍可能遇到不支持的操作参数或宿主条件。

## 文件和进程

`%APPDATA%\QuickerRS\next.bin` 与面板共用，受当前 Windows 用户的 DPAPI 保护。未记住登录时，重启仍可离线运行快照，刷新需要重新登录。管理窗口支持登录、切换、拉取和退出。面板更新或清除缓存后，执行器会检查变更并重新加载。新快照按同一账号和动作 ID 更新绑定，动作内容可能改变，请只使用可信数据。

`triggers.json` 位于同一目录，在第一次修改时写入。每条绑定使用 `trigger`、`target`、`app`、`param` 四个字段。Next 目标由工作台地址、账号的作用域标识与动作 ID 构成。本地目标使用 `file:` 加 JSON 绝对路径。绑定与参数是明文，请勿放入密码。它们不会写回 Next。修改本地 JSON 后点「重载配置」重新编译。

```powershell
cargo build --release --locked -p quicker-windows --bin quicker-daemon
.\target\release\quicker-daemon.exe
.\target\release\quicker-daemon.exe --reload
.\target\release\quicker-daemon.exe --quit
```

使用 `--background` 启动后仅保留托盘图标。再次正常启动会打开已运行实例的管理窗口。`--profile 目录` 可隔离账号与绑定，控制命令需使用同一个目录。不同实例仍共享桌面全局快捷键。

## 联调

无需账号即可执行 `cargo test --release --locked -p quicker-windows`。测试使用独立临时目录和高位功能键，向自己的隐藏窗口投递热键消息。鼠标测试检查原始事件标志、修饰键解析、作用域与工作线程，不合成桌面点击。

完整账号联调需要本地 Quicker Next 检出及其 Node.js 依赖。先用 Node.js 22+ 运行 `node tools/next-resident-demo.mjs <quicker-next 源码目录>`。此脚本在端口 5098 启动模拟工作台，加入 Next 自带的组合动作和公共子程序示例，数据保存在内存中。另一个终端执行以下命令。

```powershell
cargo test --workspace --release --locked -- --include-ignored
```

自动联调包含真实登录路由、下载、加密缓存、按 ID 搜索、保存绑定、常驻执行、暂停释放、恢复注册及退出登录后的失效处理。可在独立配置下手动连接 `http://127.0.0.1:5098`，使用本地测试令牌 `one-shot`。
