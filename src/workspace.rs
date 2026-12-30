use super::*;

pub fn after_close(active: usize, closed: usize, remaining: usize) -> usize {
    (active - usize::from(closed < active)).min(remaining.saturating_sub(1))
}
pub fn column_widths(grid: &Grid) -> Vec<f32> {
    grid.cols
        .iter()
        .enumerate()
        .map(|(i, col)| {
            let estimate = |s: &str| {
                s.chars()
                    .take(48)
                    .map(|c| if c.is_ascii() { 8. } else { 14. })
                    .sum::<f32>()
            };
            let content = grid
                .rows
                .iter()
                .take(32)
                .filter_map(|r| r.get(i))
                .map(|v| estimate(v.as_deref().unwrap_or("NULL")))
                .fold(estimate(col), f32::max);
            (content + 30.).clamp(84., 360.)
        })
        .collect()
}
#[test]
fn closing_an_earlier_tab_preserves_the_current_query() {
    assert_eq!(after_close(2, 0, 3), 1);
    assert_eq!(after_close(1, 2, 2), 1);
    assert_eq!(after_close(2, 2, 2), 1);
    assert_eq!(after_close(0, 0, 0), 0);
}
#[test]
fn narrow_and_wide_columns() {
    let mut g = Grid::default();
    g.cols = vec!["id".into(), "name".into(), "body".into()];
    g.rows.push(vec![
        Some("1".into()),
        Some("很长的设备编号和设备名".into()),
        Some("x".repeat(1000)),
    ]);
    let w = column_widths(&g);
    assert!(w[0] < 100. && w[1] > w[0] && w[2] > w[1] && w[2] <= 360.);
}

// Clip within a single line so long object names never push adjacent controls away.
pub fn caption(ui: &Ui, rect: Rect, text: &str, color: Color32, size: f32) {
    let galley = ui.painter().layout(
        text.into(),
        FontId::proportional(size),
        color,
        f32::INFINITY,
    );
    ui.painter().with_clip_rect(rect).galley(
        rect.left_center() - vec2(0., galley.size().y / 2.),
        galley,
        color,
    );
}

pub struct RowAction {
    pub select: bool,
    pub action: bool,
    pub edit: bool,
}
pub fn connection_group(
    ui: &mut Ui,
    brand: &brand::Brand,
    engine: config::Engine,
    total: usize,
    online: usize,
    current: bool,
    expanded: bool,
) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    let muted = brand::muted(ui);
    let accent = brand::accent(ui);
    let paint = ui.painter();
    if (current && !expanded) || r.hovered() {
        paint.rect_filled(
            rect,
            7.,
            accent.gamma_multiply(if current { 0.1 } else { 0.055 }),
        );
    }
    let mid = rect.left_center();
    let arrow = mid + vec2(12., 0.);
    let dir = if expanded {
        vec2(0., 3.5)
    } else {
        vec2(3.5, 0.)
    };
    let side = dir.rot90();
    paint.line(
        vec![
            arrow - dir * 0.5 - side,
            arrow + dir * 0.5,
            arrow - dir * 0.5 + side,
        ],
        Stroke::new(1.5_f32, muted),
    );
    brand.logo(engine, 19.).paint_at(
        ui,
        Rect::from_center_size(mid + vec2(35., 0.), Vec2::splat(19.)),
    );
    let count = if online == 0 {
        total.to_string()
    } else {
        format!("{online}/{total}")
    };
    let text = paint.layout_no_wrap(
        count,
        FontId::proportional(12.),
        if online > 0 { accent } else { muted },
    );
    let badge = Rect::from_center_size(
        rect.right_center() - vec2(8. + (text.size().x + 14.) / 2., 0.),
        vec2(text.size().x + 14., 21.),
    );
    paint.rect_filled(
        badge,
        7.,
        if online > 0 { accent } else { muted }.gamma_multiply(0.1),
    );
    paint.galley(badge.center() - text.size() / 2., text, muted);
    let mut title = rect;
    title.min.x += 54.;
    title.max.x = badge.left() - 4.;
    caption(
        ui,
        title,
        engine.title(),
        if current {
            accent
        } else {
            ui.visuals().text_color()
        },
        13.,
    );
    r.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{} · 共 {total} 个连接，{online} 个已连接",
            engine.title()
        ))
        .clicked()
}

