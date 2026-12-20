//! 本地动作与旧版 GPUI 面板共享 actions.json。编辑时比对内存快照，保留所有账号覆盖项。
use crate::App;
use quicker_windows::{
    bridge::View,
    config::{Action, Kind, Page, Store},
    flow,
};

impl App {
    pub(super) fn save_pages(
        &mut self,
        before: Vec<Page>,
        after: Vec<Page>,
    ) -> Result<View, String> {
        let mut store = self.local_store()?;
        if before != store.config.pages {
            return Err("动作页已变化，请重新打开对应页面再编辑。".into());
        }
        Page::validate(&after)?;
        // 离线账号的旧引用可以保留或删除，但不能向页面添加无法执行的新引用。
        let existing: std::collections::HashSet<_> = before.iter().flat_map(|p| &p.keys).collect();
        for key in after.iter().flat_map(|p| &p.keys) {
            if key == crate::bindings::PANEL
                || (!existing.contains(key)
                    && self
                        .catalog
                        .get(key)
                        .and_then(|c| c.plan.as_ref())
                        .is_none())
            {
                return Err("包含失效的动作，请重新选择。".into());
            }
        }
        store.replace_pages(after)?;
        self.catalog.local = Some(store.config);
        self.ui.status("动作页已保存");
        Ok(View::PageSaved)
    }
    fn local_store(&self) -> Result<Store, String> {
        let expected = self
            .catalog
            .local
            .as_ref()
            .ok_or("本地动作配置损坏，请先修复 actions.json")?;
        let mut store = Store::new(self.dir.join("actions.json"));
        store.reload()?;
        if store.config != *expected {
            return Err("本地动作已在外部修改，请先重载".into());
        }
        Ok(store)
    }
    fn highlight(&mut self, key: &str) {
        self.ui.set(404, "");
        self.filter(self.catalog.list.iter().position(|c| c.key == key))
    }
    pub(super) fn add_flow(&mut self, path: String) -> Result<View, String> {
        let name = std::path::Path::new(&path)
            .file_stem()
            .and_then(|v| v.to_str())
            .unwrap_or("组合动作")
            .to_owned();
        let item = Action {
            name,
            kind: Kind::Flow,
            value: path,
            app: String::new(),
            alias: String::new(),
            uid: String::new(),
        };
        item.validate()?;
        flow::local_engine_in(&item.value, Some(&self.dir)).map_err(|e| e.to_string())?;
        let key = item.key();
        if !self
            .catalog
            .local
            .as_ref()
            .is_some_and(|c| c.actions.iter().any(|a| a.key() == key))
        {
            let mut store = self.local_store()?;
            store.change(None, Some(item))?;
        }
        self.rebuild();
        self.highlight(&key);
        self.ui.status("已加入本地动作，重启后可以从快捷面板运行。");
        Ok(View::Imported)
    }
    pub(super) fn pin(&mut self, key: &str, on: bool) -> Result<(), String> {
        if key == crate::bindings::PANEL
            || self
                .catalog
                .get(key)
                .and_then(|c| c.plan.as_ref())
                .is_none()
        {
            return Err("该动作无法固定到面板".into());
        }
        let mut store = self.local_store()?;
        store.pin(key, on)?;
        self.catalog.local = Some(store.config);
        self.ui.status(if on {
            "已固定到快捷面板首位。"
        } else {
            "已取消固定。"
        });
        Ok(())
    }
    pub(super) fn edit_local(
        &mut self,
        original: Option<Action>,
        mut value: Option<Action>,
    ) -> Result<View, String> {
        let mut store = self.local_store()?;
        let key = original.as_ref().map(Action::key);
        let index = key
            .as_ref()
            .map(|key| {
                let mut matches = store
                    .config
                    .actions
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.key() == *key);
                let index = matches.next().ok_or("本地动作已不存在，请重载")?.0;
                if matches.next().is_some() {
                    return Err("旧配置中存在多个同标识动作，请先在 actions.json 区分它们");
                }
                Ok(index)
            })
            .transpose()?;
        let previous = index.map(|i| &store.config.actions[i]);
        if original.as_ref() != previous {
            return Err("动作内容已被其他窗口修改，请关闭草稿后重新编辑。".into());
        }
        let selected = if let Some(item) = value.as_mut() {
            item.uid.clear();
            if item.kind == Kind::Flow || previous.is_some_and(|a| a.kind == Kind::Flow) {
                if !previous.is_some_and(|a| {
                    a.kind == Kind::Flow && item.kind == Kind::Flow && item.value == a.value
                }) {
                    return Err("请从导入入口选择 JSON，编辑时不能替换文件".into());
                }
            } else if let Some(k) = &key {
                item.uid = k.strip_prefix("local:").ok_or("动作标识无效")?.to_owned();
            } else {
                use sha2::{Digest, Sha256};
                let mut id = windows_sys::core::GUID::default();
                if unsafe { windows_sys::Win32::System::Com::CoCreateGuid(&mut id) } < 0 {
                    return Err("无法生成本地动作编号".into());
                }
                let hash = Sha256::new()
                    .chain_update(id.data1.to_le_bytes())
                    .chain_update(id.data2.to_le_bytes())
                    .chain_update(id.data3.to_le_bytes())
                    .chain_update(id.data4);
                item.uid = format!("{:x}", hash.finalize());
            }
            item.validate()?;
            let k = item.key();
            if store.config.actions.iter().enumerate().any(|(i, a)| {
                Some(i) != index
                    && (a.key() == k
                        || (a.kind == item.kind
                            && a.name == item.name
                            && a.alias == item.alias
                            && a.app == item.app
                            && a.value == item.value))
            }) {
                return Err("同名同内容的动作已在列表中".into());
            }
            if self.cfg.bindings.iter().any(|b| {
                b.target == k
                    && ((!b.param.is_empty() && item.kind != Kind::Flow)
                        || (!item.app.is_empty() && !item.app.eq_ignore_ascii_case(&b.app)))
            }) {
                return Err("已有绑定的作用范围或参数与修改冲突，请先调整绑定。".into());
            }
            Some(k)
        } else {
            let key = key.as_ref().ok_or("请先选择动作")?;
            if self.cfg.bindings.iter().any(|b| b.target == *key) {
                return Err("请先移除这个动作的全部绑定".into());
            }
            None
        };
        store.change(index, value)?;
        self.rebuild();
        if let Some(k) = selected {
            self.highlight(&k);
            self.ui.status("已保存本地动作。");
            Ok(View::LocalSaved)
        } else {
            self.ui.status("已从本地动作库移除，源文件未删除。");
            Ok(View::LocalRemoved)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bindings::{Binding, Config},
        catalog::Catalog,
        ui::Ui,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
    #[test]
    fn local_actions_retain_identity_bindings_and_pins_across_reloads() {
        let dir = tempfile::tempdir().unwrap();
        Config { bindings: vec![] }
            .save(&dir.path().join("triggers.json"))
            .unwrap();
        let ui = Ui::create("Quicker RS 库测试").unwrap();
        let mut app = App::new(ui, dir.path().to_path_buf());
        app.set_paused(true).unwrap();
        let mut item = Action {
            uid: String::new(),
            name: "签名".into(),
            kind: Kind::Text,
            value: "多行\n文本".into(),
            app: String::new(),
            alias: "qm".into(),
        };
        app.edit_local(None, Some(item.clone())).unwrap();
        let key = app.catalog.local.as_ref().unwrap().actions[0].key();
        let first = item.clone();
        app.pin(&key, true).unwrap();
        let binding = Binding {
            target: key.clone(),
            app: String::new(),
            param: String::new(),
            trigger: "Ctrl+Shift+F21".into(),
        };
        app.persist(Config {
            bindings: vec![binding],
        })
        .unwrap();
        item.name = "新签名".into();
        let before = app.catalog.local.as_ref().unwrap().actions[0].clone();
        app.edit_local(Some(before.clone()), Some(item)).unwrap();
        let now = app.catalog.local.as_ref().unwrap().actions[0].clone();
        assert!(
            app.edit_local(None, Some(now.clone())).is_err(),
            "防止重复添加改名后的动作"
        );
        app.edit_local(None, Some(first)).unwrap();
        assert_ne!(app.catalog.local.as_ref().unwrap().actions[0].key(), key);
        let refreshed = Catalog::with_profile(None, &app.cfg, Some(dir.path()));
        assert_eq!(refreshed.get(&key).unwrap().title, "新签名");
        assert_eq!(refreshed.local.unwrap().pinned, std::slice::from_ref(&key));
        assert!(app.edit_local(Some(now.clone()), None).is_err());
        app.persist(Config { bindings: vec![] }).unwrap();
        assert!(
            app.edit_local(Some(before), None).is_err(),
            "陈旧草稿不能删除改名后的动作"
        );
        app.edit_local(Some(now), None).unwrap();
        assert!(app.catalog.get(&key).is_none());
        let p = dir.path().join("test.json");
        std::fs::write(&p, r#"{"steps":[{"stepRunnerKey":"sys:comment"}]}"#).unwrap();
        let path = p.to_string_lossy().to_string();
        app.add_flow(path.clone()).unwrap();
        app.add_flow(path.clone()).unwrap();
        app.reload();
        let file = format!("file:{path}");
        assert_eq!(app.catalog.list.iter().filter(|v| v.key == file).count(), 1);
        let item = app.catalog.local.as_ref().unwrap().actions[0].clone();
        app.edit_local(Some(item), None).unwrap();
        assert!(p.is_file());
        drop(app);
        unsafe {
            DestroyWindow(ui.0);
        }
    }
}
