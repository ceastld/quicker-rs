# Windows 步骤实现与验证索引

**114 / 153 项（74.5%）有可定位的处理逻辑。** 其中不少只实现了常用参数。另有 1 项只产生报告事件，1 项按设计跳过，37 项未登记。这个比例只统计模块入口，无法用来估计完整动作能否运行。

有处理逻辑的 114 项中，84 项有至少一种常用行为的断言，另外 30 项需要补充行为验证。系统事件、隐藏窗口、控件和目标字段的证据各有边界，下表分开列出。

## 统计方法

- 输入为本地 Next 的 `public/assets/step-catalog.json`，共 178 条记录。`if`、`if-only`、`loop` 分别映射到 `sys:if`、`sys:simpleif`、`sys:each`，去重后 175 个规范键。下表均省略 `sys:`。
- 仅排除 22 个指定第三方软件的控制模块，保留通用窗口、系统、跨浏览器控制、Excel 文件读写和 Everything 搜索。分类来自 Next 的 `public/studio.js`，按 `public/step-commands.js` 的规则收集未分类项。“常用”与其他分类重复，合计只统计一次。
- [编译器声明](../crates/engine/src/model.rs)与分派路径均核对到 116 项（75.8%）。`comment` 的分支为空，`log` 在报告中记录事件，当前 Windows 事件处理器直接返回。两者单列。
- [审计脚本](../tools/module-coverage.mjs)维护人工审查的实现函数、行为特征、适用范围及测试映射。复核时从[运行时](../crates/engine/src/runtime.rs)和[步骤分派](../crates/engine/src/steps.rs)继续追踪到 [Windows 宿主](../src/flow.rs)或[原生资源入口](../crates/engine/src/native.rs)，检查登记键、分支、目标函数及函数中的行为特征。仅声明、路由断开或实现特征失效都会报错。
- 静态检查不解析完整 Rust 语法、条件编译和调用图，也不推断全部参数支持度。每行列出已审查的子集。所有测试证据均指已核对的测试源码，执行结果以本地或 CI 运行记录为准。

AI 测试使用本机回环模拟服务核对请求内容、响应处理与变量绑定，未评估线上模型质量。PDF 和工作簿测试用临时数据验证文件往返。PDF 重建页树时仅复制绘制所需内容，不保留书签、表单或批注。

## 按分类统计

| 分类 | 范围内 | 已登记并分派 | 有处理逻辑 | 常用行为证据 | 尚缺 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 常用（交叉） | 11 | 11 | 10 | 8 | 0 |
| 流程控制 | 12 | 12 | 11 | 11 | 0 |
| 文本处理 | 12 | 12 | 12 | 12 | 0 |
| 变量与计算 | 13 | 13 | 13 | 12 | 0 |
| 交互与窗口 | 16 | 11 | 11 | 3 | 5 |
| 剪贴板 | 6 | 6 | 6 | 3 | 0 |
| 文件与系统 | 16 | 15 | 15 | 11 | 1 |
| 键盘与鼠标 | 8 | 6 | 6 | 2 | 2 |
| 图像与屏幕 | 10 | 9 | 9 | 7 | 1 |
| 网络与脚本 | 9 | 5 | 5 | 5 | 4 |
| 其他模块 | 51 | 27 | 26 | 18 | 24 |
| 去重合计 | 153 | 116 | 114 | 84 | 37 |

## 测试证据

| 标签 | 模块数 | 证据边界 |
| --- | ---: | --- |
| 动作 | 57 | 测试执行组合动作或内存宿主路径，可能共用同一条动作。 |
| 用例 | 15 | 针对模块或执行器的功能回归，包含合成图片和临时目录。 |
| 隐藏 | 4 | 自建隐藏窗口验证移动、等待、后台截图像素和常驻命令投递。命令接收后的面板操作未验证。 |
| 控件 | 2 | 更新隐藏原生控件并回读文本、数值和按钮状态。未验证可见窗口及异步生命周期。 |
| 目标 | 2 | 自建隐藏窗口替代前台目标，验证生产函数输出及引擎变量绑定。未验证真实前台选择与失焦。 |
| 事件 | 5 | 核对事件参数、顺序以及宿主接收结果。未投递真实按键、通知或网址。只生成报告的 log 单列，不计入行为合计。 |
| 条件 | 1 | 本机 OCR 语言包存在时验证合成图片文字，缺少语言包时跳过。未计入常用行为合计。 |
| 拦截 | 1 | 只检查下游收到的输入。示例内容可核对，界面效果仍需验证。 |
| 局部 | 12 | 只验证参数、辅助函数、几何、离屏数据或窗口状态，不证明真实交互。 |
| 边界 | 0 | 只登记了限制、错误或拒绝路径。 |
| 拒绝 | 3 | 仅断言未授权宿主拒绝请求。 |
| 未登记 | 51 | 本清单尚未登记直接测试证据。 |

每个键按首个证据标签归类，其他相关测试一并列在逐项索引中。行为合计只统计有实现的动作、用例、隐藏、控件、目标和事件六类。同一测试可以验证多个模块。

### 待补行为验证

