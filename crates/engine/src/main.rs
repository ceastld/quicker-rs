use quicker_engine::{
    Engine, Error, Event, Host, MemoryHost, Options, Program, Result, Value, Values,
};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

const HELP: &str =
    "qk-run run <动作.json|-> [--inputs JSON] [--param 文本] [--selection 文本] [--clipboard 文本]
    [--library 子程序.json] [--action 动作.json] [--trace] [--max-steps 数量] [--timeout 毫秒]
    [--allow-dir 只读顶层目录 | --workspace 工作目录 [--write]] [--allow-origin 网址] [--ai-config 路径或-] [--allow-js]
qk-run modules
默认在内存中模拟桌面。- 可从标准输入读取动作、选区或剪贴板中的一项。";

fn ioerr(e: io::Error) -> Error {
    Error::new("IO", e.to_string())
}
fn invalid(s: &str) -> Error {
    Error::new("INVALID_INPUT", s)
}
fn input(arg: &str, stdin: &mut bool, file: bool) -> Result<String> {
    if arg == "-" {
        if *stdin {
            return Err(invalid("标准输入只能读取一次"));
        }
        *stdin = true;
        let mut value = String::new();
        io::stdin().read_to_string(&mut value).map_err(ioerr)?;
        Ok(value)
    } else if file {
        fs::read_to_string(arg).map_err(ioerr)
    } else {
        Ok(arg.to_owned())
    }
}

#[derive(Default)]
struct Offline {
    allow_js: bool,
    memory: MemoryHost,
    directory: Option<PathBuf>,
    resources: quicker_engine::native::Resources,
}

fn denied() -> Error {
    Error::new(
        "PERMISSION",
        "仅允许读取 --allow-dir 明确指定的目录顶层普通文件",
    )
}
fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x441400 != 0 {
            return false;
        }
    }
    meta.is_file() && !meta.is_symlink()
}
impl Host for Offline {
    fn native_files(&self) -> bool {
        self.resources.root.is_some()
    }
    fn desktop(&mut self, runner: &str, inputs: &Values) -> Result<Values> {
        if runner == "jsscript" {
            return if self.allow_js {
                Ok(Values::new())
            } else {
                Err(Error::new("PERMISSION", "仅对已审查动作指定 --allow-js"))
            };
        }
        self.resources.execute(runner, inputs)
    }
    fn emit(&mut self, event: &Event) -> Result<()> {
        self.memory.emit(event)
    }
    fn clipboard(&mut self) -> Result<String> {
        self.memory.clipboard()
    }
    fn selection(&mut self) -> Result<String> {
        self.memory.selection()
    }
    fn files(&mut self, path: &str, pattern: &str) -> Result<Vec<String>> {
        let dir = self.directory.as_ref().ok_or_else(denied)?;
        if Path::new(path).canonicalize().map_err(ioerr)? != *dir {
            return Err(denied());
        }
        let pattern = fancy_regex::escape(pattern)
            .replace("\\*", ".*")
            .replace("\\?", ".");
        let re = fancy_regex::Regex::new(&format!("(?i)^{pattern}$"))
            .map_err(|e| invalid(&e.to_string()))?;
        let mut files = vec![];
        for entry in fs::read_dir(path).map_err(ioerr)? {
            let entry = entry.map_err(ioerr)?;
            if regular(&entry.metadata().map_err(ioerr)?)
                && re
                    .is_match(entry.file_name().to_string_lossy().as_ref())
                    .unwrap_or(false)
            {
                files.push(entry.path().to_string_lossy().into_owned());
            }
        }
        files.sort();
        Ok(files)
    }
    fn file_info(&mut self, path: &str) -> Result<Values> {
        let dir = self.directory.as_ref().ok_or_else(denied)?;
        let file = Path::new(path);
        if !regular(&file.symlink_metadata().map_err(ioerr)?)
            || file.canonicalize().map_err(ioerr)?.parent() != Some(dir.as_path())
        {
            return Err(denied());
        }
        let mut file = fs::File::open(file).map_err(ioerr)?;
        let mut hash = Sha256::new();
        let length = io::copy(&mut file, &mut hash).map_err(ioerr)?;
        Ok(Values::from_iter([
            ("fileLength".into(), length.into()),
            ("sha256hash".into(), format!("{:x}", hash.finalize()).into()),
            ("isExists".into(), true.into()),
            ("isFile".into(), true.into()),
            ("isFolder".into(), false.into()),
        ]))
    }
}