pub fn connection(
    ui: &mut Ui,
    p: &Profile,
    selected: bool,
    status: sessions::Status,
    shared: bool,
    last: bool,
) -> RowAction {
    use sessions::Status::*;
    let blue = brand::accent(ui);
    let muted = brand::muted(ui);
    let green = if ui.visuals().dark_mode {
        Color32::from_rgb(69, 214, 160)
    } else {
        Color32::from_rgb(9, 132, 94)
    };
    let (text, color, action) = match status {
        Online => ("已连接", green, "断开"),
        Connecting => ("连接中", blue, "取消"),
        Failed => ("连接失败", ui.visuals().error_fg_color, "重试"),
        Offline => ("未连接", muted, "连接"),
    };
    let show_db = status == Online && !p.db.is_empty();
    let height = if show_db { 68. } else { 48. };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let (body, controls) = rect.split_left_right_at_x(rect.right() - 78.);
    let mut controls = controls;
    controls.max.y = controls.min.y + 48.;
    let (button, menu) = controls.split_left_right_at_x(controls.left() + 46.);
    let interact = |area, key| {
        ui.interact(area, ui.id().with((&p.id, key)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
    };
    let row = interact(body, "select");
    let toggle = interact(button, "toggle");
    let dots = interact(menu, "edit");
    let level = ui
        .ctx()
        .animate_bool_with_time(row.id.with("active"), selected, 0.14);
    let paint = ui.painter();
    let background = ui.visuals().panel_fill;
    paint.rect(
        rect,
        8.,
        muted
            .gamma_multiply(if row.hovered() { 0.08 } else { 0. })
            .lerp_to_gamma(
                background.lerp_to_gamma(blue, if row.hovered() { 0.06 } else { 0.02 }),
                level,
            ),
        Stroke::new(1_f32, blue.gamma_multiply(0.26 * level)),
        StrokeKind::Inside,
    );
    let guide = Stroke::new(1_f32, muted.gamma_multiply(0.2));
    let x = rect.left() + 12.;
    let y = rect.top() + 16.;
    paint.vline(
        x,
        rect.top() - 2. ..=if last { y } else { rect.bottom() },
        guide,
    );
    paint.hline(x..=x + 9., y, guide);
    let inset = 28.;
    let mut title = body;
    title.min += vec2(inset, 5.);
    title.max.y = title.min.y + 22.;
    title.max.x -= 4.;
    caption(ui, title, &p.name, ui.visuals().strong_text_color(), 14.);
    let dot = body.left_top() + vec2(inset + 4., 34.);
    paint.circle_filled(dot, 3.5, color);
    let mut info = body;
    info.min = dot + vec2(9., -10.);
    info.max.x -= 4.;
    info.max.y = dot.y + 10.;
    caption(ui, info, text, color, 12.);
    if show_db {
        let mut database = info.translate(vec2(0., 19.));
        database.max.x = rect.right() - 9.;
        if shared {
            let chip = Rect::from_center_size(rect.right_bottom() - vec2(39., 15.), vec2(62., 22.));
            database.max.x = chip.left() - 4.;
            paint.rect_filled(chip, 6., green.gamma_multiply(0.12));
            paint.circle_filled(chip.left_center() + vec2(12., 0.), 3., green);
            paint.text(
                chip.center() + vec2(6., 0.),
                Align2::CENTER_CENTER,
                "MCP",
                FontId::proportional(12.),
                green,
            );
            ui.interact(chip, ui.id().with((&p.id, "mcp-status")), Sense::hover())
                .on_hover_text(
                    "此库已共享。读写范围由设置中的「MCP 权限」控制。断开连接可停止共享。",
                );
        }
        caption(ui, database, &p.db, muted, 13.);
    }
    let hovered = row.hovered() || toggle.hovered() || dots.hovered();
    let tone = if status == Online {
        if toggle.hovered() {
            ui.visuals().error_fg_color
        } else {
            muted
        }
    } else if status == Offline && !hovered && !selected {
        muted
    } else {
        blue
    };
    let pill = Rect::from_center_size(button.center(), vec2(43., 26.));
    paint.rect_filled(
        pill,
        7.,
        tone.gamma_multiply(if toggle.hovered() {
            0.14
        } else if status == Online || (status == Offline && !hovered && !selected) {
            0.
        } else {
            0.09
        }),
    );
    paint.text(
        pill.center(),
        Align2::CENTER_CENTER,
        action,
        FontId::proportional(13.),
        tone,
    );
    if dots.hovered() {
        paint.rect_filled(menu.shrink2(vec2(3., 14.)), 6., blue.gamma_multiply(0.12));
    }
    for dx in [-5., 0., 5.] {
        paint.circle_filled(menu.center() + vec2(dx, 0.), 1.4, muted);
    }
    let tip = match status {
        Online => "已通过连接验证，查询时按需建连。点击切换",
        Offline => "双击连接",
        Connecting => "正在验证连接",
        Failed => "双击重试",
    };
    let row = row.on_hover_text(format!(
        "{}  ·  {} / {}\n{tip}",
        p.name,
        p.addresses(),
        p.db
    ));
    RowAction {
        select: match status {
            Offline | Failed => row.double_clicked(),
            Online | Connecting => row.clicked(),
        },
        action: toggle
            .on_hover_text(format!("{action} · {}", p.name))
            .clicked(),
        edit: dots.on_hover_text("编辑连接").clicked(),
    }
}
fn arc(ui: &Ui, center: Pos2, stroke: Stroke, start: f32, end: f32) {
    ui.painter().line(
        (0..=24)
            .map(|i| center + Vec2::angled(lerp(start..=end, i as f32 / 24.)) * 6.5)
            .collect(),
        stroke,
    );
}
pub fn database_icon(ui: &Ui, m: Pos2) {
    let stroke = Stroke::new(1.5_f32, brand::muted(ui));
    let p = ui.painter();
    p.add(Shape::ellipse_stroke(
        m - vec2(0., 5.),
        vec2(6., 2.5),
        stroke,
    ));
    for dx in [-6., 6.] {
        p.line_segment([m + vec2(dx, -5.), m + vec2(dx, 5.)], stroke);
    }
    for dy in [0., 5.] {
        p.line(
            vec![
                m + vec2(-6., dy),
                m + vec2(-3., dy + 2.),
                m + vec2(3., dy + 2.),
                m + vec2(6., dy),
            ],
            stroke,
        );
    }
}
pub fn tools(ui: &mut Ui, name: &str, browsing: bool, pending: bool) -> (bool, bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let (db, refresh) = r.split_left_right_at_x(r.right() - 33.);
    let action = |rect: Rect, tip: &str| {
        let button = ui
            .interact(rect, ui.id().with(tip), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if button.hovered() {
            ui.painter()
                .rect_filled(rect, 7., brand::accent(ui).gamma_multiply(0.10));
        }
        button.on_hover_text(tip).clicked()
    };
    let choose = !name.is_empty()
        && !pending
        && action(
            db,
            if browsing {
                "返回当前数据库"
            } else {
                "切换数据库"
            },
        );
    let reload = action(
        refresh,
        if pending {
            "取消加载"
        } else {
            "刷新列表"
        },
    );
    let stroke = Stroke::new(1.5_f32, brand::muted(ui));
    let p = ui.painter();
    database_icon(ui, db.left_center() + vec2(12., 0.));
    let mut label = db;
    label.min.x += 27.;
    label.max.x -= 20.;
    caption(
        ui,
        label,
        if browsing {
            "双击选择数据库"
        } else {
            name
        },
        ui.visuals().strong_text_color(),
        14.,
    );
    if !name.is_empty() {
        let a = db.right_center() - vec2(11., 0.);
        let h = if browsing { -2. } else { 2. };
        p.line(
            vec![a + vec2(-4., -h), a + vec2(0., h), a + vec2(4., -h)],
            stroke,
        );
    }
    if pending {
        Spinner::new()
            .size(16.)
            .color(brand::accent(ui))
            .paint_at(ui, refresh.shrink(8.));
    } else {
        let f = refresh.center();
        arc(ui, f, stroke, -0.1, 5.5);
        p.line(
            vec![f + vec2(5., -9.), f + vec2(5., -4.), f + vec2(0., -4.)],
            stroke,
        );
    }
    (choose, reload)
}

pub fn search(ui: &mut Ui, filter: &mut String, browsing: bool) {
    search_field(
        ui,
        filter,
        if browsing {
            "搜索数据库"
        } else {
            "搜索对象"
        },
    );
}

pub fn search_field(ui: &mut Ui, filter: &mut String, hint: &str) -> Response {
    let w = ui.available_width();
    let slot = ui.painter().add(Shape::Noop);
    let r = ui.add(
        TextEdit::singleline(filter)
            .frame(false)
            .hint_text(hint)
            .vertical_align(Align::Center)
            .min_size(vec2(w, 32.))
            .desired_width(w - 40.)
            .margin(Margin {
                left: 30,
                right: 10,
                top: 0,
                bottom: 0,
            }),
    );
    let rect = r.rect
        + Margin {
            left: 30,
            right: 10,
            top: 0,
            bottom: 0,
        };
    ui.painter()
        .set(slot, Shape::rect_filled(rect, 7., ui.visuals().panel_fill));
    let color = if r.has_focus() {
        brand::accent(ui)
    } else {
        brand::muted(ui).gamma_multiply(0.14)
    };
    ui.painter()
        .rect_stroke(rect, 7., Stroke::new(1_f32, color), StrokeKind::Inside);
    let q = rect.left_center() + vec2(14., -1.);
    let s = Stroke::new(1.4_f32, brand::muted(ui));
    ui.painter().circle_stroke(q, 5., s);
    ui.painter()
        .line_segment([q + vec2(4., 4.), q + vec2(8., 8.)], s);
    r
}

pub enum CloseTabs {
    One(usize),
    Others(usize),
    All,
}

pub fn tabs(
    ui: &mut Ui,
    tabs: &[Tab],
    active: &mut Option<usize>,
    favorites: &mut favorites::Library,
) -> (Option<CloseTabs>, bool) {
    let mut close = None;
    let mut new = false;
    let strip = ScrollArea::horizontal()
        .id_salt("tabs")
        .max_width(ui.available_width() - 104.);
    strip.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (i, t) in tabs.iter().enumerate() {
                let selected = Some(i) == *active;
                let width = (ui
                    .painter()
                    .layout_no_wrap(t.title.clone(), FontId::proportional(14.), Color32::WHITE)
                    .size()
                    .x
                    + 88.)
                    .clamp(134., 264.);
                let (rect, _) = ui.allocate_exact_size(vec2(width, 38.), Sense::hover());
                let pill = rect.shrink2(vec2(0., 4.));
                let (body, x) = pill.split_left_right_at_x(pill.right() - 30.);
                let (body, star) = body.split_left_right_at_x(
                    body.right() - if t.settings.is_some() { 0. } else { 22. },
                );
                let tab = ui
                    .interact(body, ui.id().with(("tab", t.id)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let exit = ui
                    .interact(x, ui.id().with(("close", t.id)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let blue = brand::accent(ui);
                let k = ui
                    .ctx()
                    .animate_bool_with_time(tab.id.with("active"), selected, 0.14);
                let hover = tab.hovered() || exit.hovered();
                let fill = if hover {
                    blue.gamma_multiply(0.06)
                } else {
                    Color32::TRANSPARENT
                };
                ui.painter().rect(
                    pill,
                    7.,
                    fill.lerp_to_gamma(ui.visuals().panel_fill, k),
                    Stroke::new(1_f32, brand::muted(ui).gamma_multiply(k * 0.17)),
                    StrokeKind::Inside,
                );

                if t.settings.is_none() {
                    favorites.tab_star(ui, t, star, pill);
                }
                let color = if selected {
                    ui.visuals().text_color()
                } else {
                    brand::muted(ui)
                };
                let pos = body.left_center() + vec2(17., 0.);
                if t.table.is_empty() {
                    ui.painter().line(
                        vec![
                            pos + vec2(-6., -5.),
                            pos + vec2(-1., 0.),
                            pos + vec2(-6., 5.),
                        ],
                        Stroke::new(1.6_f32, color),
                    );
                    ui.painter()
                        .hline(pos.x..=pos.x + 7., pos.y + 5., Stroke::new(1.6_f32, color));
                } else {
                    brand::table_icon(ui, pos);
                }
                let mut title = body;
                title.min.x += 32.;
                caption(
                    ui,
                    title,
                    &tab_title(ui, &t.title, title.width() - 3.),
                    color,
                    14.,
                );
                if t.edit.dirty() && !exit.hovered() {
                    ui.painter().circle_filled(x.center(), 4., blue);
                } else if exit.hovered() {
                    ui.painter()
                        .rect_filled(x.shrink(5.), 5., blue.gamma_multiply(0.13));
                }
                for dy in [-4., 4.] {
                    if t.edit.dirty() && !exit.hovered() {
                        break;
                    }
                    let delta = vec2(4., dy);
                    ui.painter().line_segment(
                        [x.center() - delta, x.center() + delta],
                        Stroke::new(1.25_f32, brand::muted(ui)),
                    );
                }
                if exit.on_hover_text("关闭标签页").clicked() {
                    close = Some(CloseTabs::One(i))
                }
                if tab.clicked() || tab.secondary_clicked() {
                    *active = Some(i);
                }
                let menu = tab.id.with("close-menu");
                if tab.secondary_clicked() {
                    ui.memory_mut(|m| m.open_popup(menu));
                }
                if popup::popup_below_widget(
                    ui,
                    menu,
                    &tab,
                    popup::PopupCloseBehavior::CloseOnClick,
                    |ui| {
                        ui.set_min_width(142.);
                        ui.spacing_mut().item_spacing.y = 2.;
                        ui.spacing_mut().button_padding = vec2(10., 7.);
                        if ui.button("关闭当前窗口").clicked() {
                            close = Some(CloseTabs::One(i));
                        }
                        if ui
                            .add_enabled(tabs.len() > 1, Button::new("关闭其他窗口"))
                            .clicked()
                        {
                            close = Some(CloseTabs::Others(i));
                        }
                        ui.separator();
                        let danger = if ui.visuals().dark_mode {
                            Color32::from_rgb(180, 197, 222)
                        } else {
                            Color32::from_rgb(177, 38, 47)
                        };
                        if ui
                            .button(RichText::new("关闭全部窗口").color(danger))
                            .clicked()
                        {
                            close = Some(CloseTabs::All);
                        }
                    },
                )
                .is_none()
                {
                    tab.on_hover_text(format!(
                        "{} / {} / {}\n右击选择关闭方式",
                        t.p.name, t.p.db, t.title
                    ));
                }
                if selected {
                    let last = ui.id().with("last-tab");
                    if ui.data(|d| d.get_temp::<u64>(last)) != Some(t.id) {
                        ui.scroll_to_rect(rect.expand2(vec2(38., 0.)), None);
                        ui.data_mut(|d| d.insert_temp(last, t.id));
                    }
                }
            }
            new = active.is_some()
                && ui
                    .add_sized(
                        [32., 32.],
                        Button::new(RichText::new("＋").size(18.)).frame(false),
                    )
                    .on_hover_text("新建查询")
                    .clicked();
        });
    });
    (close, new)
}

const ROW_NUMBER: f32 = 46.;
const ROW_HEIGHT: f32 = 32.;
fn fit_columns(natural: &[f32], available: f32) -> Vec<f32> {
    if natural.is_empty() {
        return vec![];
    }
    let spare = (available - ROW_NUMBER - natural.iter().sum::<f32>()).max(0.);
    let extra = spare / natural.len() as f32;
    natural.iter().map(|width| width + extra).collect()
}

#[test]
fn fill_short_rows_and_scroll_wide_results() {
    assert_eq!(fit_columns(&[90., 110.], 446.), [190., 210.]);
    assert_eq!(fit_columns(&[84.], 646.), [600.]);
    assert_eq!(fit_columns(&[320., 280.], 400.), [320., 280.]);
    assert!(fit_columns(&[], 400.).is_empty());
}

pub fn connection_path(ui: &mut Ui, p: &Profile, table: Option<&str>, room: f32) {
    let table = table.filter(|name| !name.is_empty());
    let mut path = format!("{}  /  {}  /  {}", p.name, p.addresses(), p.db);
    if let Some(name) = table {
        path.push_str("  /  ");
        path.push_str(name);
    }
    let (mut remaining, response) = ui.allocate_exact_size(vec2(room, 26.), Sense::hover());
    let left = remaining.left();
    response.on_hover_text(path);
    let name = if room > 320. {
        if p.cluster.extra.is_empty() {
            format!("{}   ›   {}", p.name, p.host)
        } else {
            format!("{}   ›   {} 个节点", p.name, 1 + p.cluster.extra.len())
        }
    } else {
        p.name.clone()
    };
    let measure = |s: &str, size| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), FontId::proportional(size), Color32::WHITE)
            .size()
            .x
    };
    let muted = brand::muted(ui);
    if table.is_none() || room >= 180. {
        let width = measure(&name, 13.).min(room * if table.is_some() { 0.4 } else { 0.55 });
        let (prefix, rest) = remaining.split_left_right_at_x(remaining.left() + width);
        caption(ui, prefix, &fit_title(ui, &name, width, 13.), muted, 13.);
        remaining = rest;
    }
    for (index, label) in std::iter::once(p.db.as_str()).chain(table).enumerate() {
        if remaining.left() > left {
            remaining.min.x += 10.;
            caption(ui, remaining, "›", muted, 13.);
            remaining.min.x += 14.;
        }
        let width = if let Some(t) = table
            && index == 0
        {
            let available = (remaining.width() - 24.).max(0.);
            measure(label, 14.).min(available - measure(t, 14.).min(available * 0.55))
        } else {
            remaining.width()
        };
        let (segment, rest) = remaining.split_left_right_at_x(remaining.left() + width);
        caption(
            ui,
            segment,
            &tab_title(ui, label, width),
            ui.visuals().strong_text_color(),
            14.,
        );
        remaining = rest;
    }
}