以下模块已有处理逻辑，目前没有登记无条件的行为证据，或只验证了局部、拦截和失败路径。

`activateprocessmainwindow`、`basic-ocr`、`filetoclipboard`、`form`、`getclipboardfiles`、`getclipboardimage`、`getexplorerpath`、`getselectedfiles`、`imecontrol`、`keyinput`、`keyoperation`、`managelist`、`mouse`、`msgbox`、`pinimage`、`playsound`、`restoreactivewindow`、`run`、`screencapturepro`、`select`、`selectfile`、`selectfileinexplorer`、`selectfolder`、`shelloperation`、`showimage`、`showmenu`、`showtext`、`textselecttools`、`userinput`、`waitkeyboard`

## 优先补齐的差距

1. 先补验证。为桌面输入、剪贴板、窗口与截图增加隔离测试，校验取消、失焦和超时后的副作用。对已有模块按操作类型建立输入、输出和失败回归。可以先从有跨模块调用的表格、文件和图像处理开始。
2. 优先补足键鼠脚本实机验证、文件搜索和通用窗口自动化，验证对旧动作变量和坐标的兼容性。
3. 网络服务、脚本、自定义界面及录屏需分别界定授权、资源和生命周期，再用真实协议或隔离样例验收。

## 逐项索引

链接指向实现或测试文件，链接文字中的函数名便于定位。未登记键可在[编译器白名单](../crates/engine/src/model.rs)核对。

### 流程控制

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `break` | 运行时 | 有实现 · 只在循环内跳出 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · nested_loops_break_continue_and_stop_condition](../crates/engine/tests/runtime.rs) |
| `comment` | 运行时 | 跳过 · 注释按设计跳过，不产生执行效果 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | — |
| `continue` | 运行时 | 有实现 · 只在循环内跳至下一轮 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · nested_loops_break_continue_and_stop_condition](../crates/engine/tests/runtime.rs) |
| `delay` | 运行时 | 有实现 · 毫秒等待 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [semantics.rs · delay_and_clipboard_sequence_gate_following_steps](../crates/engine/tests/semantics.rs)<br>边界 · [runtime.rs · limits_are_not_swallowed](../crates/engine/tests/runtime.rs) |
| `each` | 运行时 | 有实现 · 按次数或集合循环、停止条件 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · nested_loops_break_continue_and_stop_condition](../crates/engine/tests/runtime.rs) |
| `group` | 运行时 | 有实现 · 条件分支与顺序步骤组，不并行 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [semantics.rs · groups_and_aliases_respect_order_and_branch_conditions](../crates/engine/tests/semantics.rs)<br>边界 · [runtime.rs · limits_are_not_swallowed](../crates/engine/tests/runtime.rs) |
| `if` | 运行时 | 有实现 · 条件分支与顺序步骤组，不并行 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · nested_loops_break_continue_and_stop_condition](../crates/engine/tests/runtime.rs) |
| `repeat` | 运行时 | 有实现 · 按次数或集合循环、停止条件 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · nested_loops_break_continue_and_stop_condition](../crates/engine/tests/runtime.rs) |
| `runaction` | 运行时 | 有实现 · 同步调用已登记动作 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · subprograms_and_actions_have_separate_frames](../crates/engine/tests/runtime.rs) |
| `simpleif` | 运行时 | 有实现 · 条件分支与顺序步骤组，不并行 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [semantics.rs · groups_and_aliases_respect_order_and_branch_conditions](../crates/engine/tests/semantics.rs) |
| `stop` | 运行时 | 有实现 · 返回、强制停止或报告动作失败 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · nested_loops_break_continue_and_stop_condition](../crates/engine/tests/runtime.rs) |
| `subprogram` | 运行时 | 有实现 · 内嵌和已登记的公共子程序 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [runtime.rs · subprograms_and_actions_have_separate_frames](../crates/engine/tests/runtime.rs) |

### 文本处理

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `charinfo` | 数据 | 有实现 · 字符和 Unicode 码位 | [data.rs · execute](../crates/engine/src/data.rs) | 动作 · [modules.rs · character_and_numeric_steps](../crates/engine/tests/modules.rs) |
| `enc` | 数据 | 有实现 · 摘要及 HMAC，不含加解密 | [data.rs · digest](../crates/engine/src/data.rs) | 动作 · [modules.rs · color_digest_and_random](../crates/engine/tests/modules.rs) |
| `formatstring` | 步骤 | 有实现 · 编号占位符 0 至 4 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · text_pipeline_normalizes_unicode_and_escapes](../crates/engine/tests/semantics.rs) |
| `getselectedtext` | 步骤 | 有实现 · 选中文本或动作参数 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · reusable_regex_and_events](../crates/engine/tests/runtime.rs) |
| `joinlist` | 步骤 | 有实现 · 列表按分隔符拼接 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · json_to_list_to_text](../crates/engine/tests/runtime.rs) |
| `jsonextract` | 步骤 | 有实现 · 简单路径和根节点 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · json_to_list_to_text](../crates/engine/tests/runtime.rs) |
| `outputtext` | 事件 | 有实现 · 粘贴或文字输入 | [steps.rs · execute](../crates/engine/src/steps.rs) | 事件 · [semantics.rs · event_payloads_and_delivery_order_are_preserved](../crates/engine/tests/semantics.rs) |
| `regexextract` | 步骤 | 有实现 · 正则提取和分组 | [steps.rs · extract](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · reusable_regex_and_events](../crates/engine/tests/runtime.rs) |
| `splitstring` | 步骤 | 有实现 · 按分隔符拆分 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · text_pipeline_normalizes_unicode_and_escapes](../crates/engine/tests/semantics.rs) |
| `stringprocess` | 步骤 | 有实现 · 大小写、行处理与常用编码 | [steps.rs · string_process](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · text_pipeline_normalizes_unicode_and_escapes](../crates/engine/tests/semantics.rs) |
| `strreplace` | 步骤 | 有实现 · 单项文本和正则替换 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · text_pipeline_normalizes_unicode_and_escapes](../crates/engine/tests/semantics.rs) |
| `textcounter` | 数据 | 有实现 · 行数、字符数和汉字数 | [data.rs · execute](../crates/engine/src/data.rs) | 动作 · [modules.rs · character_and_numeric_steps](../crates/engine/tests/modules.rs) |

