use super::*;
use Group::*;
use mcp::{Group, Permissions};

#[derive(Clone, Copy)]
enum Sheet {
    Details(Group),
    Preview,
    Review,
}

pub struct Dialog {
    original: Permissions,
    // None keeps the exact legacy grants, including different rights per tool.
    selected: [Option<bool>; 5],
    sheet: Option<Sheet>,
    error: String,
}

impl Dialog {
    pub fn new(original: Permissions) -> Self {
        Self {
            original,
            selected: Group::ALL.map(|g| g.state(original)),
            sheet: None,
            error: String::new(),
        }
    }
    fn draft(&self) -> Permissions {
        let mut p = self.original;
        for (g, value) in Group::ALL.into_iter().zip(self.selected) {
            if let Some(on) = value
                && g.state(self.original) != value
            {
                g.set(&mut p, on);
            }
        }
        p
    }
    fn toggle(&mut self, i: usize) {
        self.selected[i] = match self.selected[i] {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) if Group::ALL[i].state(self.original).is_none() => None,
            Some(false) => Some(true),
        }
    }
    fn reset(&mut self) {
        self.selected = Group::ALL.map(|g| g.state(Permissions::read_only()));
    }
    fn expands(&self, p: Permissions) -> bool {
        Group::ALL.into_iter().any(|g| g.expands(self.original, p))
    }
}

#[test]
fn grouped_legacy_changes_are_explicit() {
    let p = Permissions {
        ddl: true,
        insert: true,
        ..Default::default()
    };
    let mut dialog = Dialog::new(p);
    assert!(dialog.draft() == p);
    assert_eq!(dialog.selected, [None, None, None, Some(true), Some(false)]);
    for i in 0..3 {
        dialog.toggle(i);
        assert!(dialog.expands(dialog.draft()));
        dialog.toggle(i);
        assert!(!dialog.expands(dialog.draft()));
        assert!(dialog.draft().database());
        dialog.toggle(i);
        assert!(dialog.draft() == p);
    }
    dialog.toggle(3);
    let changed = dialog.draft();
    assert!(
        !changed.database() && changed.ddl && !changed.sql_ddl && changed.insert && !changed.update
    );
    dialog.reset();
    assert!(dialog.expands(dialog.draft()));
    assert!(!dialog.draft().writable() && dialog.draft().mongo_query && dialog.draft().sql_query);
}

fn title(g: Group) -> &'static str {
    match g {
        Read => "查询数据",
        Write => "修改数据",
        Structure => "修改结构",
        Database => "创建和删除数据库",
        Access => "管理表权限",
    }
}
fn note(g: Group) -> &'static str {
    match g {
        Read => "查看共享连接、表结构和数据，支持批量查询与聚合。",
        Write => "新增、修改或删除记录，支持批量操作。",
        Structure => "创建、修改或删除表、集合和索引，也可清空表。",
        Database => "在同一实例创建数据库，或永久删除当前共享库。",
        Access => "仅限 PostgreSQL，可授予或撤销表的访问权限。",
    }
}
fn details(g: Group) -> (&'static str, &'static str, &'static str) {
    match g {
        Read => (
            "查看连接、字段、索引、统计及查询计划，执行共享的只读收藏、原生 SQL 查询和 MongoDB 同库关联。",
            "不能写入、授权、查看密码或访问未共享库。",
            "原生查询可读取当前库内账号有权访问的对象，不受侧栏已加载目录限制。",
        ),
        Write => (
            "插入、更新、删除记录和文档，支持批量写入及按条件新增或更新。",
            "不能清空表（TRUNCATE）或删表。读取其他表、返回写入内容、findAndModify 和 $merge 还需查询权限。",
            "批量删除可能匹配全部记录。关闭此项后，修改结构和删库操作仍可能删除数据。",
        ),
        Structure => (
            "包括增删列、约束、条件索引、普通视图、集合验证规则和 TTL 索引。创建含查询的视图还需查询权限。",
            "不含直接增删改记录、创建或删除数据库、管理表权限。MongoDB 的 $out 还需查询数据和修改数据。",
            "删除表、集合或列以及清空表会丢失数据。即使未开启修改数据，TTL 索引也可自动删除过期数据。",
        ),
        Database => (
            "在同一实例建库。删除时须指定当前共享库的完整库名，禁止删除系统库。",
            "不能主动切库、访问未共享库或管理实例。新库不会自动共享。MongoDB 不支持单独建空库。",
            "删库会永久删除库内所有数据。这项授权与修改结构相互独立。",
        ),
        Access => (
            "授予或撤销当前 PostgreSQL 库的表权限，受连接账号自身权限限制。",
            "不含创建用户、角色管理或跨库授权，也不能修改 OCE 的 MCP 设置。",
            "关闭此项不会撤销已授予的数据库权限。",
        ),
    }
}