fn run() -> Result<()> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("run") => {}
        Some("modules") => {
            println!("{}", serde_json::to_string(Program::modules()).unwrap());
            return Ok(());
        }
        Some("--help" | "-h") | None => {
            println!("{HELP}");
            return Ok(());
        }
        _ => return Err(invalid(HELP)),
    }
    let mut stdin = false;
    let mut engine = Engine::new();
    let path = args.next().ok_or_else(|| invalid("缺少动作路径"))?;
    let root = Program::compile(&input(&path, &mut stdin, true)?)?;
    let id = if root.id.is_empty() {
        "main".to_owned()
    } else {
        root.id.clone()
    };
    engine.register(&id, root)?;
    let mut options = Options::default();
    let mut host = Offline::default();
    let mut origins = vec![];
    let mut ai = None;
    while let Some(option) = args.next() {
        if option == "--allow-js" {
            host.allow_js = true;
            continue;
        }
        if option == "--write" {
            host.resources.writable = true;
            continue;
        }
        if option == "--trace" {
            options.trace = true;
            continue;
        }
        let value = args.next().ok_or_else(|| invalid("缺少参数值"))?;
        match option.as_str() {
            "--ai-config" => {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct ModelConfig {
                    endpoint: String,
                    model: String,
                    #[serde(default, rename = "apiKey")]
                    key: String,
                }
                let data = input(&value, &mut stdin, true)?;
                let cfg: ModelConfig = serde_json::from_str(data.trim_start_matches('\u{feff}'))
                    .map_err(|_| invalid("模型配置应包含 endpoint、model 及可选的 apiKey"))?;
                ai = Some(quicker_engine::ai::AiConfig::new(
                    &cfg.endpoint,
                    &cfg.model,
                    &cfg.key,
                )?);
            }
            "--workspace" => host.resources.root = Some(PathBuf::from(value)),
            "--allow-origin" => origins.push(value),
            "--inputs" => {
                let json = if let Some(p) = value.strip_prefix('@') {
                    input(p, &mut stdin, true)?
                } else {
                    value
                };
                options.inputs = serde_json::from_str(json.trim_start_matches('\u{feff}'))
                    .map_err(|_| invalid("输入参数应为 JSON 对象"))?;
            }
            "--param" => options.param = value,
            "--selection" => host.memory.selection = Some(input(&value, &mut stdin, false)?),
            "--clipboard" => host.memory.clipboard = Some(input(&value, &mut stdin, false)?),
            "--allow-dir" => {
                host.directory = Some(Path::new(&value).canonicalize().map_err(ioerr)?)
            }
            "--max-steps" => {
                options.max_steps = value.parse().map_err(|_| invalid("无效的步数"))?
            }
            "--timeout" => {
                options.timeout =
                    Duration::from_millis(value.parse().map_err(|_| invalid("无效的超时"))?)
            }
            "--library" | "--action" => {
                let program = Program::compile(&input(&value, &mut stdin, true)?)?;
                let key = if program.id.is_empty() {
                    program.name.clone()
                } else {
                    program.id.clone()
                };
                if option == "--library" {
                    engine.register_library(&key, program)?;
                } else {
                    engine.register(&key, program)?;
                }
            }
            _ => return Err(invalid(&format!("未知参数 {option}"))),
        }
    }
    if host.resources.root.is_some() && host.directory.is_some() {
        return Err(invalid("--workspace 与 --allow-dir 不能同时使用"));
    }
    if host.resources.writable && host.resources.root.is_none() {
        return Err(invalid("--write 需要明确指定 --workspace"));
    }
    let mut grants = quicker_engine::native::Resources::for_run(&options);
    grants.root = host.resources.root.take();
    grants.writable = host.resources.writable;
    grants.ai = ai;
    for url in origins {
        grants.allow_origin(&url)?
    }
    host.resources = grants;
    let mut result = engine.run(&id, &options, &mut host)?;
    for step in &result.trace {
        eprintln!("{}", serde_json::to_string(step).unwrap());
    }
    result.trace.clear();
    let mut report: Value = serde_json::to_value(result).map_err(|e| invalid(&e.to_string()))?;
    report["ok"] = true.into();
    println!("{report}");
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", serde_json::to_string(&e).unwrap());
            ExitCode::FAILURE
        }
    }
}