### 变量与计算

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `assign` | 步骤 | 有实现 · 输入值赋给绑定变量 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · old_wrappers_and_literal_inputs](../crates/engine/tests/runtime.rs) |
| `compute` | 步骤 | 有实现 · 内置表达式求值 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · subprograms_and_actions_have_separate_frames](../crates/engine/tests/runtime.rs) |
| `computetime` | 日期 | 有实现 · 日期、结束时间和时间差 | [dates.rs · execute](../crates/engine/src/dates.rs) | 动作 · [modules.rs · date_timestamp_and_time_span](../crates/engine/tests/modules.rs) |
| `dictoperations` | 步骤 | 有实现 · 键值增删、列表和查询串 | [steps.rs · dict_op](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · dictionary_preserves_types_and_query_encoding](../crates/engine/tests/semantics.rs) |
| `listoperations` | 步骤 | 有实现 · 增删、去重、排序、筛选 | [steps.rs · list_op](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · reusable_regex_and_events](../crates/engine/tests/runtime.rs) |
| `managelist` | 交互 | 有实现 · 列表编辑、调整顺序 | [interaction.rs · manage](../src/interaction.rs) | — |
| `newguid` | 数据 | 有实现 · 生成 GUID 和常用格式 | [data.rs · guid](../crates/engine/src/data.rs) | 动作 · [modules.rs · color_digest_and_random](../crates/engine/tests/modules.rs) |
| `numberprocess` | 数据 | 有实现 · 数值格式和进制 | [data.rs · numbers](../crates/engine/src/data.rs) | 动作 · [modules.rs · character_and_numeric_steps](../crates/engine/tests/modules.rs) |
| `numcompare` | 步骤 | 有实现 · 数值和文本比较 | [steps.rs · compare](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · groups_and_aliases_respect_order_and_branch_conditions](../crates/engine/tests/semantics.rs) |
| `randomnum` | 数据 | 有实现 · 区间随机整数 | [data.rs · execute](../crates/engine/src/data.rs) | 动作 · [modules.rs · color_digest_and_random](../crates/engine/tests/modules.rs) |
| `statestorage` | 运行时 | 有实现 · 按动作和全局键读写状态 | [runtime.rs · dispatch](../crates/engine/src/runtime.rs) | 动作 · [state_store.rs · state_store_writes_only_explicit_successful_changes](../src/state_store.rs)<br>动作 · [semantics.rs · action_and_global_state_are_isolated_and_resettable](../crates/engine/tests/semantics.rs) |
| `strcompare` | 步骤 | 有实现 · 数值和文本比较 | [steps.rs · compare](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · groups_and_aliases_respect_order_and_branch_conditions](../crates/engine/tests/semantics.rs) |
| `tableoperation` | 表格 | 有实现 · 内存表、筛选、排序和 CSV、JSON，不含 Excel 与表格窗口 | [tables.rs · execute](../crates/engine/src/tables.rs) | 动作 · [tables.rs · import_sort_filter_and_project_without_reordering_source](../crates/engine/tests/tables.rs) |

