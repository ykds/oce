use super::*;
use std::collections::HashMap;

#[derive(PartialEq)]
enum Stage {
    Probe,
    Catalog,
    Append(db::TdPage),
}

struct Request {
    profile: Profile,
    browsing: bool,
    job: Option<Job>,
    stage: Stage,
}

pub struct Session {
    pub profile: Profile,
    pub browsing: bool,
    pub catalog_ready: bool,
    pub next_catalog: Option<db::TdPage>,
    pub tree: schema::Tree,
    pub objects: Vec<(String, String)>,
    pub columns: std::cell::RefCell<editor::columns::Cache>,
}

#[derive(Default)]
pub struct Sessions {
    pub mcp: mcp::Bridge,
    pub open: HashMap<String, Session>,
    collapsed: Vec<config::Engine>,
    pending: HashMap<String, Request>,
    errors: HashMap<String, (Profile, bool, String)>,
    // Only the last requested connection can take focus when its catalog arrives.
    focus: Option<String>,
}

#[derive(PartialEq, Debug, Clone, Copy)]
pub enum Status {
    Offline,
    Connecting,
    Online,
    Failed,
}

impl Sessions {
    pub fn load() -> Self {
        let collapsed = std::fs::read(config::file().with_file_name("sidebar.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        Self {
            collapsed,
            ..Self::default()
        }
    }

    fn toggle_group(&mut self, engine: config::Engine) -> anyhow::Result<()> {
        if self.collapsed.contains(&engine) {
            self.collapsed.retain(|e| *e != engine);
        } else {
            self.collapsed.push(engine);
        }
        config::atomic_write(
            &config::file().with_file_name("sidebar.json"),
            &serde_json::to_vec(&self.collapsed)?,
        )
    }

    pub fn status(&self, id: &str) -> Status {
        if self.open.contains_key(id)
            && (self.refreshing(id)
                || !self.errors.contains_key(id)
                || self.open[id].profile.engine == TDengine)
        {
            Status::Online
        } else if self.refreshing(id) {
            Status::Connecting
        } else if self.errors.contains_key(id) {
            Status::Failed
        } else {
            Status::Offline
        }
    }
    pub(super) fn catalog_error(&self, id: &str) -> Option<&str> {
        self.errors.get(id).map(|(_, _, message)| message.as_str())
    }
    pub fn refreshing(&self, id: &str) -> bool {
        self.pending.contains_key(id)
    }
    pub fn cancel_catalog(&mut self, id: &str) {
        self.pending.remove(id);
        if self.focus.as_deref() == Some(id) {
            self.focus = None;
        }
    }
    fn remove(&mut self, id: &str) {
        self.cancel_catalog(id);
        self.mcp.revoke(id);
        self.open.remove(id);
        self.errors.remove(id);
    }
}

impl App {
    fn load_catalog(&mut self, c: &Context, p: Profile, browsing: bool) {
        self.sessions.focus = Some(p.id.clone());
        self.queue_catalog(c, p, browsing, Stage::Catalog);
    }

    fn queue_catalog(&mut self, c: &Context, p: Profile, browsing: bool, stage: Stage) {
        let (sql, request) = match stage {
            Stage::Probe => db::verification(&p),
            Stage::Catalog if browsing => (db::databases(&p), db::Request::Catalog),
            Stage::Catalog => (db::catalog(&p), db::Request::Catalog),
            Stage::Append(page) => (page.sql(&p), db::Request::More(page)),
        };
        let job = start(&self.rt, c, p.clone(), sql, String::new(), request);
        self.sessions.pending.insert(
            p.id.clone(),
            Request {
                profile: p,
                browsing,
                stage,
                job: Some(job),
            },
        );
    }
    pub(super) fn more_tables(&mut self, c: &Context, id: &str) {
        let session = &self.sessions.open[id];
        let Some(page) = session.next_catalog else {
            return;
        };
        self.queue_catalog(c, session.profile.clone(), false, Stage::Append(page));
    }

    pub(super) fn prepare_connection(&mut self, p: &mut Profile) -> bool {
        if !p.needs_password || !p.password.is_empty() {
            return true;
        }
        if !p.remember || p.encrypted.is_none() {
            self.prompt(p.clone(), auth::Login::Normal, "请输入数据库密码");
            return false;
        }
        if let Err(e) = p.unlock() {
            self.unlock_failed(p, e);
            return false;
        }
        true
    }