pub fn numeric_columns(grid: &Grid) -> Vec<bool> {
    (0..grid.cols.len())
        .map(|j| {
            let mut values = grid
                .rows
                .iter()
                .filter_map(|row| row.get(j)?.as_deref())
                .peekable();
            values.peek().is_some() && values.all(|v| v.len() < 64 && v.parse::<f64>().is_ok())
        })
        .collect()
}
fn resize(widths: &mut [f32], col: usize, delta: f32) {
    widths[col] = (widths[col] + delta).clamp(76., 1200.);
}
#[test]
fn resize_moves_following_columns_without_changing_their_width() {
    let mut w = [100., 130.];
    resize(&mut w, 0, 20.);
    assert_eq!(w, [120., 130.]);
    resize(&mut w, 0, 70.);
    assert_eq!(w, [190., 130.]);
    resize(&mut w, 0, -90.);
    assert_eq!(w, [100., 130.]);
}

pub fn result(ui: &mut Ui, t: &mut Tab) {
    t.edit.frame_start();
    render_result(ui, t);
    t.edit.frame_end(ui, &t.grid);
    if t.p.engine != MongoDB {
        t.edit.redraw = None;
    }
}
pub(super) fn render_result(ui: &mut Ui, t: &mut Tab) {
    let settings = t.settings.as_ref();
    let reset_scroll = std::mem::take(&mut t.reset_scroll);
    if settings.is_none() && t.p.engine == MongoDB {
        t.documents
            .show(ui, &t.grid, t.id, reset_scroll, &mut t.edit);
        return;
    }
    let grid = &t.grid;
    let mut widths = if t.resized {
        t.widths.clone()
    } else {
        let available = ui.available_width();
        if settings.is_some()
            && let [key, value] = t.widths.as_slice()
        {
            // Leave spare space for long definitions instead of separating names from values.
            let key = key.max(126.);
            vec![key, value.max(available - ROW_NUMBER - key)]
        } else {
            fit_columns(&t.widths, available)
        }
    };
    let mut adjustment = None;
    let mut reset = false;
    let full = widths.iter().sum::<f32>() + ROW_NUMBER;
    let blue = brand::accent(ui);
    let muted = brand::muted(ui);
    let line = Stroke::new(1_f32, muted.gamma_multiply(0.085));
    let mut row = |ui: &mut Ui, index: Option<usize>| {
        let deleted = index.is_some_and(|i| t.edit.deleted(i));
        let marker = if deleted {
            ui.visuals().error_fg_color
        } else {
            blue
        };
        let (rect, _) = ui.allocate_exact_size(vec2(full, ROW_HEIGHT), Sense::hover());
        if let Some(i) = index
            && t.edit.rows.contains_key(&i)
        {
            ui.painter()
                .rect_filled(rect, 4., marker.gamma_multiply(0.09));
            ui.painter().rect_filled(
                Rect::from_center_size(rect.left_center() + vec2(2., 0.), vec2(3., 22.)),
                2.,
                marker,
            );
        }
        if index.is_none() {
            brand::table_header(ui, rect);
        } else {
            if ui.rect_contains_pointer(rect) {
                ui.painter()
                    .rect_filled(rect, 5., blue.gamma_multiply(0.055));
                ui.painter().rect_filled(
                    Rect::from_center_size(rect.left_center() + vec2(1.5, 0.), vec2(3., 18.)),
                    2.,
                    blue,
                );
            }
            ui.painter().hline(rect.x_range(), rect.bottom(), line);
        }
        ui.painter().text(
            rect.left_center() + vec2(24., 0.),
            Align2::CENTER_CENTER,
            if deleted {
                "待删".into()
            } else {
                index.map_or_else(|| "#".into(), |i| (i + 1).to_string())
            },
            FontId::monospace(12.),
            if deleted { marker } else { muted },
        );
        let mut left = rect.left() + ROW_NUMBER;
        for (j, &w) in widths.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(left, rect.top()), vec2(w, rect.height()));
            left += w;
            if !ui.is_rect_visible(cell) {
                continue;
            }

            let text_rect = cell.shrink2(vec2(12., 0.));
            let numeric = t.numeric[j] && widths.len() > 1;
            if let Some(i) = index {
                if settings.is_none() && t.edit.input(ui, grid, cell, i, j, "") {
                    continue;
                }
                let Some(v) = t.edit.row(grid, i).get(j) else {
                    continue;
                };
                let value = v.as_deref().unwrap_or("NULL");
                let response = ui
                    .interact(cell, ui.id().with((t.id, i, j)), Sense::click())
                    .on_hover_ui(|ui| {
                        if settings.is_some() {
                            ui.set_max_width(480.);
                            ui.label("单击复制");
                            if j == 0 {
                                let note = settings::note(&grid.rows[i]);
                                if !note.is_empty() {
                                    ui.label(note);
                                }
                            }
                            if value.contains(['\n', '\r'])
                                || value.chars().count() as f32 * 14. > text_rect.width()
                            {
                                ui.label(value.chars().take(2048).collect::<String>());
                            }
                        } else {
                            ui.label("单击复制 · 双击编辑");
                        }
                        if let Some(s) = crate::tools::stamp(value) {
                            ui.label(s);
                        }
                    });
                if grid.rows[i][j] != *v {
                    ui.painter()
                        .rect_filled(cell.shrink(2.), 5., blue.gamma_multiply(0.13));
                }
                if response.hovered() {
                    ui.painter().rect(
                        cell.shrink(2.),
                        5.,
                        blue.gamma_multiply(0.06),
                        Stroke::new(1_f32, blue.gamma_multiply(0.38)),
                        StrokeKind::Inside,
                    );
                }
                let mut undo = false;
                let mut set_null = false;
                let mut delete = false;
                response.context_menu(|ui| {
                    if ui.button("复制").clicked() {
                        ui.ctx().copy_text(value.into());
                        ui.close_menu();
                    }
                    if settings.is_some() {
                        if ui.button("复制行").clicked() {
                            ui.ctx().copy_text(
                                grid.rows[i]
                                    .iter()
                                    .map(|v| v.as_deref().unwrap_or_default())
                                    .collect::<Vec<_>>()
                                    .join("\t"),
                            );
                            ui.close_menu();
                        }
                        return;
                    }
                    if t.edit.rows.contains_key(&i) {
                        if ui
                            .button(if deleted {
                                "撤销删除"
                            } else {
                                "撤销本行修改"
                            })
                            .clicked()
                        {
                            undo = true;
                            ui.close_menu();
                        }
                    } else if edit::Edit::can_delete(grid, t.p.engine, i)
                        && ui
                            .button(RichText::new("删除此行").color(ui.visuals().error_fg_color))
                            .clicked()
                    {
                        delete = true;
                        ui.close_menu();
                    }
                    if !deleted
                        && grid
                            .target
                            .as_ref()
                            .is_some_and(|x| !x.keys.contains(&j) && !x.locked.contains(&j))
                        && ui.button("设为 NULL").clicked()
                    {
                        set_null = true;
                        ui.close_menu();
                    }
                });
                if delete {
                    t.edit.delete(grid, t.p.engine, i);
                    continue;
                }
                if undo {
                    t.edit.undo(grid, i);
                    continue;
                }
                if set_null {
                    t.edit.set_null(grid, i, j);
                    continue;
                }
                if settings.is_none() && response.double_clicked() {
                    t.edit.begin(grid, t.p.engine, i, j, "");
                    ui.ctx().request_repaint();
                    continue;
                } else if response.clicked() {
                    ui.ctx().copy_text(value.into());
                }
                if v.is_none() {
                    let pill = Rect::from_center_size(
                        text_rect.left_center() + vec2(21., 0.),
                        vec2(42., 19.),
                    );
                    ui.painter()
                        .rect_filled(pill, 6., muted.gamma_multiply(0.10));
                    ui.painter().text(
                        pill.center(),
                        Align2::CENTER_CENTER,
                        "NULL",
                        FontId::monospace(11.),
                        muted,
                    );
                    continue;
                }
                let mut text = value
                    .chars()
                    .take(180)
                    .collect::<String>()
                    .replace(['\n', '\r'], " ");
                if value.len() > text.len() {
                    text.push('…')
                }
                let color = if settings.is_some_and(|s| s.highlight(j)) {
                    blue
                } else {
                    ui.visuals().text_color()
                };
                if numeric {
                    ui.painter().with_clip_rect(text_rect).text(
                        text_rect.right_center(),
                        Align2::RIGHT_CENTER,
                        &text,
                        FontId::monospace(13.),
                        color,
                    );
                } else if matches!(text.as_str(), "true" | "false") {
                    let tone = if text == "true" {
                        if ui.visuals().dark_mode {
                            Color32::from_rgb(102, 219, 181)
                        } else {
                            Color32::from_rgb(4, 120, 96)
                        }
                    } else {
                        muted
                    };
                    ui.painter()
                        .circle_filled(text_rect.left_center() + vec2(4., 0.), 3., tone);
                    let mut label = text_rect;
                    label.min.x += 14.;
                    caption(ui, label, &text, tone, 13.);
                } else if text.starts_with('{') || text.starts_with('[') {
                    ui.painter().with_clip_rect(text_rect).text(
                        text_rect.left_center(),
                        Align2::LEFT_CENTER,
                        &text,
                        FontId::monospace(12.),
                        blue,
                    );
                } else {
                    caption(ui, text_rect, &text, color, 14.);
                }
            } else {
                let title = &grid.cols[j];
                let clean = title.replace(['\r', '\n'], " ");
                if numeric {
                    ui.painter().with_clip_rect(text_rect).text(
                        text_rect.right_center(),
                        Align2::RIGHT_CENTER,
                        clean,
                        FontId::proportional(13.),
                        muted,
                    );
                } else {
                    caption(ui, text_rect, &clean, muted, 13.);
                }
                ui.interact(cell, ui.id().with(("header", t.id, j)), Sense::hover())
                    .on_hover_text(title);
                let edge = Rect::from_center_size(
                    cell.right_center() - vec2(2., 0.),
                    vec2(9., ROW_HEIGHT - 2.),
                );
                let handle = ui
                    .interact(
                        edge,
                        ui.id().with(("resize", t.id, j)),
                        Sense::click_and_drag(),
                    )
                    .on_hover_cursor(CursorIcon::ResizeHorizontal)
                    .on_hover_text("拖动调整列宽 · 双击恢复自动列宽");
                let hot = handle.dragged() || handle.hovered();
                ui.painter().vline(
                    edge.center().x,
                    edge.shrink2(vec2(0., 8.)).y_range(),
                    Stroke::new(
                        1_f32,
                        if hot {
                            blue
                        } else {
                            muted.gamma_multiply(0.25)
                        },
                    ),
                );
                if handle.dragged() {
                    adjustment = Some((j, handle.drag_delta().x));
                }
                if handle.double_clicked() {
                    reset = true;
                }
            }
        }
    };
    ScrollArea::horizontal()
        .id_salt(("grid-x", t.id))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            row(ui, None);
            let mut scroll = ScrollArea::vertical().id_salt(("grid-y", t.id));
            if reset_scroll {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            let count = settings.map_or(grid.rows.len(), |s| s.visible.len());
            scroll.show_rows(ui, ROW_HEIGHT, count, |ui, range| {
                for i in range {
                    row(ui, Some(settings.map_or(i, |s| s.visible[i])))
                }
            });
        });
    if reset {
        t.resized = false;
        t.widths = column_widths(grid);
    } else if let Some((j, delta)) = adjustment {
        resize(&mut widths, j, delta);
        t.widths = widths;
        t.resized = true;
    }
    if grid.rows.is_empty() {
        empty(ui, "查询成功，暂无数据", "可以调整筛选条件后重新执行");
    }
}

