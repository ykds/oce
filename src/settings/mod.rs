use super::*;
use Section::*;
use db::settings::{Section, sections};
use tokio::runtime::Runtime;

pub struct Panel {
    section: Section,
    search: String,
    pub(super) visible: Vec<usize>,
}

impl Section {
    fn label(self, engine: config::Engine) -> &'static str {
        match self {
            Basic => "基本信息",
            Fields => "字段",
            Indexes => "索引",
            Constraints => "约束",
            Storage => "存储参数",
            Stats => "统计信息",
            Definition if engine == MongoDB => "集合定义",
            Definition => "DDL",
            Tags => "标签值",
            Validator => "验证规则",
            Options => "集合选项",
            Keys => "键与设置",
        }
    }
}

impl App {
    pub(super) fn open_settings(
        &mut self,
        c: &Context,
        p: &Profile,
        item: (String, String),
        label: &str,
    ) {
        self.catalog_open = false;
        if let Some(i) = self.tabs.iter().position(|t| {
            t.settings.is_some()
                && t.p.id == p.id
                && t.p.db == p.db
                && t.source.as_ref() == Some(&item)
        }) {
            self.idx = i;
            return;
        }
        self.serial += 1;
        let mut tab = Tab::new(
            p.clone(),
            format!("{} · {label}", item.1),
            String::new(),
            item.1.clone(),
            Some(item),
            self.serial,
        );
        tab.settings = Some(Panel {
            section: Basic,
            search: String::new(),
            visible: vec![],
        });
        tab.load_settings(&self.rt, c);
        self.idx = self.tabs.len();
        self.tabs.push(tab);
    }
}

impl Tab {
    fn load_settings(&mut self, rt: &Runtime, c: &Context) {
        self.clear_result();
        let section = self.settings.as_ref().unwrap().section;
        let (schema, table) = self.source.as_ref().unwrap();
        // Replacing the job aborts the previous request and drops its result channel.
        self.job = Some(start(
            rt,
            c,
            self.p.clone(),
            schema.clone(),
            table.clone(),
            db::Request::Settings(section),
        ));
    }

    pub(super) fn settings_ui(&mut self, ui: &mut Ui, rt: &Runtime) {
        let engine = self.p.engine;
        let (schema, table) = self.source.as_ref().unwrap();
        let name = if engine == Postgres {
            format!("{schema}.{table}")
        } else {
            table.clone()
        };
        let mut refresh = false;
        workspace::surface(ui)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let panel = self.settings.as_mut().unwrap();
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let title = format!("{}  /  {}  /  {name}", self.p.name, self.p.db);
                    let tools = if panel.section == Definition {
                        170.
                    } else {
                        260.
                    };
                    ui.allocate_ui(vec2((ui.available_width() - tools).max(60.), 32.), |ui| {
                        ui.label(RichText::new("只读").small().color(brand::accent(ui)));
                        ui.add(Label::new(RichText::new(&title).strong()).truncate())
                            .on_hover_text(&title);
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        refresh = ui
                            .button("刷新")
                            .on_hover_text("重新读取当前分区")
                            .clicked();
                        if panel.section == Definition {
                            if let Some(sql) = self
                                .grid
                                .rows
                                .first()
                                .and_then(|r| r.first())
                                .and_then(Option::as_ref)
                                && ui
                                    .button(if engine == MongoDB {
                                        "复制 JSON"
                                    } else {
                                        "复制 DDL"
                                    })
                                    .clicked()
                            {
                                ui.ctx().copy_text(sql.clone());
                            }
                        } else if workspace::search_field(
                            ui,
                            &mut panel.search,
                            "搜索名称、值或说明",
                        )
                        .changed()
                        {
                            panel.filter(&self.grid);
                            self.reset_scroll = true;
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    for &part in sections(engine) {
                        if ui
                            .selectable_label(panel.section == part, part.label(engine))
                            .clicked()
                            && panel.section != part
                        {
                            panel.section = part;
                            panel.search.clear();
                            refresh = true;
                        }
                    }
                    if self.grid.limited {
                        ui.colored_label(ui.visuals().warn_fg_color, "已截断");
                    }
                    if panel.section == Storage {
                        ui.weak("蓝色为表级配置").on_hover_text(
                            "默认值取自当前会话的重置值或固定默认值。NULL 表示未设置或不可用。",
                        );
                    }
                });
                if refresh {
                    self.load_settings(rt, ui.ctx());
                    return;
                }
                if self.job.is_some() {
                    ui.spinner();
                    return;
                }
                if !self.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.error);
                    return;
                }
                let section = panel.section;
                if self.grid.rows.is_empty() {
                    ui.weak(match section {
                        Tags => "无子表标签值。超级表的标签定义见「字段」。",
                        Indexes if engine == ClickHouse => {
                            "没有跳数索引，主键可在「键与设置」查看。"
                        }
                        Basic | Definition => "未找到对象，请刷新目录或检查权限。",
                        _ => "当前对象没有可显示的配置。",
                    });
                } else if section == Definition {
                    if engine == Postgres {
                        ui.weak("根据系统目录重建，仅供参考。序列、权限、触发器等可能未包含。");
                    }
                    ui.separator();
                    ScrollArea::both().show(ui, |ui| {
                        let sql = self.grid.rows[0][0].as_deref().unwrap_or_default();
                        ui.add(
                            Label::new(RichText::new(sql).monospace())
                                .extend()
                                .selectable(true),
                        );
                    });
                } else if panel.visible.is_empty() {
                    ui.weak("没有匹配项");
                } else {
                    ui.push_id(section, |ui| workspace::render_result(ui, self));
                }
            });
    }
}

