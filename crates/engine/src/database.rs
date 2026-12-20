//! SQLite 查询使用内存连接。已有文件只读加载，禁用跨库挂载与扩展。
use crate::{Error, Result, Value, Values, files, native::Control, runtime::Params, value::text};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{
    Connection, MAIN_DB,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::{Value as SqlValue, ValueRef},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
fn err(e: rusqlite::Error) -> Error {
    Error::step(format!("SQLite · {e}"))
}
fn val(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => n.into(),
        ValueRef::Real(n) => n.into(),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
        ValueRef::Blob(bytes) => STANDARD.encode(bytes).into(),
    }
}
fn bind(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        Value::Number(n) => n
            .as_i64()
            .map(SqlValue::Integer)
            .unwrap_or_else(|| SqlValue::Real(n.as_f64().unwrap_or_default())),
        _ => SqlValue::Text(text(v)),
    }
}
fn open(root: Option<&Path>, name: &str) -> Result<Connection> {
    let mut db = Connection::open_in_memory().map_err(err)?;
    if !matches!(name, "" | ":memory:") {
        let root = root.ok_or_else(|| Error::new("PERMISSION", "读取 SQLite 文件需要授权目录"))?;
        let bytes = files::read_bytes(root, name, 32 * 1024 * 1024)?;
        if !bytes.starts_with(b"SQLite format 3\0") {
            return Err(Error::step("不是 SQLite 3 文件"));
        }
        db.deserialize_read_exact(MAIN_DB, bytes.as_slice(), bytes.len(), true)
            .map_err(err)?;
    }
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 8 * 1024 * 1024)
        .map_err(err)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0).map_err(err)?;
    db.execute_batch(
        "PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF; PRAGMA max_page_count=8192;",
    )
    .map_err(err)?;
    db.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
        AuthAction::Attach { .. }
        | AuthAction::Detach { .. }
        | AuthAction::Pragma { .. }
        | AuthAction::CreateVtable { .. } => Authorization::Deny,
        AuthAction::Function { function_name }
            if function_name.eq_ignore_ascii_case("load_extension") =>
        {
            Authorization::Deny
        }
        _ => Authorization::Allow,
    }));
    Ok(db)
}
/// 统一解析桌面授权及实际连接使用的路径。空串代表本次动作的内存库。
pub fn file(inputs: &Values) -> String {
    let raw = inputs.get("connectionstring").map(text).unwrap_or_default();
    let raw = raw.trim();
    let name = raw
        .split(';')
        .find_map(|entry| {
            let (k, v) = entry.split_once('=')?;
            matches!(
                k.trim().to_ascii_lowercase().as_str(),
                "data source" | "datasource" | "filename"
            )
            .then(|| v.trim())
        })
        .unwrap_or(raw);
    if name.eq_ignore_ascii_case(":memory:") {
        String::new()
    } else {
        name.to_owned()
    }
}
fn timeout(p: &Params) -> Result<Duration> {
    let secs = if p.s("timeoutseconds", "").trim().is_empty() {
        0
    } else {
        p.i("timeoutseconds", 0)?
    };
    if secs < 0 {
        return Err(Error::step("超时秒数不能为负数"));
    }
    Ok(Duration::from_secs(if secs == 0 {
        5
    } else {
        secs.min(30) as u64
    }))
}
pub fn execute(
    p: &Params,
    root: Option<&Path>,
    memory: &mut Option<Connection>,
    control: &Control,
) -> Result<Values> {
    let kind = p.s("dbtype", "sqlite");
    if !kind.is_empty() && !kind.eq_ignore_ascii_case("sqlite") {
        return Err(Error::step("当前只支持 SQLite"));
    }
    let name = file(&p.0);
    let max = timeout(p)?;
    control.check()?;
    let disk;
    let db = if !name.is_empty() {
        disk = open(root, &name)?;
        &disk
    } else {
        if memory.is_none() {
            *memory = Some(open(None, ":memory:")?)
        }
        memory.as_ref().unwrap()
    };
    control.check()?;
    let start = Instant::now();
    let run = control.clone();
    db.progress_handler(1000, Some(move || run.stopped() || start.elapsed() >= max));
    let result = statement(p, db, !name.is_empty(), control);
    control.check()?;
    if start.elapsed() >= max {
        return Err(Error::step("SQLite 语句执行超时"));
    }
    result
}

fn statement(p: &Params, db: &Connection, disk: bool, control: &Control) -> Result<Values> {
    let sql = p.s("sql", "");
    let mut stmt = db.prepare(&sql).map_err(err)?;
    let params = crate::network::pairs(&p.val("sqlparam"), '=')?;
    for i in 1..=stmt.parameter_count() {
        let key = stmt
            .parameter_name(i)
            .unwrap_or("")
            .trim_start_matches(['@', ':', '$', '?']);
        let v = params
            .get(key)
            .or_else(|| params.get(&i.to_string()))
            .or_else(|| params.get(stmt.parameter_name(i).unwrap_or("")))
            .ok_or_else(|| Error::step(format!("缺少 SQL 参数 {key}")))?;
        stmt.raw_bind_parameter(i, bind(v)).map_err(err)?;
    }
    control.check()?;
    let mut result = Values::new();
    match p.s("operationtype", "Query").as_str() {
        "Execute" => {
            if disk {
                return Err(Error::new("PERMISSION", "文件数据库只允许查询"));
            }
            result.insert(
                "rowsAffected".into(),
                stmt.raw_execute().map_err(err)?.into(),
            );
        }
        "ExecuteScalar" | "Query" => {
            if !stmt.readonly() {
                return Err(Error::step("查询必须是只读语句"));
            }
            let columns: Vec<String> = stmt.column_names().into_iter().map(String::from).collect();
            let mut rows = stmt.raw_query();
            let mut records = Vec::new();
            let mut list = Vec::new();
            let mut bytes = 0;
            while let Some(row) = rows.next().map_err(err)? {
                control.check()?;
                let mut data = Values::new();
                for (i, name) in columns.iter().enumerate() {
                    let v = val(row.get_ref(i).map_err(err)?);
                    bytes += name.len() + crate::value::size(&v);
                    if bytes > 8 * 1024 * 1024 || records.len() >= 10000 {
                        return Err(Error::new("LIMIT", "查询结果过大"));
                    }
                    if i == 0 {
                        list.push(v.clone())
                    }
                    data.insert(name.clone(), v);
                }
                records.push(Value::Object(data));
                if p.s("operationtype", "Query") == "ExecuteScalar" {
                    break;
                }
            }
            result.insert("rowCount".into(), records.len().into());
            result.insert(
                "scalarResult".into(),
                list.first().cloned().unwrap_or_default(),
            );
            result.insert(
                "firstItem".into(),
                records.first().cloned().unwrap_or_default(),
            );
            result.insert("dataTableResult".into(), Value::Array(records.clone()));
            result.insert("listResult".into(), Value::Array(records));
        }
        _ => return Err(Error::step("未知数据库操作")),
    }
    Ok(result)
}
