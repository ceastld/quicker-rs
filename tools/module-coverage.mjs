// Node 22+。仓库只保存自有实现、证据与规范键，不随工具分发外部目录。
import { readFileSync, writeFileSync, lstatSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { resolve, dirname, basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = fileURLToPath(new URL('../', import.meta.url));
const doc = join(repo, 'docs/module-coverage.md');
const engine = 'crates/engine/src/';
const tests = 'crates/engine/tests/';
const aliases = { if: 'if', 'if-only': 'simpleif', loop: 'each' };
const omit = new Set([
  'adobesoftscontrol', 'autocadcontrol', 'excelobjects', 'excelrange', 'officehelper', 'rhinocontrol',
  '3dsmaxcontrol', 'motuyuncontrol', 'aftereffectscontrol', 'blendercontrol', 'cinema4dcontrol',
  'coreldrawcontrol', 'illustratorcontrol', 'indesigncontrol', 'mastercamcontrol', 'mayacontrol',
  'photoshopcontrol', 'premierecontrol', 'revitcontrol', 'sketchupcontrol', 'solidworkscontrol', 'wpscontrol',
]);
function expect(ok, message) { if (!ok) throw new Error(message); }

// 逐级检查路径，且只读取下文明确列出的文件。Node 的 Stats 不提供 Windows 云端占位属性。
function guard(paths) {
  const candidates = new Set();
  for (const path of paths) {
    const chain = [];
    for (let p = resolve(path); dirname(p) !== p; p = dirname(p)) chain.unshift(p);
    for (const p of chain) {
      expect(!/^(onedrive|dropbox|icloud|onedri~|dropbo~)/i.test(basename(p)), '请使用非云盘的本地检出目录');
      candidates.add(p);
    }
  }
  if (process.platform === 'win32') {
    const cmd = String.raw`
      $ErrorActionPreference='Stop'
      [Console]::InputEncoding=[System.Text.Encoding]::UTF8
      $paths=ConvertFrom-Json -InputObject ([Console]::In.ReadToEnd())
      foreach($path in $paths) {
        $item=Get-Item -LiteralPath $path -Force
        if ($item.Attributes.value__ -band 0x441400) { throw 'Offline file or reparse point' }
      }`;
    execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', cmd],
      { input: JSON.stringify([...candidates]), windowsHide: true });
  }
  for (const p of candidates) {
    expect(!lstatSync(p).isSymbolicLink(), '不允许链接或联接点');
  }
}
function read(p) { return readFileSync(p, 'utf8').replace(/^\uFEFF/, '').replaceAll('\r\n', '\n'); }

// 对应 public/studio.js 的 groups 与 public/step-commands.js 的 completionGroups。
// 常用作为交叉视图，其余分类重复时保留首次出现的类别。
export function inventory(catalog, studio) {
  const all = Object.keys(catalog);
  const keys = all.filter(k => k.startsWith('sys:')).map(k => k.slice(4)).sort();
  const extras = all.filter(k => !k.startsWith('sys:'));
  expect(extras.length === 3 && extras.every(k => Object.hasOwn(aliases, k) &&
    catalog[k].name === catalog['sys:' + aliases[k]]?.name), '目录别名变动，需人工复核');
  const hash = createHash('sha256').update(keys.join('\n')).digest('hex');
  expect(keys.length === 175 && hash === '1d83d0c66a09e8a7c739db9af766d51c3df43263ea0c6c491ae1d31c6bdb352b', 'Next 规范键集合变动，需重新核对分母、排除项与实现');
  expect(omit.size === 22 && [...omit].every(k => keys.includes(k)), '排除项与目录不一致');
  const spec = studio.match(/const\s+groups\s*=\s*\[([\s\S]*?)\];/)?.[1];
  const groups = [...(spec ?? '').matchAll(/\[\s*'([^']+)'\s*,\s*'([^']+)'\s*\]/g)]
    .map(([, label, list]) => [label, [...new Set(list.split(/\s+/))].filter(k => keys.includes(k))]);
  expect(groups.length && groups[0][0] === '常用', '无法定位编辑器步骤分类');
  const seen = new Set(groups.flatMap(([, ks]) => ks));
  groups.push(['其他模块', keys.filter(k => !seen.has(k))]);
  const category = new Map();
  for (const [name, list] of groups.slice(1)) {
    for (const k of list) if (!category.has(k)) category.set(k, name);
  }
  expect(category.size === keys.length, '常用出现了独有步骤，请复核分类归属');
  return { keys, groups, category };
}

const manifest = new Map();
// 每行依次为规范键、实现函数、函数体内的行为锚点和审查确认的能力边界。
function register(route, file, entries) {
  for (const line of entries.trim().split('\n')) {
    const [keys, fn, anchor, note] = line.split(';');
    expect(note && anchor, '无效的能力记录 ' + line);
    for (const key of keys.split(' ')) {
      expect(!manifest.has(key), '重复能力 ' + key);
      manifest.set(key, { route, file, fn, anchor, note });
    }
  }
}
const core = (route, file, entries) => register(route, engine + file + '.rs', entries);
const desktop = (route, file, entries) => register(route, 'src/' + file + '.rs', entries);
core('运行时', 'runtime', `
comment;dispatch;"comment"=>{};注释按设计跳过，不产生执行效果
if simpleif group;dispatch;self.block(body;条件分支与顺序步骤组，不并行
repeat each;dispatch;self.publish(frame,step,"count";按次数或集合循环、停止条件
break;dispatch;Ok(Flow::Break);只在循环内跳出
continue;dispatch;Ok(Flow::Continue);只在循环内跳至下一轮
stop;dispatch;Flow::Return(value);返回、强制停止或报告动作失败
delay;dispatch;self.wait(p.i(;毫秒等待
subprogram;dispatch;validate_call(step;内嵌和已登记的公共子程序
runaction;dispatch;self.invoke(;同步调用已登记动作
statestorage;dispatch;self.load_state();按动作和全局键读写状态
`);
core('步骤', 'steps', `
assign;execute;p.val("input");输入值赋给绑定变量
compute;execute;p.val("expression");内置表达式求值
numcompare strcompare;compare;ord.is_eq();数值和文本比较
regexextract;extract;prepared(;正则提取和分组
splitstring;execute;.split(&sep);按分隔符拆分
joinlist;execute;.join(&sep);列表按分隔符拼接
strreplace;execute;replace(&input;单项文本和正则替换
stringprocess;string_process;to_uppercase();大小写、行处理与常用编码
formatstring;execute;format!("p{key}");编号占位符 0 至 4
listoperations;list_op;items.push(;增删、去重、排序、筛选
dictoperations;dict_op;map.clear();键值增删、列表和查询串
jsonextract;execute;select(&data;简单路径和根节点
getselectedtext;execute;run.host.selection();选中文本或动作参数
getclipboardtext;execute;run.host.clipboard();Unicode 文本
waitclipboardchange;execute;run.host.clipboard_sequence();等待序号变化并处理超时
`);
core('事件', 'steps', `
writeclipboard;execute;Event::Clipboard;文本、清空及 Windows 图片分支
outputtext;execute;Event::Text;粘贴或文字输入
notify;execute;Event::Notify;标题和消息通知
sendkeys;execute;Event::SendKeys;宿主支持的快捷键
openurl;execute;Event::OpenUrl;由宿主确认后打开网址
log;execute;Event::Log;记录在报告事件中，桌面没有独立日志窗口
`);
core('数据', 'data', `
textcounter;execute;encode_utf16();行数、字符数和汉字数
charinfo;execute;unicodeNum;字符和 Unicode 码位
numberprocess;numbers;baseConversion;数值格式和进制
color;color;HEX_ARGB;颜色格式转换，不含屏幕取色
enc;digest;hash_hmac;摘要及 HMAC，不含加解密
newguid;guid;format!(;生成 GUID 和常用格式
randomnum;execute;word();区间随机整数
`);
core('日期', 'dates', `
getcurrenttime;execute;fromUnixTimeStamp;时间源、增减和格式化
computetime;execute;timespan;日期、结束时间和时间差
`);
core('表格', 'tables', 'tableoperation;execute;parse_csv(;内存表、筛选、排序和 CSV、JSON，不含 Excel 与表格窗口');
core('路径', 'files', 'pathextraction;path_extraction;replace_name(;路径信息、拼接、替换名称和扩展名');
core('文件', 'files/operations', `
fileoperation;operation;enumFiles;授权目录中的枚举、创建、复制与移动
checkpathexists;info;inspect(&path);路径信息和摘要
`);
core('文件','files/text', `
readfile;read;read_bytes(;读取文本或图片
writetextfile;write;write_all(;编码、写入和追加
`);
core('文件','files/archive','zip;run;unpack(;ZIP 打包和解压，拒绝密码');
core('文件','files/watch','filesystemwatch;wait;snapshot(;等待一次变化');
core('资源','network', `
http;request;receive(req,download,control);授权来源的 HTTP 请求
download;request;write_new(;授权来源下载到工作目录
htmlextract;extract;selector(path);选择器子集和文本提取
`);
core('文档','pdf','pdf;execute;save_bytes(doc,;新建空白页、图片转 PDF、页重排、拆分、合并、旋转和元数据，仅限未加密文档');
core('文档','excel','excelreadwrite;execute;write::save(book,;本地 xlsx 工作簿、单元格、区域和表格数据，不启动 Excel');
core('模型','ai',`
ai;execute;complete(task,p,runner,;非流式对话、历史消息和用量
aitext;execute;complete(task,p,runner,;文本摘要、改写、翻译等常用模式
aiclassify;execute;complete(task,p,runner,;按候选分类和指定默认项回退
aiextract;execute;complete(task,p,runner,;按 JSON Schema 子集校验结构化结果
aivision;execute;complete(task,p,runner,;向获授权的模型发送内联图片和问题
`);
const taskCalls = {
  ai: 'required(p,"prompt")', aitext: 'text_prompt(p)', aiclassify: 'categories(p)',
  aiextract: 'schema::check(&schema)', aivision: 'image(p)',
};
core('资源','database','dboperation;execute;statement(p,db,;SQLite 查询和执行');
core('图像','images','imgtobase64;execute;STANDARD.encode(;图片和 Base64 双向转换');
core('图像','images','imgprocess;process;resize_exact(;缩放、克隆、灰度、反色、旋转和图标');
core('图像','images','writeimagefile;write_image;encode(&image;仅新建文件，JPEG 质量选项');
core('图像','images/info','imageinfo;read;Tag::Orientation;宽高、格式和部分 EXIF');
core('图像','images/qr', `
createqrcode;create;QrCode::with_error_correction_level;PNG、SVG 和字符二维码，不含 PDF
readqrcode;read;detect_grids();本地二维码识别
`);
desktop('系统','system_steps', `
getwindowtitle getactiveprocessinfo;foreground;target_info(t,window);前台窗口或进程信息
getsysinfo;execute;GetTickCount64();部分系统信息
getfolderpath;folder;SHGetKnownFolderPath;常用已知目录
gentempfilepath;temporary;temp_dir();生成临时路径
msgbox;execute;MessageBoxW(;标准按钮
playsound;execute;MessageBeep(;系统提示音
getclipboardfiles;execute;FileList;剪贴板文件列表
`);
desktop('交互','interaction', `
userinput;input;input_value(;文本、数字、日期
select;select;selection_output(;单项或多项选择
showtext;show_text;GET_WIN_INFO;文字窗口、追加和状态
selectfile;select_file;GetOpenFileNameW;单选、多选和保存路径
selectfolder;select_folder;SHBrowseForFolderW;系统文件夹选择
managelist;manage;dialog(;列表编辑、调整顺序
showmenu;show_menu;popup(;弹出菜单
form;form;form_fields(;常用表单字段和变量回写
`);
desktop('窗口','win_actions/windows', `
windowoperations;operation;SetWindowPos;移动、大小等常用操作
waitwindow;wait;waitfor;按窗口条件等待
restoreactivewindow;activate;SetForegroundWindow;恢复原前台窗口
imecontrol;ime;ImmGetDefaultIMEWnd;前台输入法状态
`);
desktop('窗口','win_actions/process', `
checkprocessexists;exists;find(raw);进程匹配
activateprocessmainwindow;activate;find(&query);激活主窗口
`);
desktop('窗口','win_actions/launch', `
run;run;validate_run(p);确认后启动本地程序
selectfileinexplorer;select;SHOpenFolderAndSelectItems;定位文件
shelloperation;shell;association(;文件关联和常用操作
`);
desktop('输入','devices', `
keyinput;input;parse_keys(;按键组合和重复
keyoperation;keyboard;GetAsyncKeyState;按键状态、按下、松开
waitkeyboard;wait_key;waitingkeys;等待按键
mouse;mouse;MOUSEEVENTF_WHEEL;位置、点击和滚轮
filetoclipboard;execute;FileList;文件路径列表写入剪贴板
getselectedfiles getexplorerpath;explorer;IShellWindows;资源管理器选区和路径
`);
desktop('图片','pictures', `
getclipboardimage;clipboard_image;dib_to_bmp(;读取 PNG 或位图
screencapture screencapturepro;screenshot;capture(;截图、预选范围与剪贴板，Pro 仅 capture
showimage pinimage;show_step;display(;图片窗口和贴图，支持纯文本贴图
searchbmp;search;find(;按颜色或图片匹配，不含 OCR
`);
desktop('进度','progress', `
reportprogress;report;Window::open(;创建、更新和移除进度
showwaitwin;waiting;finish_wait(;显示、等待、更新和关闭窗口
`);

core('资源','native','dependencycheck;dispatch;files::metadata(;检查已安装的本地包目录，不下载');
desktop('识别','ocr','basic-ocr;execute;read_bitmap(&recognizer(;Windows 本地 OCR，需已安装对应语言包');
desktop('音频','audio','audiocontrol;execute;apply(&endpoint,&op);查询设备、音量、静音与音频会话，不切换默认设备');
desktop('输入脚本','devices/inputscript','inputscript;execute;run(data,;多步骤键鼠与等待、文字及已授权文件粘贴，常用 SendKeys 语法');
desktop('交互','interaction','textselecttools;text_selection;file_tool_output(;选择文件或目录、进程、窗口、点和矩形，返回文本');
core('脚本','script','jsscript;execute;runtime.set_interrupt_handler(;限时限内存的 QuickJS，exec()、变量读写与日志通知，不提供 CLR');
desktop('常驻','flow','quickeroperations;window_command;PostMessageW(;常驻控制命令子集');

// 显式登记能回答具体问题的测试。测试文件中的执行器字符串本身不作为实现或测试证据。
const cases = new Map();
function proof(file, rows) {
  for (const row of rows.trim().split('\n')) {
    const [kind, keys, fn] = row.split(' ');
    for (const key of keys.split(',')) {
      const existing = cases.get(key) ?? [];
      cases.set(key,[{file,kind,fn},...existing]);
    }
  }
}
proof(tests + 'runtime.rs', `
动作 assign old_wrappers_and_literal_inputs
动作 repeat,each,if,continue,break,stop nested_loops_break_continue_and_stop_condition
动作 subprogram,runaction,compute subprograms_and_actions_have_separate_frames
动作 jsonextract,joinlist json_to_list_to_text
动作 regexextract,listoperations,getselectedtext,writeclipboard reusable_regex_and_events
边界 group,delay limits_are_not_swallowed
`);
proof(tests + 'modules.rs', `
动作 textcounter,charinfo,numberprocess character_and_numeric_steps
动作 color,enc,newguid,randomnum color_digest_and_random
动作 getcurrenttime,computetime date_timestamp_and_time_span
拒绝 getwindowtitle,getactiveprocessinfo,getsysinfo,getfolderpath,gentempfilepath,msgbox,playsound,getclipboardfiles,waitclipboardchange desktop_capabilities_require_a_host
`);
proof(tests + 'files.rs', `
用例 readfile,writetextfile text_encoding_bom_and_append
用例 fileoperation enumerate_copy_rename_and_count
用例 checkpathexists file_info_hashes_and_scope
用例 pathextraction pure_path_operations
用例 zip zip_roundtrip_empty_subdirectory_and_no_overwrite
用例 filesystemwatch watch_waits_for_creation_and_times_out
`);
proof(tests + 'images.rs', `
用例 imageinfo,imgtobase64 image_values_preserve_bytes_and_check_mime
用例 imgprocess pixel_processing_preserves_alpha_and_aspect_ratio
用例 createqrcode,readqrcode qr_unicode_roundtrip_with_quiet_zone_and_logo
用例 writeimagefile images_use_the_authorized_directory_and_never_overwrite
`);
proof(tests + 'native.rs', `
动作 http,download,htmlextract scoped_http_extract_and_download
动作 dboperation sqlite_preserves_bound_text_and_limits_scope
`);
proof(tests + 'tables.rs', '动作 tableoperation import_sort_filter_and_project_without_reordering_source');
proof('src/interaction.rs', `
局部 userinput input_validation
局部 select,showmenu original_indices_and_menu_data
局部 form form_patch_only_contains_changed_fields
局部 showtext querying_absent_text_window_does_not_open_one
局部 selectfile native_file_formats
`);
proof('src/pictures.rs', `
用例 searchbmp synthetic_bitmap_colors_similarity_and_offsets
局部 getclipboardimage synthetic_dib_orientation_and_color_channels
局部 screencapture,screencapturepro selection_inclusive_coordinates_and_bounds
局部 pinimage offscreen_gdi_canvas_and_text
`);
proof('src/progress.rs','局部 reportprogress,showwaitwin progress_range_and_button_values');
proof('src/win_actions/windows.rs','局部 windowoperations parse_geometry_and_color');
proof('src/win_actions/process.rs','局部 checkprocessexists process_matching');
proof('src/win_actions/launch.rs','边界 run denied_before_confirmation');
proof('src/devices.rs','局部 keyinput,mouse parses_quicker_keyboard_and_mouse_coordinates');
proof('src/devices/inputscript.rs','用例 inputscript mock_executes_mixed_script_in_order');
proof('src/audio.rs','用例 audiocontrol mock_volume_and_mute_toggle_target_default_render_or_specific_device');
proof('src/interaction.rs','局部 textselecttools text_select_tools_format_files_area_and_target_without_interacting');
proof(tests+'script.rs',`
边界 jsscript cli_requires_explicit_javascript_grant
用例 jsscript javascript_honors_timeouts_and_running_cancellation
动作 jsscript javascript_exec_bridges_variables_without_exposing_system_apis
`);


proof(tests+'semantics.rs', `
动作 group,simpleif,numcompare,strcompare groups_and_aliases_respect_order_and_branch_conditions
动作 getclipboardtext,strreplace,splitstring,stringprocess,formatstring text_pipeline_normalizes_unicode_and_escapes
动作 dictoperations dictionary_preserves_types_and_query_encoding
事件 outputtext,sendkeys,notify,openurl,log event_payloads_and_delivery_order_are_preserved
动作 delay,waitclipboardchange delay_and_clipboard_sequence_gate_following_steps
动作 statestorage action_and_global_state_are_isolated_and_resettable
动作 dependencycheck,readfile,createqrcode,imgprocess,writeimagefile,imageinfo,readqrcode authorized_local_dependency_and_image_roundtrip
`);
proof('src/progress_behavior.rs',`
控件 reportprogress progress_updates_hidden_native_controls
控件 showwaitwin wait_dialog_refreshes_buttons_and_receives_its_own_command
`);
proof('src/state_store.rs','动作 statestorage state_store_writes_only_explicit_successful_changes');
proof('src/ocr.rs','条件 basic-ocr recognizes_synthetic_text_with_installed_language');
proof('src/win_actions/windows.rs','用例 waitwindow own_hidden_window_only');
proof('src/win_actions/launch.rs','局部 run bounded_console_capture');
proof('src/system_steps.rs','局部 getfolderpath,gentempfilepath local_paths_and_safe_defaults');
proof('src/host_behavior.rs',`
隐藏 windowoperations,waitwindow move_and_wait_for_own_hidden_window
隐藏 quickeroperations resident_commands_are_posted_in_order_to_our_queue
隐藏 screencapture background_capture_contains_only_synthetic_window_pixels
目标 getwindowtitle window_card_example_renders_an_owned_hidden_target
目标 getactiveprocessinfo own_process_information_binds_without_reading_the_foreground
动作 checkprocessexists process_query_binds_own_pid_and_clears_missing_result
动作 gentempfilepath temporary_names_are_unique_and_do_not_create_files
动作 getfolderpath windows_folder_and_invalid_folder_are_distinct
动作 getsysinfo uptime_is_bounded_by_system_ticks
拦截 showtext window_card_example_renders_an_owned_hidden_target
`);
proof(tests+'native.rs',`
用例 dboperation sqlite_normalizes_in_memory_sources_and_default_timeouts
`);

proof(tests+'pdf.rs',`
动作 pdf blank_layout_and_unicode_metadata
动作 pdf images_and_shared_resources_survive_reordering
动作 pdf inherited_page_boxes_and_content_are_isolated_after_extraction
动作 pdf pdf_sequence_merge_split_and_rotation
`);
proof(tests+'excel.rs',`
用例 excelreadwrite selection_sparse_addresses_formulas_and_layout_roundtrip
用例 excelreadwrite reads_shared_strings_cached_formulas_and_custom_names
用例 excelreadwrite mapped_rows_templates_and_copy_by_sheet
动作 excelreadwrite engine_passes_sheet_handles_and_table_data_between_steps
`);
proof(tests+'ai.rs',`
动作 ai actual_action_binds_chat_outputs_without_secret_in_trace
用例 aitext task_prompts_and_usage
用例 aiclassify classify_maps_canonical_key_and_explicit_fallback
用例 aiextract extraction_validates_nested_data_and_rejects_truncated_results
用例 aivision vision_uses_inline_png
`);

const squash = s => s.replace(/^\s*\/\/.*$/gm, '').replace(/\s+/g, '');
function body(source, name) {
  source = source.replaceAll('#[test]', '');
  const fn = new RegExp('^([ \\t]*)(?:pub(?:\\([^)]*\\))?\\s+)?(?:unsafe\\s+)?fn\\s+' + name + '\\s*\\(', 'm').exec(source);
  if (!fn) return '';
  const start = source.slice(fn.index + fn[0].length);
  const end = new RegExp('\\n' + fn[1] + '\\}(?=\\s|$)').exec(start);
  return squash(start.slice(0, end?.index));
}
// 函数里可能有相同字段名。只在指定 match 分支中寻找调用或动作，避免别的分支替代空实现。
function branches(code, key) {
  const pattern = new RegExp('"' + key + '"(?:\\|"[a-z0-9_-]+")*(?:if[^{}]{1,240}?)?=>', 'g');
  return [...code.matchAll(pattern)].map(match => {
    const start = match.index + match[0].length;
    let depth=0, quoted=false;
    for (let i=start; i<code.length; i++) {
      const c=code[i];
      if (quoted && c==='\\') { i++; continue; }
      if (c==='"') quoted=!quoted;
      if (quoted) continue;
      if (c===',' && depth===0) return code.slice(start,i);
      if ('([{'.includes(c)) depth++;
      if (')]}'.includes(c)) depth--;
      if (depth===0 && code[start]==='{') return code.slice(start,i+1);
      if (depth<0) return code.slice(start,i);
    }
    return code.slice(start);
  });
}
function arm(code, key, marker='') {
  return branches(code,key).some(fragment => fragment.includes(marker));
}
const files = new Set([
  engine + 'model.rs', engine + 'steps.rs', engine + 'runtime.rs', engine + 'native.rs',
  engine + 'files.rs', engine + 'images.rs', 'src/flow.rs', 'src/win_actions.rs',
  ...[...manifest.values(), ...cases.values()].flat().map(row => row.file),
]);

export function audit(inv, sources) {
  const src = file => sources.get(file) ?? '';
  const model = src(engine + 'model.rs');
  const list = model.match(/const\s+MODULES\s*:[^=]*=\s*&\[([\s\S]*?)\];/)?.[1] ?? '';
  const names = [...list.matchAll(/"([a-z0-9_-]+)"/g)].map(m => m[1]);
  const declared = new Set(names);
  expect(names.length && names.length === declared.size, 'MODULES 为空或含重复键');
  const compile = body(model, 'compile_block');
  expect(compile.includes('strip_prefix("sys:")') && compile.includes('MODULES.contains(&op)') &&
    compile.includes('"if-only"=>"simpleif"') && compile.includes('"loop"=>"each"'), '请复核编译器的别名和登记检查');
  const mismatch = [...new Set([...declared, ...manifest.keys()])].filter(k =>
    !inv.keys.includes(k) || !declared.has(k) || !manifest.has(k) || omit.has(k));
  expect(!mismatch.length, '声明、能力清单或目录不一致 ' + mismatch.join(', '));
  expect([...cases.keys()].every(key => manifest.has(key)), '存在未登记实现的测试映射');
  const runtime = body(src(engine + 'runtime.rs'), 'dispatch');
  const steps = body(src(engine + 'steps.rs'), 'execute');
  const flow = body(src('src/flow.rs'), 'desktop');
  const nativeEntry = src(engine + 'native.rs');
  expect(body(nativeEntry, 'execute').includes('self.dispatch('), '原生资源入口没有调用分派器');
  const native = body(nativeEntry, 'dispatch');
  const viaSteps = runtime.includes('steps::execute(');
  const delegated = viaSteps && steps.includes('_=>returndelegated(') &&
    body(src(engine + 'steps.rs'), 'delegated').includes('host.desktop(');
  const platform = { 交互: 'interaction', 图片: 'pictures', 系统: 'system_steps',
    窗口: 'win_actions', 进度: 'progress', 输入: 'devices' };
  function routed(key, item) {
    const route = item.route;
    const action = item.fn==='execute' ? squash(item.anchor) : item.fn+'(';
    if (route === '运行时') return arm(runtime, key,key==='comment'?'{}':squash(item.anchor));
    if (['步骤', '事件', '表格', '日期', '数据', '路径'].includes(route)) {
      if (!(viaSteps && arm(steps, key))) return false;
      if (route === '步骤') return arm(steps,key,action);
      if (route === '事件') return arm(steps,key,action) && body(src('src/flow.rs'), 'emit').includes(item.anchor);
      if (route === '数据') return steps.includes('data::execute(') && arm(body(src(item.file), 'execute'), key,action);
      if (route === '日期') return steps.includes('dates::execute(');
      if (route === '表格') return steps.includes('tables::execute(');
      if (route === '路径') return steps.includes('files::path_extraction(');
      return true;
    }
    if (route === '系统') return viaSteps && arm(steps,key) && steps.includes('host.desktop(') &&
      flow.includes('system_steps::execute(') && arm(body(src(item.file),'execute'),key,action);
    const fromRuntime = arm(runtime,key) && runtime.includes('self.host.desktop(');
    if (!(fromRuntime || delegated) || !arm(flow,key)) return false;
    if (route === '识别') return arm(flow,key,'ocr::execute(');
    if (route === '常驻') return arm(flow,key,'window_command(');
    if (route === '脚本') return arm(runtime,key,'script::execute(') && arm(runtime,key,'self.host.desktop(')
      && arm(flow,key,'self.confirm(') && body(src(item.file),'execute').includes('finish.call(');
    if (route === '音频') return arm(flow,key,'audio::execute(') && body(src(item.file),'execute').includes('resolve(&api,');
    if (route === '输入脚本') return arm(flow,key,'devices.execute(')
      && arm(body(src('src/devices.rs'),'execute'),key,'inputscript::execute(');
    if (['文件','资源','图像','文档','模型'].includes(route)) {
      if (!arm(flow,key,'self.resource(') || !arm(native,key)) return false;
      if (route === '模型') {
        const ai = src(item.file);
        const task = body(ai.slice(ai.search(/impl\s+Task\s*\{/)), 'new');
        const entry = body(ai,'execute');
        return arm(native,key,'ai::execute(') && arm(task,key,taskCalls[key])
          && entry.includes('Task::new(runner,p)') && entry.includes('task.body(')
          && entry.includes('network::receive(');
      }
      if (route === '文档') {
        const entry = body(src(item.file),'execute');
        if (key==='pdf') return arm(native,key,'pdf::execute(')
          && entry.includes('info::read(') && entry.includes('transform(p,') && entry.includes('files::write_new(');
        return key==='excelreadwrite' && arm(native,key,'self.workbooks.execute(')
          && squash(nativeEntry).includes('workbooks:crate::excel::Session')
          && entry.includes('data::extract(') && entry.includes('files::write_new(');
      }
      if (route === '文件') {
        const dispatch = body(src(engine + 'files.rs'), 'execute');
        return native.includes('files::execute(') && (arm(dispatch,key) || dispatch.includes('runner=="'+key+'"'));
      }
      if (route === '图像') return native.includes('images::execute(') && arm(body(src(engine+'images.rs'),'execute'),key,action);
      return arm(native,key,item.file === engine+'native.rs' ? squash(item.anchor) : '::'+item.fn+'(');
    }
    const name = platform[route];
    const file = src('src/' + name + '.rs');
    const method = arm(flow,key,name+'::execute_with(') || arm(flow,key,name+'.execute_with(') ? 'execute_with' : 'execute';
    const entry = body(file,method);
    const dispatch = entry.includes('execute_with(') ? body(file,'execute_with') : entry;
    return name && (arm(flow,key,name+'::'+method+'(') || arm(flow,key,name+'.'+method+'(')) && arm(dispatch,key,action);
  }
  return inv.keys.map(key => {
    const item = manifest.get(key);
    const record = { key, category: inv.category.get(key), declared: declared.has(key), routed: false, handled: false };
    if (!item) return { ...record, status: omit.has(key) ? '排除' : '缺失' };
    const evidence = cases.get(key) ?? [];
    for (const proof of evidence) {
      const test = body(src(proof.file),proof.fn);
      expect(test.includes('assert') && new RegExp('#\\[test\\]\\s*fn\\s+'+proof.fn+'\\(').test(src(proof.file)),
        '测试证据失效 ' + key + ' ' + proof.fn);
    }
    record.routed = Boolean(routed(key,item));
    const implementation = body(src(item.file),item.fn);
    record.handled = record.routed && implementation.includes(squash(item.anchor));
    if (key === 'log') {
      expect(body(src('src/flow.rs'),'emit').includes('Event::Log{..}=>Ok(())'), '日志处理变化，请重新评估');
    }
    const status = !record.routed ? '仅声明' : !record.handled ? '待复核' : key==='comment' ? '跳过' :
      key==='log' ? '报告事件' : '有实现';
    return { ...record, ...item, status, proof:evidence[0], additionalProof:evidence.slice(1) };
  });
}

export function localSources() {
  guard([...files].map(file=>join(repo,file)));
  return new Map([...files].map(file=>[file,read(join(repo,file))]));
}

export function run(next, mode='--check') {
  expect(next && !next.startsWith('--'), '用法 node tools/module-coverage.mjs <本地 Next 目录> [--check|--write|--json]');
  expect(['--check','--write','--json'].includes(mode), '未知输出模式');
  const catalogPath = resolve(next,'public/assets/step-catalog.json');
  const studioPath = resolve(next,'public/studio.js');
  guard([catalogPath,studioPath,...[...files].map(p=>join(repo,p)),dirname(doc)]);
  const inv = inventory(JSON.parse(read(catalogPath)),read(studioPath));
  const rows = audit(inv,new Map([...files].map(p=>[p,read(join(repo,p))])));
  const errors = rows.filter(r=>r.declared && !r.handled);
  if (mode==='--json') console.log(JSON.stringify(rows,null,2));
  expect(!errors.length, '需复核实现或路由 ' + errors.map(r=>r.key+' '+r.status+' '+r.fn+' '+r.anchor).join(', '));
  if (mode==='--json') return;
  const markdown = report(inv,rows);
  if (lstatSync(doc,{throwIfNoEntry:false})) guard([doc]);
  if (mode==='--write') writeFileSync(doc,markdown);
  else expect(read(doc)===markdown, '文档已过期，请复核后使用 --write 更新');
  console.log('已核对 '+rows.length+' 个规范键，排除 '+omit.size+' 项，声明与路由 '+manifest.size+' 项。');
}
if (process.argv[1] && resolve(process.argv[1])===fileURLToPath(import.meta.url)) {
  try { run(process.argv[2], process.argv[3]); }
  catch(error) { console.error(error.message); process.exitCode=1; }
}
function report(inv,rows) {
  const scope = rows.filter(r=>r.status!=='排除');
  const count = (list,status) => list.filter(r=>r.status===status).length;
  const implemented = list=>count(list,'有实现');
  const routed = list=>list.filter(r=>r.routed).length;
  const behavior = row => row.status==='有实现' && ['动作','用例','隐藏','事件','控件','目标'].includes(row.proof?.kind);
  const covered = list=>list.filter(behavior).length;
  const percent = n=>(100*n/scope.length).toFixed(1)+'%';
  const code = s => '`'+s+'`';
  const keys = list=>list.map(k=>code(k)).join('、');
  const link = ({file,fn})=>'['+file.split('/').at(-1)+' · '+fn+'](../'+file+')';
  const output=[
    '# Windows 步骤实现与验证索引',
    '',
    '**'+implemented(scope)+' / '+scope.length+' 项（'+percent(implemented(scope))+'）有可定位的处理逻辑。** 其中不少只实现了常用参数。另有 '+count(scope,'报告事件')+' 项只产生报告事件，'+count(scope,'跳过')+' 项按设计跳过，'+count(scope,'缺失')+' 项未登记。这个比例只统计模块入口，无法用来估计完整动作能否运行。',
    '',
    '有处理逻辑的 '+implemented(scope)+' 项中，'+covered(scope)+' 项有至少一种常用行为的断言，另外 '+(implemented(scope)-covered(scope))+' 项需要补充行为验证。系统事件、隐藏窗口、控件和目标字段的证据各有边界，下表分开列出。','',
    '## 统计方法',
    '',
    '- 输入为本地 Next 的 '+code('public/assets/step-catalog.json')+'，共 '+(inv.keys.length+3)+' 条记录。'+code('if')+'、'+code('if-only')+'、'+code('loop')+' 分别映射到 '+code('sys:if')+'、'+code('sys:simpleif')+'、'+code('sys:each')+'，去重后 '+inv.keys.length+' 个规范键。下表均省略 '+code('sys:')+'。',
    '- 仅排除 '+omit.size+' 个指定第三方软件的控制模块，保留通用窗口、系统、跨浏览器控制、Excel 文件读写和 Everything 搜索。分类来自 Next 的 '+code('public/studio.js')+'，按 '+code('public/step-commands.js')+' 的规则收集未分类项。“常用”与其他分类重复，合计只统计一次。',
    '- [编译器声明](../crates/engine/src/model.rs)与分派路径均核对到 '+routed(scope)+' 项（'+percent(routed(scope))+'）。'+code('comment')+' 的分支为空，'+code('log')+' 在报告中记录事件，当前 Windows 事件处理器直接返回。两者单列。',
    '- [审计脚本](../tools/module-coverage.mjs)维护人工审查的实现函数、行为特征、适用范围及测试映射。复核时从[运行时](../crates/engine/src/runtime.rs)和[步骤分派](../crates/engine/src/steps.rs)继续追踪到 [Windows 宿主](../src/flow.rs)或[原生资源入口](../crates/engine/src/native.rs)，检查登记键、分支、目标函数及函数中的行为特征。仅声明、路由断开或实现特征失效都会报错。',
    '- 静态检查不解析完整 Rust 语法、条件编译和调用图，也不推断全部参数支持度。每行列出已审查的子集。所有测试证据均指已核对的测试源码，执行结果以本地或 CI 运行记录为准。',
    '',
    'AI 测试使用本机回环模拟服务核对请求内容、响应处理与变量绑定，未评估线上模型质量。PDF 和工作簿测试用临时数据验证文件往返。PDF 重建页树时仅复制绘制所需内容，不保留书签、表单或批注。','',
    '## 按分类统计',
    '',
    '| 分类 | 范围内 | 已登记并分派 | 有处理逻辑 | 常用行为证据 | 尚缺 |',
    '| --- | ---: | ---: | ---: | ---: | ---: |',
  ];
  function summary(name,list) {
    output.push('| '+[name,list.length,routed(list),implemented(list),covered(list),count(list,'缺失')].join(' | ')+' |');
  }
  for (const [group,list] of inv.groups) {
    summary(group==='常用'?'常用（交叉）':group,scope.filter(r=>group==='常用'?list.includes(r.key):r.category===group));
  }
  summary('去重合计',scope);
  output.push('','## 测试证据','',
    '| 标签 | 模块数 | 证据边界 |','| --- | ---: | --- |');
  for (const [kind,note] of [
    ['动作','测试执行组合动作或内存宿主路径，可能共用同一条动作。'],
    ['用例','针对模块或执行器的功能回归，包含合成图片和临时目录。'],
    ['隐藏','自建隐藏窗口验证移动、等待、后台截图像素和常驻命令投递。命令接收后的面板操作未验证。'],
    ['控件','更新隐藏原生控件并回读文本、数值和按钮状态。未验证可见窗口及异步生命周期。'],
    ['目标','自建隐藏窗口替代前台目标，验证生产函数输出及引擎变量绑定。未验证真实前台选择与失焦。'],
    ['事件','核对事件参数、顺序以及宿主接收结果。未投递真实按键、通知或网址。只生成报告的 log 单列，不计入行为合计。'],
    ['条件','本机 OCR 语言包存在时验证合成图片文字，缺少语言包时跳过。未计入常用行为合计。'],
    ['拦截','只检查下游收到的输入。示例内容可核对，界面效果仍需验证。'],
    ['局部','只验证参数、辅助函数、几何、离屏数据或窗口状态，不证明真实交互。'],
    ['边界','只登记了限制、错误或拒绝路径。'],
    ['拒绝','仅断言未授权宿主拒绝请求。'],
    [undefined,'本清单尚未登记直接测试证据。'],
  ]) {
    output.push('| '+(kind??'未登记')+' | '+scope.filter(r=>r.proof?.kind===kind).length+' | '+note+' |');
  }
  output.push('','每个键按首个证据标签归类，其他相关测试一并列在逐项索引中。行为合计只统计有实现的动作、用例、隐藏、控件、目标和事件六类。同一测试可以验证多个模块。','',
    '### 待补行为验证','',
    '以下模块已有处理逻辑，目前没有登记无条件的行为证据，或只验证了局部、拦截和失败路径。','',
    keys(scope.filter(r=>r.status==='有实现'&&!behavior(r)).map(r=>r.key)),'',
    '## 优先补齐的差距','',
    '1. 先补验证。为桌面输入、剪贴板、窗口与截图增加隔离测试，校验取消、失焦和超时后的副作用。对已有模块按操作类型建立输入、输出和失败回归。可以先从有跨模块调用的表格、文件和图像处理开始。',
    '2. 优先补足键鼠脚本实机验证、文件搜索和通用窗口自动化，验证对旧动作变量和坐标的兼容性。',
    '3. 网络服务、脚本、自定义界面及录屏需分别界定授权、资源和生命周期，再用真实协议或隔离样例验收。','',
    '## 逐项索引','',
    '链接指向实现或测试文件，链接文字中的函数名便于定位。未登记键可在[编译器白名单](../crates/engine/src/model.rs)核对。');
  for (const [group] of inv.groups.slice(1)) {
    const list=scope.filter(r=>r.category===group);
    output.push('','### '+group,'','| 规范键 | 路径 | 状态及范围 | 实现 | 测试证据 |','| --- | --- | --- | --- | --- |');
    for (const row of list) {
      const test=row.proof ? [row.proof,...row.additionalProof].map(p=>p.kind+' · '+link(p)).join('<br>') : '—';
      output.push('| '+[code(row.key),row.route??'未登记',row.note?row.status+' · '+row.note:row.status,
        row.file ? link(row) : '—',test].join(' | ')+' |');
    }
  }
  output.push('','## 排除项','',keys([...omit].sort()),'','## 在本地复核','',
    '使用 Node.js 22 或更高版本，在本仓库根目录执行。将路径替换为独立检出的本地 Next 项目。','',
    '```powershell',
    "$next = 'D:\\path\\to\\quicker-next'",
    'node tools/module-coverage.mjs $next --check',
    'node tools/module-coverage.mjs $next --json',
    'node --test tools/module-coverage.test.mjs',
    'cargo test --locked --release -p quicker-engine --test semantics --test pdf --test excel --test ai',
    'cargo test --locked --release -p quicker-windows --lib -- flow::host_behavior:: progress::progress_behavior::',
    'cargo test --locked --release -p quicker-engine',
    'cargo test --locked --release -p quicker-windows --lib',
    '```','',
    '工具只读本地目录，不需要账户、服务或网络。目录键集合变化时先复核排除范围和别名，再更新脚本中的键集合摘要。实现变化时复核能力清单和测试映射，执行 '+code('node tools/module-coverage.mjs $next --write')+' 重新生成此文档。不要手工修改生成内容。','');
  return output.join('\n');
}