impl Panel {
    pub(super) fn prepare(&mut self, engine: config::Engine, grid: &mut Grid) {
        if engine != MongoDB && matches!(self.section, Basic | Stats | Keys) && grid.rows.len() == 1
        {
            let keys = std::mem::replace(&mut grid.cols, vec!["属性".into(), "值".into()]);
            grid.rows = keys
                .into_iter()
                .zip(grid.rows.pop().unwrap())
                .map(|(k, v)| vec![Some(k), v])
                .collect();
        } else if self.section == Storage {
            grid.cols.push("说明".into());
            for row in &mut grid.rows {
                row.push(Some(note(row).to_owned()));
            }
        }
        self.filter(grid);
    }

    fn filter(&mut self, grid: &Grid) {
        let needle = self.search.trim().to_lowercase();
        self.visible = (0..grid.rows.len())
            .filter(|&i| {
                let row = &grid.rows[i];
                needle.is_empty()
                    || note(row).contains(&needle)
                    || row
                        .iter()
                        .flatten()
                        .any(|v| v.to_lowercase().contains(&needle))
            })
            .collect();
    }

    pub(super) fn highlight(&self, column: usize) -> bool {
        self.section == Storage && column == 1
    }
}

pub(super) fn note(row: &[Option<String>]) -> &'static str {
    let name = row.first().and_then(Option::as_deref).unwrap_or_default();
    match name {
        "fillfactor" => "页填充率（%），为更新预留空间",
        "autovacuum_enabled" => "是否允许自动清理和分析",
        "autovacuum_vacuum_scale_factor" => "按表行数计算清理阈值的比例",
        "autovacuum_analyze_scale_factor" => "按表行数计算分析阈值的比例",
        "autovacuum_vacuum_threshold" => "触发自动清理的基础行数",
        "autovacuum_analyze_threshold" => "触发自动分析的基础行数",
        "autovacuum_vacuum_insert_threshold" => "插入触发清理的基础行数",
        "autovacuum_vacuum_insert_scale_factor" => "插入触发清理的比例系数",
        "autovacuum_freeze_max_age" => "强制冻结的事务年龄上限",
        "autovacuum_multixact_freeze_max_age" => "强制冻结的多事务年龄上限",
        "autovacuum_vacuum_cost_delay" => "达到成本上限后暂停的毫秒数",
        "autovacuum_vacuum_cost_limit" => "自动清理成本上限",
        "ttl" => "表的生存时间（天）",
        "stable_name" => "所属超级表",
        "capped" => "是否为固定大小集合",
        "max" => "固定集合的最大文档数",
        "size" => "大小（字节）",
        "validator" => "文档写入时的验证规则",
        "validationLevel" => "文档验证范围",
        "validationAction" => "验证失败时的处理方式",
        _ => "",
    }
}

