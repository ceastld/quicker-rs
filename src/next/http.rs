use super::{Credentials, Document, Login, Meta, Scene, Snapshot, WEB, cache};
use reqwest::{
    Url,
    blocking::{Client, RequestBuilder, Response},
    header, redirect,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    items: Vec<Meta>,
    scenes_version: String,
    synced_at: String,
}
#[derive(Deserialize)]
struct Scenes {
    scenes: Vec<Scene>,
    skipped: usize,
}
#[derive(Deserialize)]
struct Body {
    content: String,
    truncated: bool,
}
#[derive(Deserialize)]
struct User {
    username: String,
}
#[derive(Deserialize)]
struct Profile {
    user: User,
}

pub fn validate_origin(raw: &str) -> Result<String, String> {
    let raw = raw.trim().trim_end_matches('/');
    if raw == WEB {
        return Ok(raw.to_owned());
    }
    let url = Url::parse(raw).map_err(|_| "请输入完整的 Quicker Next 服务地址")?;
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || url.origin().ascii_serialization() != raw
    {
        return Err("仅支持 http://127.0.0.1:端口 或 https://quicker.alinko.cc".into());
    }
    Ok(raw.into())
}

fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|_| "无法初始化 HTTPS 客户端".into())
}

fn request(req: RequestBuilder) -> Result<Response, String> {
    let res = req.send().map_err(|e| {
        if e.is_timeout() {
            "Next 请求超时"
        } else {
            "无法连接 Next，请检查工作台地址及服务状态"
        }
    })?;
    match res.status().as_u16() {
        200 => Ok(res),
        401 | 403 => Err("登录失败或会话失效，请输入新的临时令牌".into()),
        409 => Err("Next 版本已变化，请重新拉取".into()),
        code => Err(format!("Next 请求失败 · HTTP {code}")),
    }
}

fn decode<T: serde::de::DeserializeOwned>(res: Response) -> Result<T, String> {
    let mut bytes = Vec::new();
    res.take(32 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Next 响应中断")?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("Next 单次响应超过 32 MiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "Next 返回格式不匹配".into())
}

struct Api {
    client: Client,
    origin: String,
    auth: Credentials,
    scope: String,
}

