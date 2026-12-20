use crate::{Error, Result, Value, Values, expr::Expr, value::*};
use std::collections::HashMap;

pub const MODULES: &[&str] = &[
    "comment",
    "group",
    "if",
    "simpleif",
    "repeat",
    "each",
    "continue",
    "break",
    "stop",
    "delay",
    "subprogram",
    "runaction",
    "assign",
    "compute",
    "numcompare",
    "strcompare",
    "regexextract",
    "strreplace",
    "splitstring",
    "joinlist",
    "formatstring",
    "stringprocess",
    "listoperations",
    "dictoperations",
    "jsonextract",
    "getclipboardtext",
    "getselectedtext",
    "writeclipboard",
    "outputtext",
    "notify",
    "log",
    "sendkeys",
    "openurl",
    "fileoperation",
    "pathextraction",
    "checkpathexists",
    "tableoperation",
    "statestorage",
    "textcounter",
    "charinfo",
    "numberprocess",
    "color",
    "enc",
    "newguid",
    "randomnum",
    "getcurrenttime",
    "computetime",
    "getwindowtitle",
    "getactiveprocessinfo",
    "getsysinfo",
    "getfolderpath",
    "gentempfilepath",
    "msgbox",
    "playsound",
    "getclipboardfiles",
    "waitclipboardchange",
    "readfile",
    "writetextfile",
    "zip",
    "filesystemwatch",
    "http",
    "download",
    "htmlextract",
    "dboperation",
    "imageinfo",
    "imgtobase64",
    "imgprocess",
    "createqrcode",
    "readqrcode",
    "writeimagefile",
    "userinput",
    "select",
    "showtext",
    "selectfile",
    "selectfolder",
    "managelist",
    "showmenu",
    "form",
    "run",
    "checkprocessexists",
    "activateprocessmainwindow",
    "waitwindow",
    "windowoperations",
    "restoreactivewindow",
    "imecontrol",
    "selectfileinexplorer",
    "shelloperation",
    "getclipboardimage",
    "screencapture",
    "screencapturepro",
    "showimage",
    "pinimage",
    "searchbmp",
    "keyinput",
    "keyoperation",
    "waitkeyboard",
    "mouse",
    "filetoclipboard",
    "getselectedfiles",
    "getexplorerpath",
    "quickeroperations",
    "dependencycheck",
    "showwaitwin",
    "reportprogress",
    "basic-ocr",
    "ai",
    "aitext",
    "aiclassify",
    "aiextract",
    "aivision",
    "excelreadwrite",
    "pdf",
    "jsscript",
    "inputscript",
    "audiocontrol",
    "textselecttools",
];

#[derive(Debug)]
pub struct Program {
    pub id: String,
    pub name: String,
    pub(crate) root: Scope,
    pub(crate) single: bool,
}

#[derive(Debug)]
pub(crate) struct Variable {
    pub kind: String,
    pub initial: Value,
    pub input: bool,
    pub output: bool,
    pub save: bool,
}

#[derive(Debug)]
pub(crate) struct Scope {
    pub id: String,
    pub name: String,
    pub vars: HashMap<String, Variable>,
    pub steps: Vec<Step>,
    pub subs: Vec<Scope>,
}
#[derive(Debug)]
pub(crate) struct Step {
    pub op: String,
    pub path: String,
    pub args: HashMap<String, Expr>,
    pub outputs: Vec<(String, String)>,
    pub yes: Vec<Step>,
    pub no: Vec<Step>,
    pub delay: u64,
    pub regex: std::sync::OnceLock<fancy_regex::Regex>,
}

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object()?
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}
fn string(v: &Value, key: &str) -> String {
    field(v, key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}
fn flag(v: &Value, key: &str) -> bool {
    field(v, key).is_some_and(|x| x == true || x == "true" || x == 1)
}
fn array<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    match field(v, key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(list)) => Ok(list),
        _ => Err(Error::invalid(format!("{key} 必须是数组"))),
    }
}
fn parse(s: &str) -> Result<Value> {
    serde_json::from_str(s.trim_start_matches('\u{feff}'))
        .map_err(|e| Error::invalid(format!("JSON 格式错误 · {e}")))
}
fn expand(v: &Value) -> Result<Value> {
    if let Some(s) = v.as_str() {
        parse(s)
    } else {
        Ok(v.clone())
    }
}
fn table<'a>(v: &'a Value, kind: &str) -> Result<Option<&'a Values>> {
    let raw = field(v, &format!("{kind}Params")).or_else(|| field(v, &format!("{kind}s")));
    match raw {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(m)) => Ok(Some(m)),
        _ => Err(Error::invalid(format!("{kind} 参数必须是对象"))),
    }
}