#[test]
fn settings_tabs_are_scoped_and_do_not_replace_queries() {
    let c = Context::default();
    let mut app = App::new(&c);
    // An empty database is rejected before any network access.
    let p = Postgres.new_profile();
    app.open(p.clone(), None);
    app.tabs[0].sql = "SELECT 42".into();
    for schema in ["public", "audit", "public"] {
        app.open_settings(&c, &p, (schema.into(), "events".into()), "表设置");
    }
    assert_eq!(app.tabs.len(), 3);
    assert_eq!(app.idx, 1);
    assert_eq!(app.tabs[0].sql, "SELECT 42");
    let t = &app.tabs[1];
    assert!(t.settings.is_some() && t.sql.is_empty() && t.record.is_none());
    assert!(t.grid.target.is_none() && t.page.is_none());
}

#[test]
fn settings_grid_preserves_values_and_filters_descriptions_after_refresh() {
    let mut panel = Panel {
        section: Storage,
        search: "清理".into(),
        visible: vec![],
    };
    let mut grid = Grid::default();
    grid.cols = vec!["参数名称".into(), "表级配置".into()];
    grid.rows = vec![
        vec![Some("fillfactor".into()), Some("80".into())],
        vec![Some("autovacuum_vacuum_scale_factor".into()), None],
    ];
    panel.prepare(Postgres, &mut grid);
    assert_eq!(panel.visible, [1]);
    assert_eq!(grid.cols[2], "说明");
    assert_eq!(grid.rows[0][1].as_deref(), Some("80"));
    assert!(grid.rows[1][1].is_none());
    panel.section = Basic;
    panel.search.clear();
    grid.cols = vec!["Schema".into(), "名称".into()];
    grid.rows = vec![vec![Some("public".into()), Some("events".into())]];
    panel.prepare(Postgres, &mut grid);
    assert_eq!(grid.cols, ["属性", "值"]);
    assert_eq!(panel.visible, [0, 1]);
    assert_eq!(grid.rows[1][1].as_deref(), Some("events"));
    panel.prepare(MongoDB, &mut grid);
    assert_eq!(grid.rows.len(), 2);
}

#[test]
fn settings_controls_fit_narrow_scaled_windows_and_ignore_query_shortcuts() {
    let ctx = Context::default();
    let mut app = App::new(&ctx);
    let p = Postgres.new_profile();
    app.active = Some(p.clone());
    app.open_settings(
        &ctx,
        &p,
        ("public".into(), "设备运行状态明细".repeat(8)),
        "表设置",
    );
    let tab = &mut app.tabs[0];
    tab.job = None;
    tab.settings.as_mut().unwrap().section = Storage;
    let modifiers = Modifiers {
        ctrl: cfg!(target_os = "windows"),
        mac_cmd: cfg!(target_os = "macos"),
        command: true,
        ..Default::default()
    };
    // Minimum window minus the widest connection sidebar.
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(900. - 380., 600.));
    for scale in [1., 1.25, 1.5] {
        let mut input = RawInput {
            screen_rect: Some(screen),
            modifiers,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        for key in [Key::S, Key::Enter] {
            input.events.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            });
        }
        let frame = ctx.run(input, |c| {
            app.favorite_keys(c);
            CentralPanel::default().show(c, |ui| app.center(ui));
        });
        assert!(!app.favorites.visible());
        assert!(app.tabs[0].job.is_none() && app.tabs[0].record.is_none());
        for label in ["刷新", "搜索名称、值或说明", "存储参数", "DDL"] {
            assert!(frame.shapes.iter().any(|s| matches!(&s.shape,
                Shape::Text(t) if t.galley.text()==label && screen.contains_rect(t.visual_bounding_rect())
            )), "{label} outside the window at {scale}x");
        }
    }
}