    pub(super) fn unlock_failed(&mut self, p: &Profile, e: anyhow::Error) {
        #[cfg(target_os = "macos")]
        if e.is::<local_password::KeychainUnavailable>() {
            self.prompt(
                p.clone(),
                auth::Login::Temporary,
                "无法读取钥匙串，请输入数据库密码。",
            );
            return;
        }
        // A failed Keychain read is not a database authentication failure.
        self.sessions.errors.insert(
            p.id.clone(),
            (
                p.clone(),
                p.db.is_empty(),
                format!("读取密码失败，请重试或编辑连接。{e}"),
            ),
        );
    }

    pub fn connect(&mut self, c: &Context, p: Profile) {
        let browse = p.db.is_empty();
        if p.engine == TDengine
            && !self
                .sessions
                .open
                .get(&p.id)
                .is_some_and(|s| s.profile.db == p.db)
        {
            self.sessions.focus = Some(p.id.clone());
            self.queue_catalog(c, p, browse, Stage::Probe);
        } else {
            self.load_catalog(c, p, browse);
        }
    }
    pub fn browse_databases(&mut self, c: &Context, p: &Profile) {
        self.load_catalog(c, p.clone(), true)
    }
    pub fn activate(&mut self, p: Profile) {
        self.sessions.focus = None;
        if !self
            .active
            .as_ref()
            .is_some_and(|a| a.id == p.id && a.db == p.db)
        {
            self.filter.clear();
        }
        self.active = Some(p.clone());
        if p.db.is_empty() {
            return;
        }
        if self
            .tabs
            .get(self.idx)
            .is_some_and(|t| t.p.id == p.id && t.p.db == p.db)
        {
            return;
        }
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.p.id == p.id && t.p.db == p.db)
        {
            self.idx = i;
        }
    }
    pub fn follow_tab(&mut self, c: &Context) {
        let Some(tab) = self.tabs.get(self.idx) else {
            return;
        };
        let p = tab.p.clone();
        self.sessions.focus = None;
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.id == p.id && a.db == p.db)
        {
            return;
        }
        self.active = Some(p.clone());
        self.filter.clear();
        if !self
            .sessions
            .open
            .get(&p.id)
            .is_some_and(|s| s.profile.db == p.db)
        {
            self.connect(c, p)
        }
    }
    pub fn poll_catalogs(&mut self, c: &Context) {
        let completed: Vec<_> = self
            .sessions
            .pending
            .iter_mut()
            .filter_map(|(id, req)| poll(&mut req.job).map(|(r, _)| (id.clone(), r)))
            .collect();
        for (id, result) in completed {
            let request = self.sessions.pending.remove(&id).unwrap();
            let p = request.profile;
            let browsing = request.browsing;
            let focus = self.sessions.focus.as_deref() == Some(&id);
            // A background completion must not replace the catalog of a different active database.
            if !focus
                && self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.id == p.id && a.db != p.db)
            {
                continue;
            }
            if focus {
                self.sessions.focus = None
            }
            match result {
                Err(e) if p.engine == TDengine && request.stage != Stage::Probe => {
                    self.sessions
                        .errors
                        .insert(id, (p, browsing, e.to_string()));
                }
                Err(Failure::Authentication) => {
                    let mut retry = p;
                    retry.password = String::new();
                    if let Some(entry) = self.list.iter_mut().find(|x| x.id == id) {
                        entry.password = String::new();
                        entry.needs_password = true;
                        retry = entry.clone();
                    }
                    self.sessions.errors.remove(&id);
                    if focus
                        && self.draft.is_none()
                        && self.closing.is_none()
                        && self.uninstall.is_none()
                    {
                        self.prompt(retry, auth::Login::Normal, "请检查密码后重新连接");
                    }
                }
                Err(e) => {
                    self.sessions
                        .errors
                        .insert(id, (p, browsing, e.to_string()));
                }
                Ok(_) if request.stage == Stage::Probe => self.accept_td_probe(c, p, focus),
                Ok(grid) if matches!(request.stage, Stage::Append(_)) => {
                    if let Some(session) = self
                        .sessions
                        .open
                        .get_mut(&id)
                        .filter(|s| !s.browsing && s.profile.db == p.db)
                    {
                        session.objects.extend(
                            grid.rows
                                .into_iter()
                                .filter_map(|row| Some((String::new(), row.into_iter().next()??))),
                        );
                        session.next_catalog = grid.next_catalog;
                        self.sessions.errors.remove(&id);
                        self.sessions.mcp.revoke(&id);
                        self.sync_mcp(mcp::install::registered());
                    }
                }
                Ok(grid) => self.accept_catalog(p, browsing, grid, focus),
            }
        }
    }
    pub(super) fn accept_td_probe(&mut self, c: &Context, p: Profile, focus: bool) {
        let id = p.id.clone();
        let browsing = p.db.is_empty();
        self.sessions.errors.remove(&id);
        self.sessions.mcp.revoke(&id);
        if !browsing {
            self.quick.follow_database(&p);
        }
        // SQL is available immediately. MCP still requires a verified catalog.
        self.sessions.open.insert(
            id,
            Session {
                profile: p.clone(),
                browsing,
                catalog_ready: false,
                next_catalog: None,
                tree: Default::default(),
                objects: Vec::new(),
                columns: Default::default(),
            },
        );
        if focus {
            self.activate(p.clone());
            self.catalog_open = true;
        }
        self.queue_catalog(c, p, browsing, Stage::Catalog);
    }

    pub fn accept_verified(&mut self, p: Profile, grid: Grid) {
        self.sessions.remove(&p.id);
        self.quick.reconnect(&p);
        let browsing = p.db.is_empty();
        self.accept_catalog(p, browsing, grid, true)
    }
    pub(super) fn accept_catalog(&mut self, p: Profile, browsing: bool, grid: Grid, focus: bool) {
        let id = p.id.clone();
        if focus && !self.sessions.open.contains_key(&id) {
            self.catalog_open = true;
        }
        self.sessions.errors.remove(&id);
        if !browsing {
            self.quick.follow_database(&p);
        }
        let pair = !browsing && matches!(p.engine, Postgres | ClickHouse);
        let objects = grid
            .rows
            .into_iter()
            .filter_map(|r| {
                let mut fields = r.into_iter();
                let name = fields.next()??;
                Some(if pair {
                    (name, fields.next()??)
                } else {
                    (String::new(), name)
                })
            })
            .collect();
        let mut tree = schema::Tree::default();
        if let Some(previous) = self
            .sessions
            .open
            .get_mut(&id)
            .filter(|s| s.profile.db == p.db)
        {
            if focus && previous.browsing != browsing {
                self.filter.clear();
            }
            tree = std::mem::take(&mut previous.tree);
            tree.invalidate();
        }
        // A grant is bound to one verified catalog, never to a future database.
        self.sessions.mcp.revoke(&id);
        self.sessions.open.insert(
            id,
            Session {
                profile: p.clone(),
                browsing,
                catalog_ready: true,
                next_catalog: grid.next_catalog,
                tree,
                objects,
                columns: Default::default(),
            },
        );
        self.sync_mcp(mcp::install::registered());
        if focus {
            self.activate(p)
        }
    }
    pub fn sync_mcp(&mut self, registered: bool) {
        let sessions = &mut self.sessions;
        if !registered {
            sessions.mcp.stop();
            return;
        }
        for (id, session) in &sessions.open {
            if !session.catalog_ready
                || session.browsing
                || session.profile.db.is_empty()
                || sessions.mcp.registered(id)
            {
                continue;
            }
            if let Err(e) = sessions
                .mcp
                .enable(&self.rt, &session.profile, &session.objects)
            {
                self.warning = format!("MCP 共享失败。{e}");
                break;
            }
        }
    }
    pub fn disconnect(&mut self, id: &str) {
        self.activity.close_many(
            self.tabs
                .iter()
                .chain(self.quick.tab())
                .filter(|t| t.p.id == id),
        );
        let current = self.tabs.get(self.idx).map(|t| t.id);
        if self.quick.tab().is_some_and(|t| t.p.id == id) {
            self.quick.reset();
        }
        self.sessions.remove(id);
        self.tabs.retain(|t| t.p.id != id);
        self.idx = self
            .tabs
            .iter()
            .position(|t| Some(t.id) == current)
            .unwrap_or_else(|| self.idx.min(self.tabs.len().saturating_sub(1)));
        if self.active.as_ref().is_some_and(|p| p.id == id) {
            self.filter.clear();
            self.active = self.tabs.get(self.idx).map(|t| t.p.clone()).or_else(|| {
                self.list
                    .iter()
                    .find_map(|p| self.sessions.open.get(&p.id).map(|s| s.profile.clone()))
            });
        }
    }
    pub fn request_disconnect(&mut self, id: &str) {
        if self
            .tabs
            .iter()
            .chain(self.quick.tab())
            .any(|t| t.p.id == id)
        {
            self.closing = Some(id.into())
        } else {
            self.disconnect(id)
        }
    }
    pub fn confirm_close(&mut self, c: &Context) {
        let Some(id) = self.closing.clone() else {
            return;
        };
        let Some(p) = self.list.iter().find(|p| p.id == id) else {
            self.closing = None;
            return;
        };
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .chain(self.quick.tab())
            .filter(|t| t.p.id == id)
            .collect();
        let r = Modal::new(Id::new("disconnect"))
            .frame(
                Frame::window(&c.style())
                    .inner_margin(20)
                    .corner_radius(12.),
            )
            .show(c, |ui| {
                ui.set_width(350.);
                ui.heading(format!("断开「{}」？", p.name));
                ui.label(format!(
                    "将关闭此连接的 {} 个查询，未保存的查询内容会丢失。其他连接不受影响。",
                    tabs.len()
                ));
                ScrollArea::vertical().max_height(114.).show(ui, |ui| {
                    for t in &tabs {
                        let target = format!("{}  /  {}", t.p.db, t.title);
                        ui.add(
                            Label::new(RichText::new(&target).color(brand::muted(ui))).truncate(),
                        )
                        .on_hover_text(target);
                    }
                });
                if tabs.iter().any(|t| t.edit.dirty()) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "断开后，未提交的结果修改会丢失。",
                    );
                }
                if tabs.iter().any(|t| t.job.is_some() || t.edit.busy()) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "正在运行的查询可能在服务端继续执行。",
                    );
                }
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary(ui, "确认断开").clicked() {
                        Some(true)
                    } else if ui.button("取消").clicked() {
                        Some(false)
                    } else {
                        None
                    }
                })
                .inner
            });
        if r.inner == Some(true) {
            self.disconnect(&id);
            if let Some(p) = self.active.clone() {
                if self
                    .sessions
                    .open
                    .get(&p.id)
                    .is_some_and(|s| s.profile.db != p.db)
                {
                    self.connect(c, p)
                }
            }
            c.request_repaint()
        }
        if r.inner.is_some() || r.should_close() {
            self.closing = None
        }
    }
    pub fn save_only(&mut self, p: &Profile) -> anyhow::Result<()> {
        // An unavailable encrypted password must not be silently erased by an offline edit.
        if p.remember
            && p.needs_password
            && p.password.is_empty()
            && p.encrypted.is_none()
            && self.list.iter().any(|old| old.id == p.id && old.remember)
        {
            anyhow::bail!("请重新输入密码，或取消勾选「在本机记住密码」后再保存");
        }
        config::save(&mut self.list, p, false)?;
        self.sessions.cancel_catalog(&p.id);
        self.sessions.errors.remove(&p.id);
        Ok(())
    }

    pub fn connections(&mut self, ui: &mut Ui) -> bool {
        let mut selected_online = false;
        let c = ui.ctx().clone();
        ScrollArea::vertical()
            .id_salt("connections-list")
            .max_height((ui.available_height() * 0.54).max(115.))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                for (engine, indices) in connection_groups(&self.list) {
                    let online = indices
                        .iter()
                        .filter(|&&i| self.sessions.open.contains_key(&self.list[i].id))
                        .count();
                    let current = self.active.as_ref().is_some_and(|p| p.engine == engine);
                    let expanded = !self.sessions.collapsed.contains(&engine);
                    if workspace::connection_group(
                        ui,
                        &self.brand,
                        engine,
                        indices.len(),
                        online,
                        current,
                        expanded,
                    ) && let Err(error) = self.sessions.toggle_group(engine)
                    {
                        self.warning = format!("未能保存分组状态：{error}");
                    }
                    if self.sessions.collapsed.contains(&engine) {
                        continue;
                    }
                    let last = indices.last().copied();
                    for i in indices {
                        let mut p = self.list[i].clone();
                        let selected = self.active.as_ref().is_some_and(|a| a.id == p.id);
                        let status = self.sessions.status(&p.id);
                        let opened = self.sessions.open.get(&p.id).map(|s| s.profile.clone());
                        let row = workspace::connection(
                            ui,
                            opened.as_ref().unwrap_or(&p),
                            selected,
                            status,
                            self.sessions.mcp.enabled(&p.id),
                            last == Some(i),
                        );
                        if let Some((_, _, err)) = self
                            .sessions
                            .errors
                            .get(&p.id)
                            .filter(|_| status == Status::Failed)
                        {
                            ui.add(
                                Label::new(
                                    RichText::new(err)
                                        .size(12.)
                                        .color(ui.visuals().error_fg_color),
                                )
                                .truncate(),
                            )
                            .on_hover_text(err);
                        }
                        if row.edit {
                            self.edit(p);
                            continue;
                        }
                        if row.action && status == Status::Connecting {
                            self.sessions.cancel_catalog(&p.id);
                            continue;
                        }
                        if row.action && status == Status::Online {
                            self.request_disconnect(&p.id);
                            continue;
                        }
                        if row.select || row.action {
                            if status == Status::Online && p.engine == TDengine {
                                selected_online = true;
                                self.activate(opened.unwrap());
                                continue;
                            }
                            if self.sessions.refreshing(&p.id) {
                                self.sessions.focus = Some(p.id.clone());
                                continue;
                            }
                            if let Some((failed, browsing, _)) = self.sessions.errors.get(&p.id) {
                                let mut retry = failed.clone();
                                let browsing = *browsing;
                                if self.prepare_connection(&mut retry) {
                                    if retry.engine == TDengine {
                                        self.connect(&c, retry)
                                    } else {
                                        self.load_catalog(&c, retry, browsing)
                                    }
                                }
                            } else if let Some(prior) = opened {
                                selected_online = true;
                                self.activate(prior)
                            } else if self.prepare_connection(&mut p) {
                                self.connect(&c, p)
                            }
                        }
                    }
                }
            });
        selected_online
    }
}

