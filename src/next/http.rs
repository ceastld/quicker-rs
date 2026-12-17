use super::{Auth, Credentials, Document, Failure, Login, Meta, Scene, Snapshot, User, WEB, cache};
use reqwest::{
    Url,
    blocking::{Client, RequestBuilder, Response},
    header, redirect,
};
use serde::{Deserialize, Serialize};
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
struct Profile {
    user: Option<User>,
}

#[derive(Serialize)]
struct SignIn<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<&'a str>,
    remember: bool,
}

fn sign_in(login: &Login) -> Result<SignIn<'_>, String> {
    let mut form = SignIn {
        username: None,
        password: None,
        token: None,
        remember: login.remember,
    };
    match &login.auth {
        Auth::Password { username, password } => {
            let username = username.trim();
            if username.is_empty()
                || username.encode_utf16().count() > 256
                || password.is_empty()
                || password.encode_utf16().count() > 1024
            {
                return Err("请输入有效的用户名和密码".into());
            }
            form.username = Some(username);
            form.password = Some(password.as_str());
        }
        Auth::Token(token) => {
            if token.trim().is_empty() || token.encode_utf16().count() > 8192 {
                return Err("请输入有效的临时登录令牌".into());
            }
            form.token = Some(token.trim());
        }
        Auth::Session => return Err("请先登录 Quicker".into()),
    }
    Ok(form)
}

fn account_scope(origin: &str, user: &User) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("{}\0{}", origin, user.username))
    )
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

fn send(req: RequestBuilder) -> Result<Response, String> {
    req.send().map_err(|e| {
        if e.is_timeout() {
            "Next 请求超时".into()
        } else {
            "无法连接 Next，请检查工作台地址及服务状态".into()
        }
    })
}

fn request(req: RequestBuilder) -> Result<Response, String> {
    let res = send(req)?;
    match res.status().as_u16() {
        200 => Ok(res),
        401 => Err("登录失败或会话失效，请检查账号密码或临时令牌".into()),
        403 => Err("无权访问，请检查工作台地址和账号权限".into()),
        429 => Err("请求过多，请稍后再试".into()),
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
    user: Option<User>,
}

impl Api {
    fn connect(login: &Login, old: Option<&Snapshot>) -> Result<Self, String> {
        let origin = validate_origin(&login.origin)?;
        let client = client()?;
        if matches!(login.auth, Auth::Session) {
            let prior = old
                .filter(|s| s.origin == origin)
                .ok_or("请先登录 Quicker")?;
            let auth = prior.credentials().ok_or("请先登录 Quicker")?.clone();
            return Ok(Self {
                client,
                origin,
                auth,
                scope: prior.scope.clone(),
                user: prior.user.clone(),
            });
        }
        let res = request(
            client
                .post(format!("{origin}/api/login"))
                .header(header::ORIGIN, &origin)
                .json(&sign_in(login)?),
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
        let user = profile
            .user
            .filter(|u| !u.username.trim().is_empty())
            .ok_or("Next 未返回可区分账号的用户名")?;
        let scope = account_scope(&origin, &user);
        Ok(Self {
            client,
            origin,
            auth: Credentials { cookie, tag },
            scope,
            user: Some(user),
        })
    }

    fn verify_session(&mut self) -> Result<(), Failure> {
        let res = send(self.auth(self.client.get(format!("{}/api/session", self.origin))))?;
        match res.status().as_u16() {
            401 => return Err(Failure::Expired),
            200 => {}
            code => return Err(Failure::Other(format!("会话检查失败 · HTTP {code}"))),
        }
        let profile: Profile = decode(res)?;
        let user = profile
            .user
            .filter(|u| account_scope(&self.origin, u) == self.scope)
            .ok_or(Failure::Expired)?;
        self.user = Some(user);
        Ok(())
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

    fn logout(&self) -> bool {
        self.post("/api/logout")
            .timeout(Duration::from_secs(2))
            .send()
            .is_ok_and(|r| r.status().is_success() || r.status() == 401)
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
            transient: None,
            user: self.user.clone(),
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
) -> Result<Snapshot, Failure> {
    let mut api = Api::connect(&login, old)?;
    let remember = login.remember;
    let fresh = !matches!(login.auth, Auth::Session);
    drop(login);
    if !fresh && let Err(e) = api.verify_session() {
        if matches!(e, Failure::Expired)
            && remember
            && let Some(mut cached) = cache::load(path)?
            && cached.scope == api.scope
            && cached.credentials().is_some_and(|c| c.tag == api.auth.tag)
        {
            cached.expire();
            cache::save(path, &cached)?;
        }
        return Err(e);
    }
    let result = api.fetch(old, &progress).and_then(|mut snapshot| {
        if remember {
            snapshot.session = Some(api.auth.clone());
        } else {
            snapshot.transient = Some(api.auth.clone());
        }
        cache::save(path, &snapshot)?;
        Ok(snapshot)
    });
    if result.is_err() && fresh {
        api.logout();
    }
    if result.is_ok()
        && fresh
        && let Some(prior) = old
    {
        disconnect(prior);
    }
    result.map_err(Failure::Other)
}

pub(super) fn disconnect(old: &Snapshot) -> bool {
    let login = Login::refresh(old);
    !old.connected() || Api::connect(&login, Some(old)).is_ok_and(|api| api.logout())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_methods_are_exclusive_and_keep_password_spaces() {
        let mut login = Login {
            origin: WEB.into(),
            remember: false,
            auth: Auth::Password {
                username: "  user  ".into(),
                password: "  secret  ".to_owned().into(),
            },
        };
        let data = serde_json::to_value(sign_in(&login).unwrap()).unwrap();
        assert_eq!(
            data,
            json!({"username":"user","password":"  secret  ","remember":false})
        );
        login.auth = Auth::Token(" demo ".to_owned().into());
        assert_eq!(
            serde_json::to_value(sign_in(&login).unwrap()).unwrap(),
            json!({"token":"demo","remember":false})
        );
        login.auth = Auth::Session;
        assert!(sign_in(&login).is_err());
    }
}