### 交互与窗口

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `custompanel` | 未登记 | 缺失 | — | — |
| `customwindow` | 未登记 | 缺失 | — | — |
| `form` | 交互 | 有实现 · 常用表单字段和变量回写 | [interaction.rs · form](../src/interaction.rs) | 局部 · [interaction.rs · form_patch_only_contains_changed_fields](../src/interaction.rs) |
| `msgbox` | 系统 | 有实现 · 标准按钮 | [system_steps.rs · execute](../src/system_steps.rs) | 拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `notify` | 事件 | 有实现 · 标题和消息通知 | [steps.rs · execute](../crates/engine/src/steps.rs) | 事件 · [semantics.rs · event_payloads_and_delivery_order_are_preserved](../crates/engine/tests/semantics.rs) |
| `reactui` | 未登记 | 缺失 | — | — |
| `select` | 交互 | 有实现 · 单项或多项选择 | [interaction.rs · select](../src/interaction.rs) | 局部 · [interaction.rs · original_indices_and_menu_data](../src/interaction.rs) |
| `selectfile` | 交互 | 有实现 · 单选、多选和保存路径 | [interaction.rs · select_file](../src/interaction.rs) | 局部 · [interaction.rs · native_file_formats](../src/interaction.rs) |
| `selectfolder` | 交互 | 有实现 · 系统文件夹选择 | [interaction.rs · select_folder](../src/interaction.rs) | — |
| `showmenu` | 交互 | 有实现 · 弹出菜单 | [interaction.rs · show_menu](../src/interaction.rs) | 局部 · [interaction.rs · original_indices_and_menu_data](../src/interaction.rs) |
| `showtext` | 交互 | 有实现 · 文字窗口、追加和状态 | [interaction.rs · show_text](../src/interaction.rs) | 拦截 · [host_behavior.rs · window_card_example_renders_an_owned_hidden_target](../src/host_behavior.rs)<br>局部 · [interaction.rs · querying_absent_text_window_does_not_open_one](../src/interaction.rs) |
| `showwaitwin` | 进度 | 有实现 · 显示、等待、更新和关闭窗口 | [progress.rs · waiting](../src/progress.rs) | 控件 · [progress_behavior.rs · wait_dialog_refreshes_buttons_and_receives_its_own_command](../src/progress_behavior.rs)<br>局部 · [progress.rs · progress_range_and_button_values](../src/progress.rs) |
| `uiautomation` | 未登记 | 缺失 | — | — |
| `userinput` | 交互 | 有实现 · 文本、数字、日期 | [interaction.rs · input](../src/interaction.rs) | 局部 · [interaction.rs · input_validation](../src/interaction.rs) |
| `webview2` | 未登记 | 缺失 | — | — |
| `windowoperations` | 窗口 | 有实现 · 移动、大小等常用操作 | [windows.rs · operation](../src/win_actions/windows.rs) | 隐藏 · [host_behavior.rs · move_and_wait_for_own_hidden_window](../src/host_behavior.rs)<br>局部 · [windows.rs · parse_geometry_and_color](../src/win_actions/windows.rs) |

### 剪贴板

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `filetoclipboard` | 输入 | 有实现 · 文件路径列表写入剪贴板 | [devices.rs · execute](../src/devices.rs) | — |
| `getclipboardfiles` | 系统 | 有实现 · 剪贴板文件列表 | [system_steps.rs · execute](../src/system_steps.rs) | 拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `getclipboardimage` | 图片 | 有实现 · 读取 PNG 或位图 | [pictures.rs · clipboard_image](../src/pictures.rs) | 局部 · [pictures.rs · synthetic_dib_orientation_and_color_channels](../src/pictures.rs) |
| `getclipboardtext` | 步骤 | 有实现 · Unicode 文本 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · text_pipeline_normalizes_unicode_and_escapes](../crates/engine/tests/semantics.rs) |
| `waitclipboardchange` | 步骤 | 有实现 · 等待序号变化并处理超时 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [semantics.rs · delay_and_clipboard_sequence_gate_following_steps](../crates/engine/tests/semantics.rs)<br>拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `writeclipboard` | 事件 | 有实现 · 文本、清空及 Windows 图片分支 | [steps.rs · execute](../crates/engine/src/steps.rs) | 动作 · [runtime.rs · reusable_regex_and_events](../crates/engine/tests/runtime.rs) |