// Keep the first appearance of each engine and the saved order within it.
fn connection_groups(list: &[Profile]) -> Vec<(config::Engine, Vec<usize>)> {
    let mut groups: Vec<(config::Engine, Vec<usize>)> = Vec::new();
    for (i, p) in list.iter().enumerate() {
        if let Some((_, indices)) = groups.iter_mut().find(|(engine, _)| *engine == p.engine) {
            indices.push(i);
        } else {
            groups.push((p.engine, vec![i]));
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connection_retries_reuse_supplied_password_without_saving_it() {
        let mut app = App::new(&Context::default());
        let mut p = Postgres.new_profile();
        p.needs_password = true;
        p.remember = false;
        p.password = "fixture".into();
        assert!(app.prepare_connection(&mut p));
        assert!(app.draft.is_none() && !p.remember && p.password == "fixture");
        p.password.clear();
        assert!(!app.prepare_connection(&mut p));
        assert!(app.login == Some(auth::Login::Normal) && app.draft.is_some());
    }

    #[test]
    fn td_catalog_failure_keeps_sql_online_and_mcp_closed() {
        let c = Context::default();
        let mut app = App::new(&c);
        let mut p = TDengine.new_profile();
        p.host = "127.0.0.1".into();
        p.port = 0; // Fail profile validation locally without contacting a server.
        p.db = "example".into();
        app.accept_td_probe(&c, p.clone(), true);
        assert!(app.sessions.refreshing(&p.id));
        assert_eq!(app.sessions.status(&p.id), Status::Online);
        app.sync_mcp(true);
        assert!(!app.sessions.mcp.enabled(&p.id));
        app.open(p.clone(), None);
        let deadline = Instant::now() + Duration::from_secs(3);
        while app.sessions.refreshing(&p.id) {
            assert!(Instant::now() < deadline);
            app.poll_catalogs(&c);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.sessions.catalog_error(&p.id).is_some());
        assert_eq!(app.sessions.status(&p.id), Status::Online);
        assert!(!app.catalog_open && app.draft.is_none());
        assert_eq!(app.tabs[app.idx].p.db, p.db);
        assert!(!app.sessions.open[&p.id].catalog_ready);
        app.connect(&c, p.clone());
        assert!(app.sessions.refreshing(&p.id));
        app.sessions.cancel_catalog(&p.id);
        assert_eq!(app.sessions.status(&p.id), Status::Online);
    }

    #[test]
    fn groups_preserve_profile_order() {
        let profiles =
            [MongoDB, Postgres, MongoDB, ClickHouse, TDengine, Postgres].map(|e| e.new_profile());
        assert_eq!(
            connection_groups(&profiles),
            vec![
                (MongoDB, vec![0, 2]),
                (Postgres, vec![1, 5]),
                (ClickHouse, vec![3]),
                (TDengine, vec![4])
            ]
        );
        assert!(connection_groups(&[]).is_empty());
    }
    #[test]
    fn single_and_multiple_connections_start_in_expanded_groups() {
        let c = Context::default();
        let mut app = App::new(&c);
        app.sessions = Sessions::default();
        app.list = [Postgres, ClickHouse, Postgres]
            .into_iter()
            .enumerate()
            .map(|(i, e)| {
                let mut p = e.new_profile();
                p.name = format!("db-{i}");
                p
            })
            .collect();
        let draw = |app: &mut App| {
            c.run(RawInput::default(), |c| {
                CentralPanel::default().show(c, |ui| app.connections(ui));
            })
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        let labels = draw(&mut app);
        for expected in ["PostgreSQL", "2", "db-0", "db-2", "ClickHouse", "1", "db-1"] {
            assert!(
                labels.iter().any(|s| s == expected),
                "missing {expected} in {labels:?}"
            );
        }
        app.accept_verified(app.list[0].clone(), Grid::default());
        app.sessions.collapsed.push(Postgres);
        let labels = draw(&mut app);
        assert!(labels.iter().any(|s| s == "1/2"));
        assert!(labels.iter().any(|s| s == "db-1"));
        assert!(!labels.iter().any(|s| s == "db-0" || s == "db-2"));
        assert_eq!(app.sessions.status(&app.list[0].id), Status::Online);
    }
    #[test]
    fn refreshing_keeps_active_connection_and_search() {
        let mut app = App::new(&Context::default());
        let mut p = Postgres.new_profile();
        p.db = "main".into();
        app.accept_verified(p.clone(), Grid::default());
        app.filter = "device".into();
        app.sessions.pending.insert(
            p.id.clone(),
            Request {
                profile: p.clone(),
                browsing: false,
                stage: Stage::Catalog,
                job: None,
            },
        );
        assert_eq!(app.sessions.status(&p.id), Status::Online);
        app.sessions.cancel_catalog(&p.id);
        app.accept_catalog(p.clone(), false, Grid::default(), true);
        assert_eq!(app.filter, "device");
        app.accept_catalog(p, true, Grid::default(), true);
        assert!(app.filter.is_empty());
    }
    #[test]
    fn validated_connections_are_independent_of_active_tab() {
        let c = Context::default();
        let mut app = App::new(&c);
        let mut a = Postgres.new_profile();
        a.id = "one".into();
        a.db = "postgres".into();
        let mut b = ClickHouse.new_profile();
        b.id = "two".into();
        b.db = "default".into();
        for p in [&a, &b] {
            assert_eq!(app.sessions.status(&p.id), Status::Offline);
            app.sessions.open.insert(
                p.id.clone(),
                Session {
                    profile: p.clone(),
                    browsing: false,
                    catalog_ready: true,
                    next_catalog: None,
                    tree: Default::default(),
                    objects: vec![],
                    columns: Default::default(),
                },
            );
            let before = app.tabs.len();
            app.activate(p.clone());
            assert_eq!(app.tabs.len(), before, "activation must not create a query");
            app.open(p.clone(), None);
            assert!(app.tabs[app.idx].sql.is_empty());
        }
        assert_eq!(app.sessions.status("one"), Status::Online);
        assert_eq!(app.sessions.status("two"), Status::Online);
        assert_eq!(app.active.as_ref().unwrap().id, "two");
        app.idx = 0;
        app.follow_tab(&c);
        assert_eq!(app.active.as_ref().unwrap().id, "one");
        app.request_disconnect("one");
        assert_eq!(app.closing.as_deref(), Some("one"));
        assert_eq!(app.tabs.len(), 2);
        app.disconnect("one");
        assert_eq!(app.sessions.status("one"), Status::Offline);
        assert_eq!(app.sessions.status("two"), Status::Online);
        assert_eq!(app.active.as_ref().unwrap().id, "two");
        assert_eq!(app.tabs[app.idx].p.id, "two");
    }
}