pub fn uninstall_button(ui: &mut Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "卸载 OCE"));
    let hot = response.hovered() || response.has_focus();
    let color = if hot {
        ui.visuals().error_fg_color
    } else {
        brand::muted(ui)
    };
    let p = ui.painter();
    if hot {
        p.rect_filled(rect, 7., color.gamma_multiply(0.10));
    }
    let m = rect.left_center() + vec2(17., 0.);
    let stroke = Stroke::new(1.5_f32, color);
    p.line_segment([m + vec2(-8., -5.), m + vec2(8., -5.)], stroke);
    p.line_segment([m + vec2(-3., -8.), m + vec2(3., -8.)], stroke);
    p.line(
        vec![
            m + vec2(-6., -5.),
            m + vec2(-5., 7.),
            m + vec2(5., 7.),
            m + vec2(6., -5.),
        ],
        stroke,
    );
    for x in [-2., 2.] {
        p.line_segment([m + vec2(x, -2.), m + vec2(x, 4.)], stroke);
    }
    p.text(
        m + vec2(15., 0.),
        Align2::LEFT_CENTER,
        "卸载 OCE…",
        FontId::proportional(13.),
        color,
    );
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("打开卸载确认窗口")
        .clicked()
}

#[test]
fn tab_titles_preserve_distinguishing_suffix() {
    let short = middle("public.eaas_vpp_balance_task_devices", 18);
    assert_eq!(short.chars().count(), 18);
    assert!(short.starts_with("public.") && short.ends_with("devices") && short.contains('…'));
    assert_eq!(middle("分析.订单", 5), "分析.订单");
    assert_eq!(middle("分析.订单明细", 5), "分析…明细");
}