### 文件与系统

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `activateprocessmainwindow` | 窗口 | 有实现 · 激活主窗口 | [process.rs · activate](../src/win_actions/process.rs) | — |
| `checkpathexists` | 文件 | 有实现 · 路径信息和摘要 | [operations.rs · info](../crates/engine/src/files/operations.rs) | 用例 · [files.rs · file_info_hashes_and_scope](../crates/engine/tests/files.rs) |
| `checkprocessexists` | 窗口 | 有实现 · 进程匹配 | [process.rs · exists](../src/win_actions/process.rs) | 动作 · [host_behavior.rs · process_query_binds_own_pid_and_clears_missing_result](../src/host_behavior.rs)<br>局部 · [process.rs · process_matching](../src/win_actions/process.rs) |
| `everythingsearch` | 未登记 | 缺失 | — | — |
| `fileoperation` | 文件 | 有实现 · 授权目录中的枚举、创建、复制与移动 | [operations.rs · operation](../crates/engine/src/files/operations.rs) | 用例 · [files.rs · enumerate_copy_rename_and_count](../crates/engine/tests/files.rs) |
| `getcurrenttime` | 日期 | 有实现 · 时间源、增减和格式化 | [dates.rs · execute](../crates/engine/src/dates.rs) | 动作 · [modules.rs · date_timestamp_and_time_span](../crates/engine/tests/modules.rs) |
| `getselectedfiles` | 输入 | 有实现 · 资源管理器选区和路径 | [devices.rs · explorer](../src/devices.rs) | — |
| `getsysinfo` | 系统 | 有实现 · 部分系统信息 | [system_steps.rs · execute](../src/system_steps.rs) | 动作 · [host_behavior.rs · uptime_is_bounded_by_system_ticks](../src/host_behavior.rs)<br>拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `getwindowtitle` | 系统 | 有实现 · 前台窗口或进程信息 | [system_steps.rs · foreground](../src/system_steps.rs) | 目标 · [host_behavior.rs · window_card_example_renders_an_owned_hidden_target](../src/host_behavior.rs)<br>拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `openurl` | 事件 | 有实现 · 由宿主确认后打开网址 | [steps.rs · execute](../crates/engine/src/steps.rs) | 事件 · [semantics.rs · event_payloads_and_delivery_order_are_preserved](../crates/engine/tests/semantics.rs) |
| `readfile` | 文件 | 有实现 · 读取文本或图片 | [text.rs · read](../crates/engine/src/files/text.rs) | 动作 · [semantics.rs · authorized_local_dependency_and_image_roundtrip](../crates/engine/tests/semantics.rs)<br>用例 · [files.rs · text_encoding_bom_and_append](../crates/engine/tests/files.rs) |
| `run` | 窗口 | 有实现 · 确认后启动本地程序 | [launch.rs · run](../src/win_actions/launch.rs) | 局部 · [launch.rs · bounded_console_capture](../src/win_actions/launch.rs)<br>边界 · [launch.rs · denied_before_confirmation](../src/win_actions/launch.rs) |
| `shelloperation` | 窗口 | 有实现 · 文件关联和常用操作 | [launch.rs · shell](../src/win_actions/launch.rs) | — |
| `waitwindow` | 窗口 | 有实现 · 按窗口条件等待 | [windows.rs · wait](../src/win_actions/windows.rs) | 隐藏 · [host_behavior.rs · move_and_wait_for_own_hidden_window](../src/host_behavior.rs)<br>用例 · [windows.rs · own_hidden_window_only](../src/win_actions/windows.rs) |
| `writetextfile` | 文件 | 有实现 · 编码、写入和追加 | [text.rs · write](../crates/engine/src/files/text.rs) | 用例 · [files.rs · text_encoding_bom_and_append](../crates/engine/tests/files.rs) |
| `zip` | 文件 | 有实现 · ZIP 打包和解压，拒绝密码 | [archive.rs · run](../crates/engine/src/files/archive.rs) | 用例 · [files.rs · zip_roundtrip_empty_subdirectory_and_no_overwrite](../crates/engine/tests/files.rs) |

### 键盘与鼠标

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `inputscript` | 输入脚本 | 有实现 · 多步骤键鼠与等待、文字及已授权文件粘贴，常用 SendKeys 语法 | [inputscript.rs · execute](../src/devices/inputscript.rs) | 用例 · [inputscript.rs · mock_executes_mixed_script_in_order](../src/devices/inputscript.rs) |
| `keyinput` | 输入 | 有实现 · 按键组合和重复 | [devices.rs · input](../src/devices.rs) | 局部 · [devices.rs · parses_quicker_keyboard_and_mouse_coordinates](../src/devices.rs) |
| `keyoperation` | 输入 | 有实现 · 按键状态、按下、松开 | [devices.rs · keyboard](../src/devices.rs) | — |
| `mouse` | 输入 | 有实现 · 位置、点击和滚轮 | [devices.rs · mouse](../src/devices.rs) | 局部 · [devices.rs · parses_quicker_keyboard_and_mouse_coordinates](../src/devices.rs) |
| `playrecords` | 未登记 | 缺失 | — | — |
| `record` | 未登记 | 缺失 | — | — |
| `sendkeys` | 事件 | 有实现 · 宿主支持的快捷键 | [steps.rs · execute](../crates/engine/src/steps.rs) | 事件 · [semantics.rs · event_payloads_and_delivery_order_are_preserved](../crates/engine/tests/semantics.rs) |
| `waitkeyboard` | 输入 | 有实现 · 等待按键 | [devices.rs · wait_key](../src/devices.rs) | — |

