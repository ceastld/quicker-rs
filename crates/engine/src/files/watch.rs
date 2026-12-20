use super::*;
use operations::{matcher, walk};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant, SystemTime},
};

#[derive(PartialEq)]
struct State {
    id: u64,
    modified: Option<SystemTime>,
    len: u64,
}

fn snapshot(
    root: &Path,
    raw: &str,
    recursive: bool,
    pattern: &regex::Regex,
    timeout: Duration,
) -> Result<BTreeMap<PathBuf, State>> {
    let ws = Workspace::new(root)?;
    let dir = ws.resolve(raw)?;
    let mut states = BTreeMap::new();
    for (path, meta) in walk(&ws, &dir, recursive, false, Some(timeout))? {
        if path
            .file_name()
            .is_some_and(|name| pattern.is_match(&name.to_string_lossy()))
        {
            let state = State {
                id: identity(&path, &meta)?,
                modified: meta.modified().ok(),
                len: meta.len(),
            };
            states.insert(path, state);
        }
    }
    Ok(states)
}

pub(super) fn wait(root: &Path, p: &Params) -> Result<Values> {
    if p.s("operation", "wait") != "wait" || !p.s("notifyfilter", "").is_empty() {
        return Err(Error::step("仅支持默认通知筛选的一次性等待"));
    }
    let raw = p.s("path", "");
    let filter = p.s("filter", "*.*");
    let re = matcher(if filter == "*.*" { "*" } else { &filter })?;
    let recursive = p.b("includesubdirectories", true)?;
    let events = p.s("waitevents", "created").to_ascii_lowercase();
    let requested: HashSet<_> = events
        .split([',', ';', '|', ' '])
        .filter(|e| !e.is_empty())
        .collect();
    if requested.is_empty()
        || requested
            .iter()
            .any(|e| !matches!(*e, "created" | "changed" | "deleted" | "renamed" | "all"))
    {
        return Err(Error::step("未知文件监控事件"));
    }
    let wants = |event: &str| requested.contains(event) || requested.contains("all");
    let seconds = crate::value::number(&p.val("waitseconds")).or_else(|e| {
        if p.0.contains_key("waitseconds") {
            Err(e)
        } else {
            Ok(0.)
        }
    })?;
    if !(0.0..=30.).contains(&seconds) {
        return Err(Error::new("LIMIT", "文件监控最长等待 30 秒"));
    }
    let timeout = Duration::from_secs_f64(if seconds == 0. { 30. } else { seconds });
    let start = Instant::now();
    let mut before = snapshot(root, &raw, recursive, &re, timeout)?;
    while start.elapsed() < timeout {
        check_io()?;
        let sleep = Duration::from_millis(50).min(timeout.saturating_sub(start.elapsed()));
        std::thread::sleep(CONTROL.with_borrow(|c| c.as_ref().map_or(sleep, |r| r.cap(sleep))));
        check_io()?;
        let after = snapshot(
            root,
            &raw,
            recursive,
            &re,
            timeout.saturating_sub(start.elapsed()),
        )?;
        let removed: HashMap<_, _> = before
            .iter()
            .filter(|(path, _)| !after.contains_key(*path))
            .map(|(path, state)| (state.id, path))
            .collect();
        let mut moved = HashSet::new();
        for (path, state) in &after {
            let (kind, old) = match before.get(path) {
                Some(s) if s == state => continue,
                Some(_) => ("Changed", None),
                None => match removed.get(&state.id) {
                    Some(old) if state.id != 0 => {
                        moved.insert(*old);
                        ("Renamed", Some(*old))
                    }
                    _ => ("Created", None),
                },
            };
            if wants(&kind.to_ascii_lowercase()) {
                return Ok(object(
                    json!({"changedType":kind,"fullPath":path,"oldFullPath":old.map_or_else(PathBuf::new,Clone::clone)}),
                ));
            }
        }
        if wants("deleted")
            && let Some(path) = before
                .keys()
                .find(|path| !after.contains_key(*path) && !moved.contains(*path))
        {
            return Ok(object(
                json!({"changedType":"Deleted","fullPath":path,"oldFullPath":""}),
            ));
        }
        before = after;
    }
    Err(Error::new("TIMEOUT", "等待文件变更超时"))
}
