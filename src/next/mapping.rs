use super::{Document, Snapshot};
use crate::bridge::Section;
use crate::config::{Action, Kind};
use quicker_engine::{Engine, Program};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub struct Remote {
    pub key: String,
    pub name: String,
    pub operation: String,
    pub action: Option<Action>,
    pub flow: Option<String>,
    pub context: String,
}

pub struct Library {
    pub actions: Vec<Remote>,
    pub engine: Arc<Engine>,
    scenes: HashMap<String, Vec<usize>>,
    sections: HashMap<String, Vec<Section>>,
}

impl Library {
    pub fn compile(snapshot: &Snapshot) -> Self {
        Self::with_profile(snapshot, None)
    }
    pub(super) fn with_profile(snapshot: &Snapshot, profile: Option<&std::path::Path>) -> Self {
        let docs: HashMap<_, _> = snapshot
            .items
            .iter()
            .map(|d| ((d.meta.kind, d.meta.id.to_ascii_lowercase()), d))
            .collect();
        let mut actions = Vec::new();
        let mut indices = HashMap::new();
        let mut engine = Engine::new();
        engine.set_state_store(match profile {
            Some(dir) => crate::state_store::next_in(dir, &snapshot.scope),
            None => crate::state_store::next(&snapshot.scope),
        });
        let mut compiled = HashMap::new();
        let mut ordinary = HashMap::new();
        for doc in &snapshot.items {
            let id = doc.meta.id.to_ascii_lowercase();
            if doc.meta.kind == 2 {
                if let Ok(p) = Program::compile(&doc.content) {
                    let _ = engine.register_library(&id, p);
                }
            } else if doc.meta.kind == 1 {
                // 在预检组合动作前完成整批注册。引用的普通动作可能排在调用者后面。
                let mut operation = String::new();
                let mut linked = None;
                let mapped = translate(doc, &docs, &mut operation, &mut linked, 0);
                let converted = mapped.as_ref().and_then(|(kind, value)| {
                    let a = Action {
                        uid: String::new(),
                        name: if doc.meta.title.is_empty() {
                            id.clone()
                        } else {
                            doc.meta.title.clone()
                        },
                        kind: *kind,
                        value: value.clone(),
                        app: String::new(),
                        alias: String::new(),
                    };
                    a.validate().ok()?;
                    basic_program(&a)
                });
                let input = operation.to_ascii_lowercase().starts_with("input.");
                let extended = if mapped.is_none() && input {
                    sequence(doc, &operation)
                } else {
                    None
                };
                if extended.is_some() {
                    linked = Some(id.clone())
                }
                let status = if let Some(p) = converted.or(extended) {
                    engine.register(&id, p)
                } else if input {
                    // 普通输入失败时不能回退到组合动作解析器，避免误执行夹带的 itemData。
                    Err(quicker_engine::Error::new(
                        "INVALID_INPUT",
                        "不支持的普通输入动作",
                    ))
                } else {
                    Program::compile(&doc.content).and_then(|p| engine.register(&id, p))
                };
                ordinary.insert(id.clone(), (mapped, operation, linked));
                compiled.insert(id, status);
            }
        }
        for doc in snapshot.items.iter().filter(|d| d.meta.kind == 1) {
            let id = doc.meta.id.to_ascii_lowercase();
            let key = format!("{}:{id}", snapshot.scope);
            let name = if doc.meta.title.trim().is_empty() {
                id.clone()
            } else {
                doc.meta.title.clone()
            };
            let (mapped, mut operation, linked) = ordinary.remove(&id).unwrap_or_default();
            let action = mapped.and_then(|(kind, value)| {
                let a = Action {
                    uid: String::new(),
                    name: name.clone(),
                    kind,
                    value,
                    app: String::new(),
                    alias: String::new(),
                };
                a.validate().ok().map(|_| a)
            });
            indices.insert(id, actions.len());
            let mut flow = None;
            if let Some(key) = linked.or_else(|| {
                operation
                    .is_empty()
                    .then(|| doc.meta.id.to_ascii_lowercase())
            }) && let Some(status) = compiled.get(&key).cloned()
            {
                match status.and_then(|_| engine.check(&key, true)) {
                    Ok(()) => {
                        flow = Some(key);
                        operation = "组合动作".into();
                    }
                    Err(e) => operation = e.to_string(),
                }
            }
            actions.push(Remote {
                key,
                name,
                action,
                flow,
                operation,
                context: String::new(),
            });
        }
        let mut scenes = HashMap::new();
        let mut sections = HashMap::new();
        for scene in &snapshot.scenes {
            let exe = scene.exe.to_ascii_lowercase();
            // Next 按组定义的顺序显示，每组内部置顶在前，未分组的项在最后。
            let groups: HashMap<_, _> = scene
                .groups
                .iter()
                .enumerate()
                .map(|(i, g)| (g.id.as_str(), i))
                .collect();
            let mut pages: Vec<_> = scene
                .groups
                .iter()
                .map(|g| {
                    let color = g
                        .marker_color
                        .strip_prefix('#')
                        .filter(|s| s.len() == 6)
                        .and_then(|s| u32::from_str_radix(s, 16).ok());
                    Section {
                        id: format!("next:{}:{exe}:{}", snapshot.scope, g.id),
                        name: g.name.clone(),
                        color,
                        keys: vec![],
                    }
                })
                .collect();
            pages.push(Section {
                id: format!("next:{}:{exe}:", snapshot.scope),
                name: if scene.groups.is_empty() {
                    scene.name.clone()
                } else {
                    format!("{} · 其他", scene.name)
                },
                color: None,
                keys: vec![],
            });
            let mut ordered = Vec::new();
            let mut entries: Vec<_> = scene.entries.iter().collect();
            entries.sort_by_key(|e| !e.is_pinned);
            for e in entries {
                if let Some(&i) = indices.get(&e.action_id.to_ascii_lowercase()) {
                    ordered.push(i);
                    let slot = e
                        .group_id
                        .as_deref()
                        .and_then(|id| groups.get(id))
                        .copied()
                        .unwrap_or(scene.groups.len());
                    pages[slot].keys.push(format!("next:{}", actions[i].key));
                    let group = scene.groups.get(slot);
                    let context = &mut actions[i].context;
                    if !context.is_empty() {
                        context.push_str(" / ");
                    }
                    context.push_str(if scene.name.is_empty() {
                        &exe
                    } else {
                        &scene.name
                    });
                    if let Some(g) = group {
                        context.push_str(" · ");
                        context.push_str(&g.name);
                    }
                }
            }
            pages.retain(|p| !p.keys.is_empty());
            sections.insert(exe.clone(), pages);
            scenes.insert(exe, ordered);
        }
        Self {
            actions,
            scenes,
            sections,
            engine: Arc::new(engine),
        }
    }

