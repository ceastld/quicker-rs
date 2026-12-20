# Quicker RS

Windows 上的开源动作执行器与离线设计器。Rust 常驻程序接收全局快捷键或鼠标手势，在本地执行 JSON 动作。快捷面板和动作管理页使用 GPUI，首次打开时启动独立界面进程。也可以从 [Quicker Next](https://github.com/ceastld/quicker-next) 拉取账号动作和公共子程序。后台执行不需要浏览器、.NET 或大模型服务。

[为什么还需要本地动作](docs/product-assessment.md) · [模块实现与测试索引](docs/module-coverage.md) · [动作示例](examples/actions/README.md)

## 第一次使用

1. 将 **quicker-ui.exe** 与 **quicker-daemon.exe** 放在同一目录，启动 **quicker-daemon.exe**。默认只显示通知区域图标，不添加开机启动项。
2. 在目标窗口按 **Ctrl + Alt + Q**。默认键被占用时自动改用 **Ctrl + Alt + F8**。点动作，或按右上角标出的键。也可以输入 `fz` 搜索「复制」，按 Enter 执行。滚轮或 PageUp / PageDown 翻页，Esc 关闭。
3. 按 **Ctrl + Alt + F9** 或 **Ctrl + Alt + 中键** 测试通知。Windows 的专注模式可能隐藏通知。
4. 需要改绑定或登录时才左击托盘图标。右键菜单可以打开设计器、暂停、重载或退出。旧配置不会被覆盖。缺少面板快捷键时，在管理窗口把「快捷动作面板」绑定到空闲组合键。

![GPUI 快捷面板](docs/quick-panel.png)

程序会优先列出与当前应用有关的动作。选中后，文本和按键操作会检查原目标窗口。鼠标事件仍会送达原应用。详见[绑定、权限和命令行参数](crates/windows/README.md)。

## 整理动作页

左击托盘图标，进入「动作页」。给页面起个名字，从右侧列表点选动作，用上下箭头调整顺序。留空「限定应用」可在各个程序里使用，填入 `notepad.exe` 则只在记事本显示这页。点「保存更改」或按 **Ctrl + S** 后再次呼出面板。

![GPUI 动作页编辑器](docs/pages.png)

- 按 **Tab** 或 **Shift + Tab** 切换分组。面板会记住这次运行期间你在每个应用手动选过的页。没有选择记录时，优先打开适用的自建页。
- 输入动作名称、别名、拼音、首字母、页名或 ID 跨页查找。按 **Esc** 清空搜索并回到原页，再按一次收起面板。
- 「最近」列出本次运行中成功执行的动作，最多 12 个。移除页不会删除动作或快捷键。Next 分组随账号同步，自建页和排序只保存在本机。

## 创建一个随时可用的本地动作

左击托盘图标，点「新建」或按 **Ctrl + N**。选择「输入文本」，把名称填成「会议签名」，内容填成 `收到会议邀请。\n我会准时参加。`，搜索别名填 `qm`。点「保存动作」。呼出面板输入 `qm` 后按 Enter 即可输入这两行文字。

右侧的图钉可以把动作放到面板最前，铅笔用于修改动作。修改名称后保留绑定。导入组合动作会保存文件路径，源文件仍需保留在原位置。源文件已移动或账号已退出时，可以在「已绑定」里清理不可用的绑定。

![新建只在记事本使用的多行签名](docs/create-local.png)

## 自己做一个动作

打开 **Quicker-Studio.html**，在「动作设计器」导入[清理链接](examples/actions/clean-link.json)。将模拟选区改为 `https://example.test/docs?utm_source=chat&id=8#part`，按 **F5**。执行轨迹应返回 `https://example.test/docs?id=8#part`。该动作只处理文本，不访问链接。

确认结果后按 **Ctrl + S** 导出 JSON。左击托盘图标，选择「导入」，选中导出的文件，填写例如 `Ctrl+Alt+K`，点「保存绑定」。在编辑器里选中链接，按组合键将结果写入系统剪贴板。更改 JSON 后从托盘重载。只绑定自己检查过的动作。

![GPUI 动作管理页，截图使用独立测试配置](docs/manager.png)

![离线动作设计器](docs/designer.png)

![执行轨迹与变量](docs/runner.png)

| 入口 | 用途 |
| --- | --- |
| [Quicker Studio](ui/README.md) | 在浏览器中编辑、导出与预演。内置 WebAssembly 引擎、模拟选区与内存剪贴板。需在关闭页面前导出。 |
| [qk-run.exe](crates/engine/README.md) | 命令行重放、查看轨迹、按授权测试文件和网络。不会向桌面发按键。 |
| [quicker-daemon.exe](crates/windows/README.md) | 真正执行选区、剪贴板、窗口、键鼠、截图、OCR、交互、文件和网络动作。 |
| [quicker-rs.exe](docs/gpui.md) | 可选 GPUI 面板，沿用 Ctrl + Alt + Space 和原来的编辑入口。可与常驻执行器共享账号快照。 |

## 连接 Quicker Next

左击托盘图标，进入「登录 Next」。核对工作台地址后使用密码或临时令牌登录并拉取，搜索动作名称或 ID，查看是否可以执行再绑定。也能连接本地启动的 Next 服务。拉取不会运行或发布动作。刷新同一账号后，绑定仍按 ID 查找，动作内容可能变化。

- 账号快照用当前 Windows 用户的 DPAPI 保护。未勾选「记住登录」也能在重启后离线使用已下载的动作，刷新需重新登录。不会保存密码或临时令牌。
- 触发绑定和本地动作文件是明文。请勿将密码或令牌放入参数。动作可能发出按键、修改剪贴板、读写文件或发送请求。授权前查看动作正文、目标目录和地址。暂停无法撤销已执行的操作。
- 原版客户端的数据库与安装目录保持独立。暂不支持账号写回、动作库发布或任意脚本。注册的步骤可能只实现部分参数，详见[逐项说明](docs/module-coverage.md)。

## 运行模型、表格和脚本步骤

- 在管理页选择「模型设置」，填写兼容 Chat Completions 的完整地址和模型名称。密钥可选，使用当前 Windows 用户的 DPAPI 加密。模型配置独立于 Next 账号，退出账号时仍然保留。可以从设置页清除。执行前会确认是否允许本次动作向该服务发送文本或图片。普通动作无需设置模型。
- [会议待办](examples/actions/meeting-actions.json)将选区发给你指定的模型，校验结构化结果，保存 Excel 并回读首行。模型可能理解有误，请核对任务和人员。[查看设置页](docs/model-settings.png)
- [提取任务到 Excel](examples/actions/tasks-to-excel.json)从 Markdown 提取未完成事项并写入新的工作簿。[PDF 示例](examples/actions/pdf-workflow.json)展示生成、旋转和核对页数。工作目录和写入权限仅对一次运行生效。XLSX 以表格数据为主，复杂样式和图表可能丢失。PDF 处理仅支持未加密文档，重建页面不会保留书签、表单和批注。
- JavaScript 步骤使用内嵌 QuickJS，桌面运行需要确认，命令行需要 `--allow-js`。不提供 Node、CLR 或系统对象。输入脚本是单独的 Windows 步骤，会产生真实键鼠操作。请先查看[支持范围](crates/engine/README.md)。

## 从源码构建

使用 Windows x64、Rust 1.95+ MSVC、Visual Studio 2022 的「使用 C++ 的桌面开发」工作负载及 Windows SDK。构建设计器还需 Node.js 22+。以下命令构建后台及 GPUI 界面。

```powershell
cargo build --locked --release -p quicker-windows --bin quicker-daemon -p quicker-rs --bin quicker-ui
.\target\release\quicker-daemon.exe
```

以下命令构建全部入口，检查并验证内置示例。若要从托盘直接打开设计器，请把 `dist/Quicker-Studio.html` 与执行器放到同一目录。

```powershell
rustup target add wasm32-unknown-unknown
cargo build --workspace --release --locked
node ui/build.mjs
cargo fmt --all -- --check
cargo clippy --workspace --release --locked --all-targets -- -D warnings
cargo test --workspace --release --locked
node --test tools/module-coverage.test.mjs
node tools/check-examples.mjs
```

扩展步骤可从[编译器](crates/engine/src/model.rs)、[步骤分派](crates/engine/src/steps.rs)、[运行时](crates/engine/src/runtime.rs)和[桌面宿主](src/flow.rs)入手。动作映射见 [Next 适配](src/next/mapping.rs)。[账号与触发联调](crates/windows/README.md#联调)使用本地测试服务，不需要个人账号。

本项目为独立实现，源码按 [MIT](LICENSE) 许可发布。第三方依赖各自保留其许可证。