fn warning(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        ui.visuals().warn_fg_color
    } else {
        Color32::from_rgb(154, 79, 10)
    }
}

impl Dialog {
    fn row(&mut self, ui: &mut Ui, i: usize, g: Group) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 71.), Sense::hover());
        let (body, info) = r.split_left_right_at_x(r.right() - 43.);
        let hit = ui
            .interact(body, ui.id().with(("grant", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if hit.clicked() {
            self.toggle(i);
        }
        let state = self.selected[i];
        hit.widget_info(|| {
            WidgetInfo::selected(WidgetType::Checkbox, true, state == Some(true), title(g))
        });
        let help = ui
            .interact(info, ui.id().with(("scope", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if help.clicked() {
            self.sheet = Some(Sheet::Details(g));
        }
        let p = ui.painter();
        let muted = brand::muted(ui);
        let accent = brand::accent(ui);
        let mut radius = CornerRadius::ZERO;
        if i == 0 {
            radius.nw = 11;
            radius.ne = 11;
        }
        if i == 4 {
            radius.sw = 11;
            radius.se = 11;
        }
        if state != Some(false) || hit.hovered() {
            p.rect_filled(
                r,
                radius,
                accent.gamma_multiply(if hit.hovered() { 0.115 } else { 0.075 }),
            );
        }
        if i > 0 {
            p.hline(
                (r.left() + 44.)..=(r.right() - 16.),
                r.top(),
                Stroke::new(1.0_f32, muted.gamma_multiply(0.15)),
            );
        }
        let mid = r.min + vec2(23., 24.);
        if let Some(on) = state {
            integration::draw_check(p, mid, on, true, muted);
        } else {
            p.rect_filled(Rect::from_center_size(mid, Vec2::splat(16.)), 5., BLUE);
            p.hline(
                mid.x - 4.0..=mid.x + 4.,
                mid.y,
                Stroke::new(2.0_f32, Color32::WHITE),
            );
        }
        let ink = if state == Some(false) {
            ui.visuals().strong_text_color()
        } else {
            accent
        };
        let heading = p.text(
            r.min + vec2(44., 24.),
            Align2::LEFT_CENTER,
            title(g),
            FontId::proportional(15.),
            ink,
        );
        if state.is_none() {
            p.text(
                heading.right_center() + vec2(12., 0.),
                Align2::LEFT_CENTER,
                "部分开启 · 保留原授权",
                FontId::proportional(12.),
                accent,
            );
        }
        let granted;
        let description = if state.is_none() {
            let labels = g
                .parts(self.original)
                .into_iter()
                .filter_map(|(label, on)| on.then_some(label))
                .collect::<Vec<_>>();
            let list = labels.join("、");
            granted = if list.chars().count() <= 26 {
                format!("仅允许{list}")
            } else {
                format!("仅允许{}等 {} 项，点右侧查看详情", labels[0], labels.len())
            };
            &granted
        } else {
            note(g)
        };
        p.text(
            r.min + vec2(44., 48.),
            Align2::LEFT_CENTER,
            description,
            FontId::proportional(13.),
            muted,
        );
        let c = info.center();
        let color = if help.hovered() { accent } else { muted };
        p.circle_stroke(c, 7., Stroke::new(1.2_f32, color));
        p.circle_filled(c - vec2(0., 3.), 1., color);
        p.vline(c.x, c.y - 0.5..=c.y + 3.5, Stroke::new(1.5_f32, color));
        help.on_hover_text("查看权限范围");
    }

    fn save(&mut self, bridge: &mcp::Bridge) -> bool {
        let p = self.draft();
        if p == self.original {
            return true;
        }
        if let Err(e) = bridge.save_permissions(p) {
            self.error = format!("权限未保存。{e}");
            self.sheet = None;
            return false;
        }
        true
    }
    pub fn show(&mut self, c: &Context, bridge: &mcp::Bridge) -> bool {
        let frame = Frame::window(&c.style())
            .inner_margin(22)
            .corner_radius(16.);
        let modal = Modal::new(Id::new("mcp-permissions"))
            .frame(frame)
            .show(c, |ui| self.contents(ui, bridge));
        if let Some(sheet) = self.sheet {
            return self.overlay(c, bridge, sheet);
        }
        modal.inner || modal.should_close()
    }

    fn contents(&mut self, ui: &mut Ui, bridge: &mcp::Bridge) -> bool {
        ui.set_width(480.);
        let muted = brand::muted(ui);
        ui.spacing_mut().item_spacing.y = 10.;
        ui.horizontal(|ui| {
            ui.label(RichText::new("MCP 权限").size(20.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("恢复默认").clicked() {
                    self.reset();
                }
            });
        });
        ui.label(RichText::new("适用于所有 MCP 客户端及当前和今后共享的数据库。\n结构化工具、原生 SQL 和 MongoDB 原生命令共用以下权限。").size(13.).color(muted));
        let fill = if ui.visuals().dark_mode {
            ui.visuals().faint_bg_color
        } else {
            Color32::WHITE
        };
        Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, muted.gamma_multiply(0.2)))
            .corner_radius(12.)
            .show(ui, |ui| {
                ui.set_width(478.);
                ScrollArea::vertical()
                    .max_height((ui.ctx().screen_rect().height() - 250.).max(130.))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.;
                        for (i, g) in Group::ALL.into_iter().enumerate() {
                            self.row(ui, i, g);
                        }
                    });
            });
        let p = self.draft();
        let summary = if p.database() {
            "可永久删除当前共享库"
        } else if p.ddl || p.sql_ddl {
            "可清空表或删除表、集合"
        } else if p.mongo_ddl {
            "可删除集合及设置自动过期"
        } else if p.sql_dcl {
            "可改变其他账号的表权限"
        } else if p.delete || p.sql_dml || p.mongo_write {
            "可批量修改或删除记录"
        } else if p.writable() {
            "允许写入数据"
        } else if Read.state(p) == Some(false) {
            "已禁止所有数据库操作"
        } else {
            "仅允许查询"
        };
        ui.horizontal(|ui| {
            ui.colored_label(if p.writable() { warning(ui) } else { muted }, summary);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        Button::new(
                            RichText::new("查看可执行操作  ›")
                                .size(13.)
                                .color(brand::accent(ui)),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    self.sheet = Some(Sheet::Preview);
                }
            });
        });
        ui.separator();
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        let count = Group::ALL
            .into_iter()
            .filter(|g| g.state(self.original) != g.state(p))
            .count();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if count == 0 {
                    "无待更改项".into()
                } else {
                    format!("{count} 项待更改")
                })
                .size(13.)
                .color(muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let review = self.expands(p);
                if primary(
                    ui,
                    if review {
                        "核对授权"
                    } else {
                        "保存权限"
                    },
                )
                .clicked()
                {
                    if review {
                        self.sheet = Some(Sheet::Review);
                    } else {
                        return self.save(bridge);
                    }
                }
                ui.button("取消").clicked()
            })
            .inner
        })
        .inner
    }

    fn overlay(&mut self, c: &Context, bridge: &mcp::Bridge, sheet: Sheet) -> bool {
        let p = self.draft();
        let frame = Frame::window(&c.style())
            .inner_margin(20)
            .corner_radius(15.);
        let heading = match sheet {
            Sheet::Details(g) => title(g),
            Sheet::Preview => "按当前勾选可执行的操作",
            Sheet::Review => "核对授权变更",
        };
        let more = Modal::new(Id::new(("mcp-grant-details", heading)))
            .frame(frame)
            .show(c, |ui| {
                ui.set_width(404.);
                ui.spacing_mut().item_spacing.y = 9.;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(heading).size(17.).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("关闭").clicked() {
                            self.sheet = None;
                        }
                    });
                });
                ScrollArea::vertical()
                    .id_salt(heading)
                    .max_height((c.screen_rect().height() - 185.).max(125.))
                    .show(ui, |ui| self.sheet_contents(ui, sheet, p));
                if matches!(sheet, Sheet::Review) {
                    ui.separator();
                    return ui
                        .with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if primary(ui, "确认并保存").clicked() {
                                return self.save(bridge);
                            }
                            if ui.button("返回").clicked() {
                                self.sheet = None;
                            }
                            false
                        })
                        .inner;
                }
                false
            });
        if more.should_close() {
            self.sheet = None;
        }
        more.inner
    }
    fn sheet_contents(&self, ui: &mut Ui, sheet: Sheet, p: Permissions) {
        match sheet {
            Sheet::Details(g) => {
                let (yes, no, risk) = details(g);
                let parts = g.parts(p);
                let allowed = parts
                    .iter()
                    .filter_map(|(s, v)| v.then_some(*s))
                    .collect::<Vec<_>>();
                ui.colored_label(brand::accent(ui), "当前选择");
                ui.label(if allowed.is_empty() {
                    "未开启".into()
                } else {
                    allowed.join("、")
                });
                if g.state(p).is_none() {
                    ui.label(
                        "部分开启沿用旧版权限。点击该行可依次选择全部开启、全部关闭或保留原授权。",
                    );
                }
                for (key, v) in [("全部开启后允许", yes), ("单独开启时的限制", no)] {
                    ui.colored_label(brand::accent(ui), key);
                    ui.label(v);
                }
                ui.colored_label(warning(ui), risk);
            }
            Sheet::Preview => preview(ui, p),
            Sheet::Review => {
                ui.label("全部客户端对所有共享库使用同一组权限。");
                for g in Group::ALL {
                    let previous = g.parts(self.original);
                    let next = g.parts(p);
                    if previous == next {
                        continue;
                    }
                    ui.colored_label(brand::accent(ui), title(g));
                    let add = g.expands(self.original, p);
                    let changed = previous
                        .iter()
                        .zip(&next)
                        .filter_map(|(a, b)| (a.1 != b.1).then_some(b.0))
                        .collect::<Vec<_>>();
                    ui.label(format!(
                        "{}{}",
                        if add {
                            "新增授权 · "
                        } else {
                            "关闭授权 · "
                        },
                        changed.join("、")
                    ));
                    if add {
                        ui.colored_label(warning(ui), details(g).2);
                    }
                }
            }
        }
    }
}