impl Program {
    /// 将已校验的普通动作加入调用表。常量永远不会再按表达式或变量绑定解析。
    pub fn literal_step(name: &str, op: &str, params: Values) -> Result<Self> {
        if !matches!(
            op,
            "sendkeys" | "outputtext" | "openurl" | "keyinput" | "run" | "shelloperation"
        ) {
            return Err(Error::invalid("不支持的普通动作"));
        }
        Self::literal(name, vec![(op, params)])
    }

    /// 普通多步输入只允许键盘、文字及等待。不能嵌入程序启动、脚本或调用其他动作。
    pub fn literal_inputs(name: &str, inputs: Vec<(&str, Values)>) -> Result<Self> {
        if inputs.is_empty()
            || inputs.len() > 1024
            || inputs
                .iter()
                .any(|(op, _)| !matches!(*op, "keyinput" | "outputtext" | "delay"))
        {
            return Err(Error::invalid("不支持的多步输入"));
        }
        Self::literal(name, inputs)
    }

    fn literal(name: &str, inputs: Vec<(&str, Values)>) -> Result<Self> {
        let mut steps = Vec::with_capacity(inputs.len());
        for (index, (op, params)) in inputs.into_iter().enumerate() {
            let mut step = build_step(&Value::Null, op, &(index + 1).to_string(), 0)?;
            step.args = params
                .into_iter()
                .map(|(key, value)| (key.to_ascii_lowercase(), Expr::Const(value)))
                .collect();
            steps.push(step);
        }
        Ok(Self {
            id: String::new(),
            name: name.to_owned(),
            single: false,
            root: Scope {
                id: String::new(),
                name: name.to_owned(),
                vars: HashMap::new(),
                steps,
                subs: vec![],
            },
        })
    }
    pub fn compile(json: &str) -> Result<Self> {
        let raw = parse(json)?;
        let root = if let Some(v) = field(&raw, "itemData") {
            expand(v)?
        } else {
            raw
        };
        let ty = string(&root, "operationType").to_ascii_lowercase();
        if !matches!(ty.as_str(), "" | "xaction" | "xsubprogram") {
            return Err(Error::invalid(format!("不支持的动作类型 {ty}")));
        }
        let payload = field(&root, "operationPayload").map(expand).transpose()?;
        let mut data = payload.as_ref().unwrap_or(&root);
        let legacy;
        if field(data, "steps").is_none()
            && let Some(v) = field(data, "data")
        {
            legacy = expand(v)?;
            data = &legacy;
        }
        let mut scope = compile_scope(data, 0)?;
        if scope.id.is_empty() {
            scope.id = string(&root, "id");
        }
        if scope.name.is_empty() {
            scope.name = field(&root, "presentation")
                .map(|v| string(v, "title"))
                .unwrap_or_default();
        }
        if scope.name.is_empty() {
            scope.name = "main".into();
        }
        Ok(Self {
            id: scope.id.clone(),
            name: scope.name.clone(),
            single: flag(data, "limitSingleInstance"),
            root: scope,
        })
    }

    pub fn modules() -> &'static [&'static str] {
        MODULES
    }
}

fn compile_scope(v: &Value, depth: usize) -> Result<Scope> {
    if depth > 20 || flag(v, "isProtected") {
        return Err(Error::invalid("子程序受保护或嵌套过深"));
    }
    if !field(v, "steps").is_some_and(Value::is_array) {
        return Err(Error::invalid("缺少 steps 数组"));
    }
    let name = string(v, "name");
    let id = string(v, "id");
    let mut vars = HashMap::new();
    for def in array(v, "variables")? {
        let key = string(
            def,
            if field(def, "key").is_some() {
                "key"
            } else {
                "name"
            },
        );
        if key.is_empty() || vars.contains_key(&key) {
            return Err(Error::invalid(format!("变量名为空或重复 {key}")));
        }
        let kind = field(def, "type")
            .or_else(|| field(def, "varType"))
            .map(text)
            .unwrap_or_else(|| "0".into())
            .to_ascii_lowercase();
        let initial = convert(
            &kind,
            field(def, "defaultValue")
                .or_else(|| field(def, "default"))
                .cloned()
                .unwrap_or_default(),
        )
        .map_err(|e| Error::invalid(format!("变量 {key} · {e}")))?;
        vars.insert(
            key,
            Variable {
                kind,
                initial,
                input: flag(def, "isInput"),
                output: flag(def, "isOutput"),
                save: flag(def, "saveState"),
            },
        );
    }
    let subs = array(v, "subPrograms")?
        .iter()
        .map(|s| compile_scope(s, depth + 1))
        .collect::<Result<_>>()?;
    let steps = compile_block(array(v, "steps")?, "", 0).map_err(|mut e| {
        e.scope = name.clone();
        e
    })?;
    Ok(Scope {
        id,
        name,
        vars,
        steps,
        subs,
    })
}