### 图像与屏幕

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `color` | 数据 | 有实现 · 颜色格式转换，不含屏幕取色 | [data.rs · color](../crates/engine/src/data.rs) | 动作 · [modules.rs · color_digest_and_random](../crates/engine/tests/modules.rs) |
| `createqrcode` | 图像 | 有实现 · PNG、SVG 和字符二维码，不含 PDF | [qr.rs · create](../crates/engine/src/images/qr.rs) | 动作 · [semantics.rs · authorized_local_dependency_and_image_roundtrip](../crates/engine/tests/semantics.rs)<br>用例 · [images.rs · qr_unicode_roundtrip_with_quiet_zone_and_logo](../crates/engine/tests/images.rs) |
| `imageinfo` | 图像 | 有实现 · 宽高、格式和部分 EXIF | [info.rs · read](../crates/engine/src/images/info.rs) | 动作 · [semantics.rs · authorized_local_dependency_and_image_roundtrip](../crates/engine/tests/semantics.rs)<br>用例 · [images.rs · image_values_preserve_bytes_and_check_mime](../crates/engine/tests/images.rs) |
| `imgprocess` | 图像 | 有实现 · 缩放、克隆、灰度、反色、旋转和图标 | [images.rs · process](../crates/engine/src/images.rs) | 动作 · [semantics.rs · authorized_local_dependency_and_image_roundtrip](../crates/engine/tests/semantics.rs)<br>用例 · [images.rs · pixel_processing_preserves_alpha_and_aspect_ratio](../crates/engine/tests/images.rs) |
| `readqrcode` | 图像 | 有实现 · 本地二维码识别 | [qr.rs · read](../crates/engine/src/images/qr.rs) | 动作 · [semantics.rs · authorized_local_dependency_and_image_roundtrip](../crates/engine/tests/semantics.rs)<br>用例 · [images.rs · qr_unicode_roundtrip_with_quiet_zone_and_logo](../crates/engine/tests/images.rs) |
| `screencapture` | 图片 | 有实现 · 截图、预选范围与剪贴板，Pro 仅 capture | [pictures.rs · screenshot](../src/pictures.rs) | 隐藏 · [host_behavior.rs · background_capture_contains_only_synthetic_window_pixels](../src/host_behavior.rs)<br>局部 · [pictures.rs · selection_inclusive_coordinates_and_bounds](../src/pictures.rs) |
| `screencapturepro` | 图片 | 有实现 · 截图、预选范围与剪贴板，Pro 仅 capture | [pictures.rs · screenshot](../src/pictures.rs) | 局部 · [pictures.rs · selection_inclusive_coordinates_and_bounds](../src/pictures.rs) |
| `screenrecording` | 未登记 | 缺失 | — | — |
| `searchbmp` | 图片 | 有实现 · 按颜色或图片匹配，不含 OCR | [pictures.rs · search](../src/pictures.rs) | 用例 · [pictures.rs · synthetic_bitmap_colors_similarity_and_offsets](../src/pictures.rs) |
| `showimage` | 图片 | 有实现 · 图片窗口和贴图，支持纯文本贴图 | [pictures.rs · show_step](../src/pictures.rs) | — |

### 网络与脚本

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `ai` | 模型 | 有实现 · 非流式对话、历史消息和用量 | [ai.rs · execute](../crates/engine/src/ai.rs) | 动作 · [ai.rs · actual_action_binds_chat_outputs_without_secret_in_trace](../crates/engine/tests/ai.rs) |
| `aichat` | 未登记 | 缺失 | — | — |
| `csscript` | 未登记 | 缺失 | — | — |
| `download` | 资源 | 有实现 · 授权来源下载到工作目录 | [network.rs · request](../crates/engine/src/network.rs) | 动作 · [native.rs · scoped_http_extract_and_download](../crates/engine/tests/native.rs) |
| `htmlextract` | 资源 | 有实现 · 选择器子集和文本提取 | [network.rs · extract](../crates/engine/src/network.rs) | 动作 · [native.rs · scoped_http_extract_and_download](../crates/engine/tests/native.rs) |
| `http` | 资源 | 有实现 · 授权来源的 HTTP 请求 | [network.rs · request](../crates/engine/src/network.rs) | 动作 · [native.rs · scoped_http_extract_and_download](../crates/engine/tests/native.rs) |
| `jsscript` | 脚本 | 有实现 · 限时限内存的 QuickJS，exec()、变量读写与日志通知，不提供 CLR | [script.rs · execute](../crates/engine/src/script.rs) | 动作 · [script.rs · javascript_exec_bridges_variables_without_exposing_system_apis](../crates/engine/tests/script.rs)<br>用例 · [script.rs · javascript_honors_timeouts_and_running_cancellation](../crates/engine/tests/script.rs)<br>边界 · [script.rs · cli_requires_explicit_javascript_grant](../crates/engine/tests/script.rs) |
| `pythonscript` | 未登记 | 缺失 | — | — |
| `runscript` | 未登记 | 缺失 | — | — |

### 其他模块

| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |
| --- | --- | --- | --- | --- |
| `aiclassify` | 模型 | 有实现 · 按候选分类和指定默认项回退 | [ai.rs · execute](../crates/engine/src/ai.rs) | 用例 · [ai.rs · classify_maps_canonical_key_and_explicit_fallback](../crates/engine/tests/ai.rs) |
| `aiextract` | 模型 | 有实现 · 按 JSON Schema 子集校验结构化结果 | [ai.rs · execute](../crates/engine/src/ai.rs) | 用例 · [ai.rs · extraction_validates_nested_data_and_rejects_truncated_results](../crates/engine/tests/ai.rs) |
| `aitext` | 模型 | 有实现 · 文本摘要、改写、翻译等常用模式 | [ai.rs · execute](../crates/engine/src/ai.rs) | 用例 · [ai.rs · task_prompts_and_usage](../crates/engine/tests/ai.rs) |
| `aivision` | 模型 | 有实现 · 向获授权的模型发送内联图片和问题 | [ai.rs · execute](../crates/engine/src/ai.rs) | 用例 · [ai.rs · vision_uses_inline_png](../crates/engine/tests/ai.rs) |
| `audiocontrol` | 音频 | 有实现 · 查询设备、音量、静音与音频会话，不切换默认设备 | [audio.rs · execute](../src/audio.rs) | 用例 · [audio.rs · mock_volume_and_mute_toggle_target_default_render_or_specific_device](../src/audio.rs) |
| `automationscript` | 未登记 | 缺失 | — | — |
| `basic-ocr` | 识别 | 有实现 · Windows 本地 OCR，需已安装对应语言包 | [ocr.rs · execute](../src/ocr.rs) | 条件 · [ocr.rs · recognizes_synthetic_text_with_installed_language](../src/ocr.rs) |
| `chromecontrol` | 未登记 | 缺失 | — | — |
| `cloud_oss` | 未登记 | 缺失 | — | — |
| `clouddata` | 未登记 | 缺失 | — | — |
| `csharpfileapp` | 未登记 | 缺失 | — | — |
| `dboperation` | 资源 | 有实现 · SQLite 查询和执行 | [database.rs · execute](../crates/engine/src/database.rs) | 用例 · [native.rs · sqlite_normalizes_in_memory_sources_and_default_timeouts](../crates/engine/tests/native.rs)<br>动作 · [native.rs · sqlite_preserves_bound_text_and_limits_scope](../crates/engine/tests/native.rs) |
| `dependencycheck` | 资源 | 有实现 · 检查已安装的本地包目录，不下载 | [native.rs · dispatch](../crates/engine/src/native.rs) | 动作 · [semantics.rs · authorized_local_dependency_and_image_roundtrip](../crates/engine/tests/semantics.rs) |
| `excelreadwrite` | 文档 | 有实现 · 本地 xlsx 工作簿、单元格、区域和表格数据，不启动 Excel | [excel.rs · execute](../crates/engine/src/excel.rs) | 动作 · [excel.rs · engine_passes_sheet_handles_and_table_data_between_steps](../crates/engine/tests/excel.rs)<br>用例 · [excel.rs · mapped_rows_templates_and_copy_by_sheet](../crates/engine/tests/excel.rs)<br>用例 · [excel.rs · reads_shared_strings_cached_formulas_and_custom_names](../crates/engine/tests/excel.rs)<br>用例 · [excel.rs · selection_sparse_addresses_formulas_and_layout_roundtrip](../crates/engine/tests/excel.rs) |
| `filesystemwatch` | 文件 | 有实现 · 等待一次变化 | [watch.rs · wait](../crates/engine/src/files/watch.rs) | 用例 · [files.rs · watch_waits_for_creation_and_times_out](../crates/engine/tests/files.rs) |
| `flauiautomation` | 未登记 | 缺失 | — | — |
| `gentempfilepath` | 系统 | 有实现 · 生成临时路径 | [system_steps.rs · temporary](../src/system_steps.rs) | 动作 · [host_behavior.rs · temporary_names_are_unique_and_do_not_create_files](../src/host_behavior.rs)<br>局部 · [system_steps.rs · local_paths_and_safe_defaults](../src/system_steps.rs)<br>拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `getactiveprocessinfo` | 系统 | 有实现 · 前台窗口或进程信息 | [system_steps.rs · foreground](../src/system_steps.rs) | 目标 · [host_behavior.rs · own_process_information_binds_without_reading_the_foreground](../src/host_behavior.rs)<br>拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `getchromeurl` | 未登记 | 缺失 | — | — |
| `getexplorerpath` | 输入 | 有实现 · 资源管理器选区和路径 | [devices.rs · explorer](../src/devices.rs) | — |
| `getfolderpath` | 系统 | 有实现 · 常用已知目录 | [system_steps.rs · folder](../src/system_steps.rs) | 动作 · [host_behavior.rs · windows_folder_and_invalid_folder_are_distinct](../src/host_behavior.rs)<br>局部 · [system_steps.rs · local_paths_and_safe_defaults](../src/system_steps.rs)<br>拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `httpserver` | 未登记 | 缺失 | — | — |
| `imecontrol` | 窗口 | 有实现 · 前台输入法状态 | [windows.rs · ime](../src/win_actions/windows.rs) | — |
| `imgtobase64` | 图像 | 有实现 · 图片和 Base64 双向转换 | [images.rs · execute](../crates/engine/src/images.rs) | 用例 · [images.rs · image_values_preserve_bytes_and_check_mime](../crates/engine/tests/images.rs) |
| `log` | 事件 | 报告事件 · 记录在报告事件中，桌面没有独立日志窗口 | [steps.rs · execute](../crates/engine/src/steps.rs) | 事件 · [semantics.rs · event_payloads_and_delivery_order_are_preserved](../crates/engine/tests/semantics.rs) |
| `longscreenshot` | 未登记 | 缺失 | — | — |
| `mathocr` | 未登记 | 缺失 | — | — |
| `mobilenotification` | 未登记 | 缺失 | — | — |
| `monitor` | 未登记 | 缺失 | — | — |
| `pathextraction` | 路径 | 有实现 · 路径信息、拼接、替换名称和扩展名 | [files.rs · path_extraction](../crates/engine/src/files.rs) | 用例 · [files.rs · pure_path_operations](../crates/engine/tests/files.rs) |
| `pdf` | 文档 | 有实现 · 新建空白页、图片转 PDF、页重排、拆分、合并、旋转和元数据，仅限未加密文档 | [pdf.rs · execute](../crates/engine/src/pdf.rs) | 动作 · [pdf.rs · pdf_sequence_merge_split_and_rotation](../crates/engine/tests/pdf.rs)<br>动作 · [pdf.rs · inherited_page_boxes_and_content_are_isolated_after_extraction](../crates/engine/tests/pdf.rs)<br>动作 · [pdf.rs · images_and_shared_resources_survive_reordering](../crates/engine/tests/pdf.rs)<br>动作 · [pdf.rs · blank_layout_and_unicode_metadata](../crates/engine/tests/pdf.rs) |
| `pinimage` | 图片 | 有实现 · 图片窗口和贴图，支持纯文本贴图 | [pictures.rs · show_step](../src/pictures.rs) | 局部 · [pictures.rs · offscreen_gdi_canvas_and_text](../src/pictures.rs) |
| `playsound` | 系统 | 有实现 · 系统提示音 | [system_steps.rs · execute](../src/system_steps.rs) | 拒绝 · [modules.rs · desktop_capabilities_require_a_host](../crates/engine/tests/modules.rs) |
| `quickeroperations` | 常驻 | 有实现 · 常驻控制命令子集 | [flow.rs · window_command](../src/flow.rs) | 隐藏 · [host_behavior.rs · resident_commands_are_posted_in_order_to_our_queue](../src/host_behavior.rs) |
| `recordsound` | 未登记 | 缺失 | — | — |
| `remotefile` | 未登记 | 缺失 | — | — |
| `reportprogress` | 进度 | 有实现 · 创建、更新和移除进度 | [progress.rs · report](../src/progress.rs) | 控件 · [progress_behavior.rs · progress_updates_hidden_native_controls](../src/progress_behavior.rs)<br>局部 · [progress.rs · progress_range_and_button_values](../src/progress.rs) |
| `restoreactivewindow` | 窗口 | 有实现 · 恢复原前台窗口 | [windows.rs · activate](../src/win_actions/windows.rs) | — |
| `screenrecordingui` | 未登记 | 缺失 | — | — |
| `selectfileinexplorer` | 窗口 | 有实现 · 定位文件 | [launch.rs · select](../src/win_actions/launch.rs) | — |
| `sendmessage` | 未登记 | 缺失 | — | — |
| `smtp` | 未登记 | 缺失 | — | — |
| `tempcloudstore` | 未登记 | 缺失 | — | — |
| `tempimgbed` | 未登记 | 缺失 | — | — |
| `textselecttools` | 交互 | 有实现 · 选择文件或目录、进程、窗口、点和矩形，返回文本 | [interaction.rs · text_selection](../src/interaction.rs) | 局部 · [interaction.rs · text_select_tools_format_files_area_and_target_without_interacting](../src/interaction.rs) |
| `translation` | 未登记 | 缺失 | — | — |
| `virtualdesktop` | 未登记 | 缺失 | — | — |
| `websocket` | 未登记 | 缺失 | — | — |
| `whiteboard` | 未登记 | 缺失 | — | — |
| `winservice` | 未登记 | 缺失 | — | — |
| `writeimagefile` | 图像 | 有实现 · 仅新建文件，JPEG 质量选项 | [images.rs · write_image](../crates/engine/src/images.rs) | 动作 · [semantics.rs · authorized_local_dependency_and_image_roundtrip](../crates/engine/tests/semantics.rs)<br>用例 · [images.rs · images_use_the_authorized_directory_and_never_overwrite](../crates/engine/tests/images.rs) |