fn preview(ui: &mut Ui, p: Permissions) {
    ui.label(
        RichText::new("仅显示 MCP 授权，实际操作还受数据库类型和账号权限限制。")
            .size(13.)
            .color(brand::muted(ui)),
    );
    ui.spacing_mut().item_spacing.y = 5.;
    for g in Group::ALL {
        match g.state(p) {
            Some(on) => {
                let name = match g {
                    Read => "查看连接、结构、原生查询与聚合",
                    Write => "新增、更新、批量删除记录",
                    Structure => "条件索引、清空及删除表或集合",
                    _ => title(g),
                };
                preview_row(ui, name, if on { "允许" } else { "未开启" });
            }
            None => {
                ui.colored_label(brand::accent(ui), format!("{} · 部分开启", title(g)));
                for (name, allowed) in g.parts(p) {
                    preview_row(ui, name, if allowed { "允许" } else { "未开启" });
                }
            }
        }
    }
    ui.colored_label(brand::accent(ui), "组合操作");
    for (name, requirements) in [
        (
            "写入并返回记录",
            &[(p.sql_query, "查询数据"), (p.sql_dml, "修改数据")][..],
        ),
        (
            "创建含查询的视图",
            &[(p.sql_query, "查询数据"), (p.sql_ddl, "修改结构")][..],
        ),
        (
            "findAndModify、$merge",
            &[(p.mongo_query, "查询数据"), (p.mongo_write, "修改数据")][..],
        ),
        (
            "$out 替换集合",
            &[
                (p.mongo_query, "查询数据"),
                (p.mongo_write, "修改数据"),
                (p.mongo_ddl, "修改结构"),
            ][..],
        ),
    ] {
        let missing = requirements
            .iter()
            .filter_map(|(ok, s)| (!*ok).then_some(*s))
            .collect::<Vec<_>>();
        if missing.is_empty() {
            preview_row(ui, name, "允许");
        } else {
            preview_row(ui, name, &format!("还需{}", missing.join("、")));
        }
    }
    preview_row(ui, "主动切库、访问未共享库", "超出范围");
    preview_row(ui, "管理用户或实例", "超出范围");
}
fn preview_row(ui: &mut Ui, name: &str, status: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).size(13.));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(status).size(13.).color(if status == "允许" {
                brand::accent(ui)
            } else {
                brand::muted(ui)
            }));
        });
    });
}