    fn scene_names(&self, app: &str) -> Vec<String> {
        let name = app.to_ascii_lowercase();
        let mut names = Vec::new();
        for key in [
            name.as_str(),
            name.trim_end_matches(".exe"),
            "_global",
            "global",
            "common",
        ] {
            if !key.is_empty() && self.scenes.contains_key(key) && !names.iter().any(|s| s == key) {
                names.push(key.to_owned());
            }
        }
        names
    }
    pub fn sections(&self, app: &str) -> Vec<Section> {
        self.scene_names(app)
            .iter()
            .flat_map(|key| self.sections[key].iter().cloned())
            .collect()
    }
    pub fn current(&self, app: &str) -> Vec<usize> {
        let mut seen = HashSet::new();
        let mut positions = Vec::new();
        for key in self.scene_names(app) {
            if let Some(ids) = self.scenes.get(&key) {
                positions.extend(ids.iter().copied().filter(|&i| seen.insert(i)));
            }
        }
        positions
    }
}

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}
fn string<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| field(v, k)?.as_str())
}
fn enabled(v: &Value, key: &str) -> bool {
    field(v, key).is_some_and(|f| f == true || f == 1 || f == "1" || f == "true")
}

fn hotkey(raw: &str) -> Option<String> {
    let (modifiers, key) = raw.split_once('|')?;
    let mask = modifiers.trim().parse::<u32>().ok()?;
    if mask > 15 {
        return None;
    }
    let mut result = String::new();
    for (bit, label) in [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+"), (8, "Win+")] {
        if mask & bit != 0 {
            result.push_str(label);
        }
    }
    let vk = key.trim().parse::<u8>().ok()?;
    let last = match vk {
        b'0'..=b'9' | b'A'..=b'Z' => char::from(vk).to_string(),
        112..=135 => format!("F{}", vk - 111),
        _ => match vk {
            8 => "Backspace",
            9 => "Tab",
            13 => "Enter",
            27 => "Esc",
            32 => "Space",
            33 => "PageUp",
            34 => "PageDown",
            35 => "End",
            36 => "Home",
            37 => "Left",
            38 => "Up",
            39 => "Right",
            40 => "Down",
            45 => "Insert",
            46 => "Delete",
            187 => "=",
            189 => "-",
            _ => return None,
        }
        .to_owned(),
    };
    result.push_str(&last);
    Some(result)
}

