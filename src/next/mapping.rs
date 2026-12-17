use super::{Document, Snapshot};
use crate::config::{Action, Kind};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub struct Remote {
    pub key: String,
    pub name: String,
    pub operation: String,
    pub action: Option<Action>,
    pub context: String,
}

pub struct Library {
    pub actions: Vec<Remote>,
    scenes: HashMap<String, Vec<usize>>,
}

impl Library {
    pub fn compile(snapshot: &Snapshot) -> Self {
        let docs: HashMap<_, _> = snapshot
            .items
            .iter()
            .map(|d| ((d.meta.kind, d.meta.id.to_ascii_lowercase()), d))
            .collect();
        let mut actions = Vec::new();
        let mut indices = HashMap::new();
        for doc in snapshot.items.iter().filter(|d| d.meta.kind == 1) {
            let id = doc.meta.id.to_ascii_lowercase();
            let key = format!("{}:{id}", snapshot.scope);
            let name = if doc.meta.title.trim().is_empty() {
                id.clone()
            } else {
                doc.meta.title.clone()
            };
            let mut operation = String::new();
            let action = translate(doc, &docs, &mut operation, 0).and_then(|(kind, value)| {
                let a = Action {
                    name: name.clone(),
                    kind,
                    value,
                    app: String::new(),
                    alias: String::new(),
                };
                a.validate().ok().map(|_| a)
            });
            indices.insert(id, actions.len());
            actions.push(Remote {
                key,
                name,
                action,
                operation,
                context: String::new(),
            });
        }
        let mut scenes = HashMap::new();
        for scene in &snapshot.scenes {
            let exe = scene.exe.to_ascii_lowercase();
            let mut ordered = Vec::new();
            let mut entries: Vec<_> = scene.entries.iter().collect();
            entries.sort_by_key(|e| !e.is_pinned);
            for e in entries {
                if let Some(&i) = indices.get(&e.action_id.to_ascii_lowercase()) {
                    ordered.push(i);
                    let group = scene
                        .groups
                        .iter()
                        .find(|g| Some(&g.id) == e.group_id.as_ref());
                    let context = &mut actions[i].context;
                    if !context.is_empty() {
                        context.push_str(" / ");
                    }
                    context.push_str(&scene.name);
                    if let Some(g) = group {
                        context.push_str(" · ");
                        context.push_str(&g.name);
                    }
                }
            }
            scenes.insert(exe, ordered);
        }
        Self { actions, scenes }
    }

    pub fn current(&self, app: &str) -> Vec<usize> {
        let name = app.to_ascii_lowercase();
        let mut seen = HashSet::new();
        let mut positions = Vec::new();
        for key in [
            name.as_str(),
            name.trim_end_matches(".exe"),
            "_global",
            "global",
            "common",
        ] {
            if let Some(ids) = self.scenes.get(key) {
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

fn sendkeys(raw: &str) -> Option<String> {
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

// 仅在能完整表达整个流程时转换。动态绑定、多步骤或受保护内容留给用户绑定。
fn literal_step(flow: &Value, docs: &Documents, depth: u8) -> Option<(Kind, String)> {
    if depth > 12 || enabled(flow, "isProtected") {
        return None;
    }
    let mut steps = field(flow, "steps")?
        .as_array()?
        .iter()
        .filter(|s| !enabled(s, "disabled"));
    let step = steps.next()?;
    if steps.next().is_some()
        || field(step, "delayMs").is_some_and(|v| v != 0)
        || ["ifSteps", "elseSteps", "steps"].iter().any(|k| {
            field(step, k)
                .and_then(Value::as_array)
                .is_some_and(|v| !v.is_empty())
        })
    {
        return None;
    }
    let params = field(step, "inputParams")?;
    if params
        .as_object()?
        .values()
        .any(|p| field(p, "varKey").is_some_and(|v| !v.is_null() && v != ""))
    {
        return None;
    }
    let arg = |key: &str| -> Option<&str> {
        let s = string(field(params, key)?, &["value"])?;
        (!s.starts_with('$') && !s.contains("{{")).then_some(s)
    };
    let default = |key: &str, valid: &[&str]| {
        field(params, key).is_none() || arg(key).is_some_and(|s| valid.contains(&s))
    };
    match string(step, &["stepRunnerKey"])?
        .to_ascii_lowercase()
        .as_str()
    {
        "sys:openurl" if default("browser", &["", "default"]) => {
            let url = arg("url")?;
            web_url(url)
        }
        "sys:sendkeys" => Some((Kind::Keys, sendkeys(arg("keys")?)?)),
        "sys:outputtext"
            if default("method", &["", "input", "paste"])
                && default("appendReturn", &["", "false", "0"]) =>
        {
            Some((Kind::Text, arg("content")?.to_owned()))
        }
        "sys:subprogram" if params.as_object()?.len() == 1 => {
            let id = arg("subProgram")?.strip_prefix("%%")?.to_ascii_lowercase();
            let program = docs.get(&(2, id))?;
            let data = serde_json::from_str(&program.content).ok()?;
            literal_step(&data, docs, depth + 1)
        }
        _ => None,
    }
}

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

fn translate(
    doc: &Document,
    docs: &Documents,
    operation: &mut String,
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
        "xaction" => literal_step(p, docs, depth),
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
            translate(docs.get(&(1, id))?, docs, operation, depth + 1)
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
