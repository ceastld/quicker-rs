# Quicker Studio

`node ui/build.mjs` 将设计器、执行器和 Rust 引擎合并到一个 HTML。构建需要 Node.js 22+ 以及 `rustup target add wasm32-unknown-unknown`。双击生成的 `dist/Quicker-Studio.html` 进入设计器，地址末尾添加 `#run` 可直接运行内置示例。

## 试用

1. 在步骤库搜索后点击添加，或拖到某一步前后。点击「条件成立」旁的加号添加分支步骤。选中步骤后可在右侧停用、复制、移动、删除，也可编辑单步 JSON。用 Ctrl + Z 撤销，Ctrl + Y 重做。
2. 切到执行器即可跑示例。改动模拟选区、剪贴板、动作参数或输入变量后，按 F5 或 Ctrl + Enter 重跑。选择轨迹后按上下键查看前后步骤。显示的时间包含动作解析和快照采集，不包括虚拟等待、工作线程启动和页面渲染。
3. Ctrl + S 导出当前动作。导出的 JSON 可交给 `qk-run run`，也可在桌面版选择「添加 → 组合动作」并指定文件路径。桌面版会执行真实操作，请先检查动作来源和内容。

![查看去重步骤的输入和结果](../docs/step.png)

## 运行范围

- [界面](designer.js) 读取小驼峰字段的组合动作 JSON。步骤表单覆盖[目录](catalog.js)中的常用参数，JSON 面板可修改其余字段。导入会解开 `itemData` 等包装，导出的是动作本身。修改不会写回原文件或同步到云端。
- [预览宿主](../crates/studio/src/lib.rs) 通过 [Worker](worker.js) 运行同一个 [Rust 引擎](../crates/engine/README.md)。每次运行从新实例开始，支持内嵌子程序，不会自动加载外部程序库、账号快照或本机文件。
- 请求上限 1 MiB，响应上限 8 MiB。每次最多 1,000 步与迭代，调用深度 16，超时 10 秒，包含虚拟等待。快照按步骤返回时采集，按进入步骤的顺序显示。单步输入与变量的快照合计上限 64 KiB，整次上限 2 MiB，超限时保留步骤位置。
- 运行前用 Rust 编译并预检。运行中的错误会保留已完成步骤的快照。没有浏览器文件授权、外部请求或系统按键能力。

## 验证

```powershell
cargo test --release --locked -p quicker-studio
cargo build --release --locked -p quicker-engine
node ui/build.mjs
```

可选的端到端测试需要 Chrome 和 Node.js 能加载的 Playwright 包。执行 `node ui/smoke.cjs` 会在离线浏览器中打开实际交付文件，检查新建、导入、修改、运行、错误定位和响应式布局，并将导出动作交给原生命令行复跑。截图与测试文件写入 `output/playwright/`。