## 排除项

`3dsmaxcontrol`、`adobesoftscontrol`、`aftereffectscontrol`、`autocadcontrol`、`blendercontrol`、`cinema4dcontrol`、`coreldrawcontrol`、`excelobjects`、`excelrange`、`illustratorcontrol`、`indesigncontrol`、`mastercamcontrol`、`mayacontrol`、`motuyuncontrol`、`officehelper`、`photoshopcontrol`、`premierecontrol`、`revitcontrol`、`rhinocontrol`、`sketchupcontrol`、`solidworkscontrol`、`wpscontrol`

## 在本地复核

使用 Node.js 22 或更高版本，在本仓库根目录执行。将路径替换为独立检出的本地 Next 项目。

```powershell
$next = 'D:\path\to\quicker-next'
node tools/module-coverage.mjs $next --check
node tools/module-coverage.mjs $next --json
node --test tools/module-coverage.test.mjs
cargo test --locked --release -p quicker-engine --test semantics --test pdf --test excel --test ai
cargo test --locked --release -p quicker-windows --lib -- flow::host_behavior:: progress::progress_behavior::
cargo test --locked --release -p quicker-engine
cargo test --locked --release -p quicker-windows --lib
```

工具只读本地目录，不需要账户、服务或网络。目录键集合变化时先复核排除范围和别名，再更新脚本中的键集合摘要。实现变化时复核能力清单和测试映射，执行 `node tools/module-coverage.mjs $next --write` 重新生成此文档。不要手工修改生成内容。