pub fn surface(ui: &Ui) -> Frame {
    Frame::new()
        .inner_margin(Margin::symmetric(14, 11))
        .fill(ui.visuals().panel_fill)
        .stroke(Stroke::new(1_f32, brand::muted(ui).gamma_multiply(0.10)))
        .shadow(brand::shadow(ui.visuals().dark_mode, 1, 8, 5))
        .corner_radius(10.)
}

fn middle(text: &str, max: usize) -> String {
    let len = text.chars().count();
    if len <= max {
        return text.to_owned();
    }
    let left = max.saturating_sub(1) / 2;
    let right = max.saturating_sub(left + 1);
    text.chars()
        .take(left)
        .chain(['…'])
        .chain(text.chars().skip(len - right))
        .collect()
}
fn tab_title(ui: &Ui, text: &str, width: f32) -> String {
    fit_title(ui, text, width, 14.)
}
pub fn fit_title(ui: &Ui, text: &str, width: f32, size: f32) -> String {
    let measure = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), FontId::proportional(size), Color32::WHITE)
            .size()
            .x
    };
    if measure(text) <= width {
        return text.into();
    }
    let (mut low, mut high) = (1, text.chars().count());
    while high > low + 1 {
        let n = (low + high) / 2;
        if measure(&middle(text, n)) <= width {
            low = n
        } else {
            high = n
        }
    }
    middle(text, low)
}