impl Api {
    fn connect(login: &Login, old: Option<&Snapshot>) -> Result<Self, String> {
        let origin = validate_origin(&login.origin)?;
        let client = client()?;
        if login.token.trim().is_empty() {
            let prior = old
                .filter(|s| s.origin == origin)
                .ok_or("请输入临时登录令牌")?;
            let auth = prior.session.as_ref().ok_or("请输入临时登录令牌")?.clone();
            return Ok(Self {
                client,
                origin,
                auth,
                scope: prior.scope.clone(),
            });
        }
        let res = request(
            client
                .post(format!("{origin}/api/login"))
                .header(header::ORIGIN, &origin)
                .json(&json!({"token":login.token.trim(),"remember":login.remember})),
        )?;
        let cookie_name = if origin == WEB {
            "__Host-quicker_session="
        } else {
            "quicker_session="
        };
        let cookie = res
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|s| s.split(';').next())
            .find(|s| s.starts_with(cookie_name) && s.len() > cookie_name.len())
            .ok_or("Next 缺少会话 Cookie")?
            .to_owned();
        let tag = res
            .headers()
            .get("x-quicker-session")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
            .ok_or("Next 缺少会话标签")?
            .to_owned();
        let profile: Profile = decode(res)?;
        if profile.user.username.trim().is_empty() {
            return Err("Next 未返回可区分账号的用户名".into());
        }
        let scope = format!(
            "{:x}",
            Sha256::digest(format!("{}\0{}", origin, profile.user.username))
        );
        Ok(Self {
            client,
            origin,
            auth: Credentials { cookie, tag },
            scope,
        })
    }

    fn auth(&self, req: RequestBuilder) -> RequestBuilder {
        req.header(header::COOKIE, &self.auth.cookie)
            .header("X-Quicker-Session", &self.auth.tag)
    }

    fn post(&self, path: &str) -> RequestBuilder {
        self.auth(
            self.client
                .post(format!("{}{path}", self.origin))
                .header(header::ORIGIN, &self.origin)
                .json(&json!({})),
        )
    }

    fn logout(&self) {
        let _ = self
            .post("/api/logout")
            .timeout(Duration::from_secs(5))
            .send();
    }

    fn item(&self, m: &Meta) -> Result<String, String> {
        let req = self
            .client
            .get(format!("{}/api/item", self.origin))
            .query(&[
                ("key", m.key.as_str()),
                ("etag", m.etag.as_str()),
                ("view", "designer"),
            ]);
        let body: Body = decode(request(self.auth(req))?)?;
        if body.truncated || body.content.is_empty() {
            return Err("Next 正文缺失或被截断，已保留原缓存".into());
        }
        Ok(body.content)
    }

    fn fetch(
        &self,
        old: Option<&Snapshot>,
        progress: &(impl Fn(usize, usize) + Sync),
    ) -> Result<Snapshot, String> {
        let catalog: Catalog = decode(request(self.post("/api/catalog/refresh"))?)?;
        let scenes: Scenes = decode(request(
            self.auth(
                self.client
                    .get(format!("{}/api/scenes", self.origin))
                    .query(&[("version", &catalog.scenes_version)]),
            ),
        )?)?;
        let mut keys = HashSet::new();
        let mut items = vec![];
        for meta in catalog
            .items
            .into_iter()
            .filter(|m| matches!(m.kind, 1 | 2))
        {
            if meta.etag.is_empty()
                || meta.id.is_empty()
                || meta.key.is_empty()
                || !keys.insert(meta.key.clone())
            {
                return Err("Next 条目缺少版本或存在重复键".into());
            }
            items.push(Document {
                meta,
                content: String::new(),
            });
        }
        let previous: HashMap<_, _> = old
            .filter(|s| s.scope == self.scope)
            .into_iter()
            .flat_map(|s| &s.items)
            .map(|item| ((&item.meta.key, &item.meta.etag), item.content.as_str()))
            .collect();
        let total = items.len();
        progress(0, total);
        let done = AtomicUsize::new(0);
        let bytes = AtomicUsize::new(0);
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        // 不向上游发起无界并发。按原始顺序写回，同一账号仅下载新增或版本变化的正文。
        thread::scope(|scope| -> Result<(), String> {
            let mut workers = vec![];
            for batch in items.chunks_mut(total.div_ceil(4).max(1)) {
                workers.push(scope.spawn(|| -> Result<(), String> {
                    for doc in batch {
                        if cancelled.load(Ordering::Relaxed) {
                            break;
                        }
                        doc.content = match previous.get(&(&doc.meta.key, &doc.meta.etag)) {
                            Some(text) => (*text).to_owned(),
                            None => self
                                .item(&doc.meta)
                                .inspect_err(|_| cancelled.store(true, Ordering::Relaxed))?,
                        };
                        if bytes.fetch_add(doc.content.len(), Ordering::Relaxed) + doc.content.len()
                            > 128 * 1024 * 1024
                        {
                            cancelled.store(true, Ordering::Relaxed);
                            return Err("Next 正文合计超过 128 MiB".into());
                        }
                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                        if n == total || n.is_multiple_of(10) {
                            progress(n, total);
                        }
                    }
                    Ok(())
                }));
            }
            for worker in workers {
                worker.join().map_err(|_| "拉取线程异常")??;
            }
            Ok(())
        })?;
        Ok(Snapshot {
            origin: self.origin.clone(),
            scope: self.scope.clone(),
            session: None,
            items,
            scenes: scenes.scenes,
            skipped: scenes.skipped,
            synced_at: catalog.synced_at,
        })
    }
}

pub fn pull(
    path: &Path,
    login: Login,
    old: Option<&Snapshot>,
    progress: impl Fn(usize, usize) + Sync,
) -> Result<Snapshot, String> {
    let api = Api::connect(&login, old)?;
    let remember = login.remember;
    let fresh = !login.token.trim().is_empty();
    drop(login);
    let result = api.fetch(old, &progress).and_then(|mut snapshot| {
        if remember {
            snapshot.session = Some(api.auth.clone());
        }
        cache::save(path, &snapshot)?;
        Ok(snapshot)
    });
    if (result.is_ok() && !remember) || (result.is_err() && fresh) {
        api.logout();
    }
    if result.is_ok()
        && fresh
        && let Some(prior) = old
    {
        disconnect(prior);
    }
    result
}

pub(super) fn disconnect(old: &Snapshot) {
    let login = Login {
        origin: old.origin.clone(),
        token: String::new(),
        remember: false,
    };
    if old.connected()
        && let Ok(api) = Api::connect(&login, Some(old))
    {
        api.logout();
    }
}