fn compile_block(steps: &[Value], prefix: &str, depth: usize) -> Result<Vec<Step>> {
    if depth > 32 || steps.len() > 2400 {
        return Err(Error::invalid("步骤嵌套过深或数量过多"));
    }
    let mut compiled = vec![];
    for (i, step) in steps.iter().enumerate() {
        if flag(step, "disabled") || field(step, "enabled") == Some(&Value::Bool(false)) {
            continue;
        }
        let path = format!("{prefix}{}", i + 1);
        let key = string(
            step,
            if field(step, "stepRunnerKey").is_some() {
                "stepRunnerKey"
            } else {
                "key"
            },
        )
        .to_ascii_lowercase();
        let op = match key.strip_prefix("sys:").unwrap_or(&key) {
            "if-only" => "simpleif",
            "loop" => "each",
            other => other,
        };
        if !MODULES.contains(&op) {
            return Err(
                Error::new("UNSUPPORTED_STEP", format!("未接入步骤 {key}")).at("", &path, &key)
            );
        }
        let built = build_step(step, op, &path, depth)
            .map_err(|e| e.at("", &path, &format!("sys:{op}")))?;
        compiled.push(built);
    }
    Ok(compiled)
}

fn build_step(step: &Value, op: &str, path: &str, depth: usize) -> Result<Step> {
    let mut args = HashMap::new();
    for (name, b) in table(step, "input")?.into_iter().flatten() {
        let lower = name.trim().to_lowercase();
        let (key, expr) = if let Some(key) = lower.strip_suffix(".var") {
            (key.to_owned(), Expr::Var(text(b)))
        } else {
            let var = string(b, "varKey");
            let expr = if !var.is_empty() {
                Expr::Var(var)
            } else {
                Expr::binding(field(b, "value").unwrap_or(b))?
            };
            (lower, expr)
        };
        if args.insert(key.clone(), expr).is_some() {
            return Err(Error::invalid(format!("重复输入 {key}")));
        }
    }
    if op == "subprogram"
        && let Some(sub) = field(step, "subProgram")
    {
        args.entry("subprogram".into())
            .or_insert(Expr::Const(sub.clone()));
    }
    if op == "compute"
        && let Some(Expr::Const(Value::String(s))) = args.get("expression")
    {
        let expr = Expr::parse(s)?;
        args.insert("expression".into(), expr);
    }
    let mut outputs = vec![];
    for (key, value) in table(step, "output")?.into_iter().flatten() {
        let dest = match value {
            Value::String(s) => s.clone(),
            Value::Null => continue,
            Value::Object(_) => string(value, "varKey"),
            _ => return Err(Error::invalid("输出目标必须是变量名")),
        };
        if !dest.is_empty() {
            let lower = key.trim().to_lowercase();
            let key = lower.strip_suffix(".var").unwrap_or(&lower);
            if outputs.iter().any(|(k, _)| k == key) {
                return Err(Error::invalid(format!("重复输出 {key}")));
            }
            outputs.push((key.to_owned(), dest));
        }
    }
    let delay = field(step, "delayMs")
        .filter(|v| !v.is_null())
        .map(int)
        .transpose()?
        .unwrap_or(0);
    if delay < 0 {
        return Err(Error::invalid("延迟不能为负数"));
    }
    let yes = compile_block(array(step, "ifSteps")?, &format!("{path}."), depth + 1)?;
    let no = compile_block(
        array(step, "elseSteps")?,
        &format!("{path}·否则."),
        depth + 1,
    )?;
    Ok(Step {
        op: op.into(),
        path: path.into(),
        args,
        outputs,
        yes,
        no,
        delay: delay as u64,
        regex: Default::default(),
    })
}