pub fn empty(ui: &mut Ui, title: &str, description: &str) {
    let r = ui.available_rect_before_wrap();
    let p = ui.painter();
    let center = r.center();
    let muted = brand::muted(ui);
    let blue = brand::accent(ui);
    let icon = r.height() > 108.;
    let y = if icon { center.y + 9. } else { center.y - 10. };
    if icon {
        let m = center - vec2(0., 27.);
        p.circle_filled(m, 23., blue.gamma_multiply(0.075));
        let table = Rect::from_center_size(m - vec2(2., 1.), vec2(23., 19.));
        let stroke = Stroke::new(1.6_f32, blue);
        p.rect_stroke(table, 4., stroke, StrokeKind::Inside);
        p.hline(table.x_range(), table.top() + 6., stroke);
        p.vline(
            table.left() + 7.,
            (table.top() + 6.)..=table.bottom(),
            stroke,
        );
        let lens = m + vec2(7., 5.);
        p.circle(lens, 5., ui.visuals().panel_fill, stroke);
        p.line_segment(
            [lens + vec2(3.5, 3.5), lens + vec2(8., 8.)],
            Stroke::new(2_f32, blue),
        );
    }
    p.text(
        pos2(center.x, y),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(15.),
        ui.visuals().text_color(),
    );
    if r.height() > 44. {
        p.text(
            pos2(center.x, y + 23.),
            Align2::CENTER_CENTER,
            description,
            FontId::proportional(13.),
            muted,
        );
    }
}

#[test]
fn table_follows_database_in_connection_path() {
    let mut p = Postgres.new_profile();
    p.name = "dev".into();
    p.host = "192.168.194.29".into();
    p.db = "vpp_balancing".into();
    for room in [600., 150.] {
        let frame = Context::default().run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                connection_path(ui, &p, Some("balance_task_devices"), room);
            });
        });
        let labels: Vec<_> = frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text(), t.pos.x, t.galley.size().x)),
                _ => None,
            })
            .collect();
        let [.., db, separator, table] = labels.as_slice() else {
            panic!("missing path")
        };
        assert_eq!(separator.0, "›");
        assert!((table.1 - db.1 - db.2 - 24.).abs() < 2.);
        if room > 320. {
            assert_eq!((db.0, table.0), ("vpp_balancing", "balance_task_devices"));
        } else {
            assert!(table.0.contains('…') && table.0.ends_with('s'));
        }
    }
}