pub(crate) fn sendkeys(raw: &str) -> Option<String> {
    let mut result = String::new();
    let mut tail = raw;
    while let Some(c) = tail.chars().next() {
        result.push_str(match c {
            '^' => "Ctrl+",
            '%' => "Alt+",
            '+' => "Shift+",
            _ => break,
        });
        tail = &tail[1..];
    }
    let key = if tail.len() == 1 && tail.as_bytes()[0].is_ascii_alphanumeric() {
        tail
    } else {
        tail.strip_prefix('{')?.strip_suffix('}')?
    };
    if key.contains('+') {
        return None;
    }
    result.push_str(key);
    Some(result)
}

type Documents<'a> = HashMap<(u8, String), &'a Document>;

fn web_url(url: &str) -> Option<(Kind, String)> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://"))
        || url.contains(char::is_whitespace)
        || url.contains(['{', '}'])
        || reqwest::Url::parse(url).is_err()
    {
        return None;
    }
    Some((Kind::Open, url.to_owned()))
}

fn basic_program(a: &Action) -> Option<Program> {
    let (op, params) = match a.kind {
        Kind::Text => (
            "outputtext",
            vec![("content", a.value.as_str()), ("method", "input")],
        ),
        Kind::Keys => ("keyinput", vec![("keys", a.value.as_str())]),
        Kind::Open if web_url(&a.value).is_some() => ("openurl", vec![("url", a.value.as_str())]),
        Kind::Open if a.value.to_ascii_lowercase().ends_with(".exe") => {
            ("run", vec![("path", a.value.as_str())])
        }
        Kind::Open => (
            "shelloperation",
            vec![
                ("operation", "execverb"),
                ("verb", "open"),
                ("pathorext", a.value.as_str()),
            ],
        ),
        Kind::Flow => return None,
    };
    Program::literal_step(
        &a.name,
        op,
        params
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
    )
    .ok()
}
type InputStep = (&'static str, quicker_engine::Values);

fn one(op: &'static str, key: &str, value: impl Into<Value>) -> InputStep {
    (
        op,
        quicker_engine::Values::from_iter([(key.into(), value.into())]),
    )
}

fn integer(p: &Value, names: &[&str], default: i32) -> Option<i32> {
    match names.iter().find_map(|k| field(p, k)) {
        Some(Value::String(v)) => v.trim().parse().ok(),
        Some(v) => i32::try_from(v.as_i64()?).ok(),
        None => Some(default),
    }
}

fn switch(p: &Value, name: &str, default: bool) -> Option<bool> {
    match field(p, name) {
        None => Some(default),
        Some(v) if v == true || v == 1 || v == "true" || v == "1" => Some(true),
        Some(v) if v == false || v == 0 || v == "false" || v == "0" => Some(false),
        _ => None,
    }
}

fn payload(root: &Value, op: &str) -> Option<Value> {
    let p = field(root, "operationPayload")?;
    let p = match p.as_str() {
        Some(raw) => serde_json::from_str(raw).ok()?,
        None => p.clone(),
    };
    if let Some(kind) = field(&p, "payloadType")
        && !kind.as_str()?.eq_ignore_ascii_case(op)
    {
        return None;
    }
    p.is_object().then_some(p)
}

fn keyboard(p: &Value) -> Option<InputStep> {
    let keys = field(p, "keys")?.as_array()?;
    let mods = match field(p, "ctrlKeys") {
        Some(v) => v.as_array()?.as_slice(),
        None => &[],
    };
    if !(1..=64).contains(&keys.len()) || mods.len() > 8 {
        return None;
    }
    let mut seen = HashSet::new();
    for m in mods {
        let vk = m.as_u64()?;
        if !matches!(vk, 16..=18 | 91 | 92 | 160..=165) || !seen.insert(vk) {
            return None;
        }
    }
    for key in keys {
        let vk = key.as_u64()?;
        if !(8..=254).contains(&vk) || seen.contains(&vk) {
            return None;
        }
    }
    let repeat = integer(p, &["repeat"], 1)?;
    let interval = integer(p, &["interval"], 1)?;
    let hold = integer(p, &["holdMs"], -1)?;
    if !(1..=1000).contains(&repeat) || interval < 0 || hold < -1 {
        return None;
    }
    let data = serde_json::json!({"CtrlKeys":mods, "Keys":keys});
    Some((
        "keyinput",
        quicker_engine::Values::from_iter([
            ("keys".into(), data),
            ("repeat".into(), repeat.into()),
            ("interval".into(), interval.into()),
            ("holdms".into(), hold.into()),
        ]),
    ))
}

fn input_step(op: &str, p: &Value, steps: &mut Vec<InputStep>) -> Option<()> {
    match op {
        "input.keyinput" => steps.push(keyboard(p)?),
        "input.waittime" => {
            let ms = integer(p, &["delayMs", "ms", "data"], -1)?;
            if ms < 0 {
                return None;
            }
            steps.push(one("delay", "delayms", ms));
        }
        "input.hotkey" | "input.sendkeys" => {
            // 序列中只接受可以完整预检的单个组合键，不拼接输入脚本。
            let keys = if op == "input.hotkey" {
                hotkey(string(p, &["data", "hotkey"])?)?
            } else {
                sendkeys(string(p, &["data", "keys"])?)?
            };
            crate::keys::parse(&keys).ok()?;
            steps.push(one("keyinput", "keys", keys));
        }
        "input.sendtext" => {
            let content = string(p, &["content", "text", "data"])?;
            if content.is_empty() || content.contains('\0') || content.encode_utf16().count() > 4096
            {
                return None;
            }
            let lower = content.to_ascii_lowercase();
            if lower.starts_with("file:")
                || lower.contains("{selection}")
                || lower.contains("{cliptext}")
                || lower.contains("{0")
            {
                return None;
            }
            let method = match field(p, "method") {
                None => "paste",
                Some(v) if v.as_str()?.eq_ignore_ascii_case("input") => "input",
                Some(v) if v.as_str()?.eq_ignore_ascii_case("paste") => "paste",
                _ => return None,
            };
            steps.push((
                "outputtext",
                quicker_engine::Values::from_iter([
                    ("content".into(), content.into()),
                    ("method".into(), method.into()),
                ]),
            ));
            if switch(p, "appendReturn", false)? {
                steps.push(one("keyinput", "keys", "Enter"));
            }
        }
        _ => return None,
    }
    Some(())
}

fn sequence(doc: &Document, operation: &str) -> Option<Program> {
    let root: Value = serde_json::from_str(&doc.content).ok()?;
    let op = operation.to_ascii_lowercase();
    let body = payload(&root, &op)?;
    let mut steps = Vec::new();
    match op.as_str() {
        "input.sendkeys" => {
            let keys = string(&body, &["data", "keys"])?;
            if keys.is_empty() || keys.len() > 32768 || keys.contains(['\r', '\n', '\0']) {
                return None;
            }
            return Program::literal_step(
                &doc.meta.title,
                "sendkeys",
                quicker_engine::Values::from_iter([("keys".into(), keys.into())]),
            )
            .ok();
        }
        "input.multistep" => {
            let items = field(&body, "steps")?.as_array()?;
            let base = integer(&body, &["baseDelay"], 0)?;
            if base < 0 || items.len() > 256 {
                return None;
            }
            for item in items {
                if !switch(item, "enabled", true)? || switch(item, "disabled", false)? {
                    continue;
                }
                let kind = field(item, "operationType")?.as_str()?.to_ascii_lowercase();
                let data = payload(item, &kind)?;
                let after = integer(item, &["delayMs"], 0)?;
                if after < 0 {
                    return None;
                }
                if !steps.is_empty() && base > 0 {
                    steps.push(one("delay", "delayms", base));
                }
                input_step(&kind, &data, &mut steps)?;
                if after > 0 {
                    steps.push(one("delay", "delayms", after));
                }
            }
        }
        "input.keyinput" | "input.waittime" => input_step(&op, &body, &mut steps)?,
        _ => return None,
    }
    Program::literal_inputs(&doc.meta.title, steps).ok()
}
fn translate(
    doc: &Document,
    docs: &Documents,
    operation: &mut String,
    linked: &mut Option<String>,
    depth: u8,
) -> Option<(Kind, String)> {
    if depth > 12 {
        return None;
    }
    let root: Value = serde_json::from_str(&doc.content).ok()?;
    let op = string(&root, &["operationType"])?;
    if depth == 0 {
        operation.push_str(op);
    }
    let payload = field(&root, "operationPayload")?;
    let expanded;
    let p = if let Some(raw) = payload.as_str() {
        expanded = serde_json::from_str(raw).ok()?;
        &expanded
    } else {
        payload
    };
    match op.to_ascii_lowercase().as_str() {
        "xaction" => {
            *linked = Some(doc.meta.id.to_ascii_lowercase());
            None
        }
        "input.keyinput" | "input.waittime" | "input.multistep" if depth > 0 => {
            *linked = Some(doc.meta.id.to_ascii_lowercase());
            None
        }
        "input.sendtext" => {
            let mut value = string(p, &["content", "text", "data"])?.to_owned();
            if enabled(p, "appendReturn") {
                value.push('\n');
            }
            Some((Kind::Text, value))
        }
        "input.hotkey" => Some((Kind::Keys, hotkey(string(p, &["data", "hotkey"])?)?)),
        "input.sendkeys" => Some((Kind::Keys, sendkeys(string(p, &["data", "keys"])?)?)),
        "basic.open.url" => {
            if !matches!(
                string(p, &["browser", "data2"]),
                None | Some("" | "default")
            ) {
                return None;
            }
            web_url(string(p, &["url", "data"])?)
        }
        "basic.run.program" | "basic.runoropen" | "basic.open.file" | "basic.open.folder" => {
            if [
                "arguments",
                "args",
                "data2",
                "workingDir",
                "workDir",
                "data3",
                "alternativePaths",
            ]
            .iter()
            .any(|k| string(p, &[k]).is_some_and(|s| !s.is_empty()))
                || ["runAsAdmin", "waitForExit", "activateWindowIfRunning"]
                    .iter()
                    .any(|k| enabled(p, k))
            {
                return None;
            }
            Some((
                Kind::Open,
                string(p, &["fileName", "path", "command", "data"])?.into(),
            ))
        }
        "quicker.linkaction" | "quicker.runaction"
            if string(p, &["actionParam"]).unwrap_or("").is_empty() =>
        {
            let id = string(p, &["actionId", "targetActionId", "data", "targetId"])?
                .to_ascii_lowercase();
            translate(docs.get(&(1, id))?, docs, operation, linked, depth + 1)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_key_formats() {
        assert_eq!(hotkey("6|83").as_deref(), Some("Ctrl+Shift+S"));
        assert_eq!(hotkey("8|68").as_deref(), Some("Win+D"));
        assert_eq!(sendkeys("^c").as_deref(), Some("Ctrl+c"));
        assert!(sendkeys("^abc").is_none());
        assert!(hotkey("64|112").is_none());
    }
}
