# Quicker RS

Windows 快捷动作面板，使用 Rust、[GPUI](https://www.gpui.rs/) 和 Win32 编写。按 **Ctrl + Alt + Space** 在鼠标旁打开面板，点击动作或按角标对应的键执行。

![Quicker RS 在 Windows 上的面板截图](docs/panel.png)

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

这是独立实现的早期版本。动作和设置都在本地，不读取旧客户端数据。暂不支持导入原版动作包、组合动作流程、账号同步或动作库。

本项目源码以 [MIT](LICENSE) 许可发布。第三方依赖适用各自的许可证。
