use super::*;
use serde_json::Value;
use std::collections::HashMap;

const LINE: f32 = 22.;
const LIMIT: usize = 24;
const GAP: f32 = 9.;
const PAD: f32 = 10.;

#[derive(Default)]
pub struct Documents {
    cards: Vec<Card>,
}

#[derive(Default)]
struct Card {
    has_id: bool,
    collapsed: bool,
    // A JSON pointer keeps equally named fields in different branches independent.
    limits: HashMap<String, usize>,
    lines: Vec<Field>,
}

struct Field {
    path: String,
    depth: usize,
    key: String,
    text: String,
    kind: Kind,
    ty: &'static str,
}

#[derive(PartialEq, Debug)]
enum Kind {
    Text,
    Id,
    Number,
    Literal,
    Null,
    Branch(usize),
    More,
}

fn scalar(v: &Value) -> (Kind, String) {
    use Kind::*;
    match v {
        Value::Null => (Null, "null".into()),
        Value::String(_) => (Text, v.to_string()),
        Value::Number(_) => (Number, v.to_string()),
        Value::Bool(_) => (Literal, v.to_string()),
        Value::Array(a) => (Branch(a.len()), format!("Array ({})", a.len())),
        Value::Object(m) => {
            let object = || (Branch(m.len()), format!("Object ({})", m.len()));
            if m.len() != 1 {
                return object();
            }
            let (tag, x) = m.iter().next().unwrap();
            match (tag.as_str(), x.as_str()) {
                ("$oid", Some(s)) => (Id, format!("ObjectId('{s}')")),
                ("$numberLong", Some(s)) => (Number, format!("Long('{s}')")),
                ("$numberDecimal", Some(s)) => (Number, format!("Decimal128('{s}')")),
                ("$numberInt" | "$numberDouble", Some(s)) => (Number, s.into()),
                ("$date", iso) => {
                    let date = iso.map(str::to_owned).or_else(|| {
                        let ms = x.get("$numberLong")?.as_str()?.parse().ok()?;
                        mongodb::bson::DateTime::from_millis(ms)
                            .try_to_rfc3339_string()
                            .ok()
                    });
                    date.map_or_else(object, |s| (Literal, format!("ISODate('{s}')")))
                }
                ("$binary", _) if x["base64"].is_string() && x["subType"].is_string() => {
                    (Id, format!("Binary({}, {})", x["base64"], x["subType"]))
                }
                ("$timestamp", _) if x["t"].is_number() && x["i"].is_number() => {
                    (Literal, format!("Timestamp({}, {})", x["t"], x["i"]))
                }
                ("$regularExpression", _) if x["pattern"].is_string() => (
                    Text,
                    format!(
                        "/{}/{}",
                        x["pattern"].as_str().unwrap(),
                        x["options"].as_str().unwrap_or("")
                    ),
                ),
                ("$minKey", _) => (Literal, "MinKey()".into()),
                ("$maxKey", _) => (Literal, "MaxKey()".into()),
                _ => object(),
            }
        }
    }
}

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.into()))
}

impl Card {
    fn new(raw: &str) -> Self {
        let mut card = Self::default();
        card.rebuild(raw);
        card
    }

    fn rebuild(&mut self, raw: &str) {
        self.lines.clear();
        let root = parse(raw);
        self.has_id = root.get("_id").is_some();
        if root.is_object() || root.is_array() {
            self.children(&root, "", 0);
        }
        if self.lines.is_empty() {
            self.lines.push(Field {
                path: String::new(),
                depth: 0,
                key: "$".into(),
                text: root.to_string(),
                kind: Kind::Literal,
                ty: "",
            });
        }
    }

    fn children(&mut self, parent: &Value, path: &str, depth: usize) {
        let limit = if self.collapsed {
            1
        } else {
            self.limits.get(path).copied().unwrap_or(LIMIT)
        };
        let mut field = |key: &str, value: &Value| {
            let pointer = format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
            let (kind, mut text) = scalar(value);
            let expand = matches!(kind, Kind::Branch(_))
                && !self.collapsed
                && self.limits.contains_key(&pointer);
            if let Some((end, _)) = text.char_indices().nth(220) {
                text.truncate(end);
                text.push('…');
            }
            self.lines.push(Field {
                path: pointer.clone(),
                depth,
                key: key.replace(['\n', '\r'], " "),
                text,
                kind,
                ty: edit::mongo::kind(value),
            });
            if expand {
                self.children(value, &pointer, depth + 1);
            }
        };
        let count = match parent {
            Value::Object(map) => {
                for (key, v) in map.iter().take(limit) {
                    field(key, v);
                }
                map.len()
            }
            Value::Array(arr) => {
                for (i, v) in arr.iter().take(limit).enumerate() {
                    field(&i.to_string(), v);
                }
                arr.len()
            }
            _ => return,
        };
        if count > limit && !self.collapsed {
            self.lines.push(Field {
                path: path.into(),
                depth,
                key: String::new(),
                text: format!("还有 {} 项，继续展开", count - limit),
                kind: Kind::More,
                ty: "",
            });
        }
    }

    fn toggle(&mut self, index: usize, raw: &str) {
        let line = &self.lines[index];
        if line.kind == Kind::More {
            *self.limits.entry(line.path.clone()).or_insert(LIMIT) += LIMIT;
        } else if self.limits.remove(&line.path).is_none() {
            self.limits.insert(line.path.clone(), LIMIT);
        }
        self.rebuild(raw);
    }
}

fn arrow(p: &Painter, at: Pos2, open: bool, color: Color32) {
    let d = if open { Vec2::Y } else { Vec2::X };
    p.line(
        vec![
            at - d * 2. - d.rot90() * 4.,
            at + d * 2.,
            at - d * 2. + d.rot90() * 4.,
        ],
        Stroke::new(1.6_f32, color),
    );
}

impl Documents {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        grid: &Grid,
        id: u64,
        reset_scroll: bool,
        edit: &mut edit::Edit,
    ) {
        if grid.rows.is_empty() {
            workspace::empty(ui, "查询成功，暂无数据", "可以调整筛选条件后重新执行");
            return;
        }

        if reset_scroll || self.cards.len() != grid.rows.len() {
            self.cards = (0..grid.rows.len())
                .map(|i| Card::new(edit.row(grid, i)[0].as_deref().unwrap_or("null")))
                .collect();
        }
        if let Some(i) = edit.redraw.take()
            && let Some(card) = self.cards.get_mut(i)
        {
            card.rebuild(edit.row(grid, i)[0].as_deref().unwrap_or("null"));
        }
        // Painted cards don't reserve layout width. Keep the entire pane responsive to scrolling.
        let mut scroll = ScrollArea::vertical()
            .auto_shrink([false, true])
            .id_salt(("documents", id));
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let width = (ui.available_width() - 10.).max(1.);
        let muted = brand::muted(ui);
        let accent = brand::accent(ui);
        let dark = ui.visuals().dark_mode;
        let tone = |kind: &Kind| match kind {
            Kind::Id if dark => Color32::from_rgb(204, 173, 255),
            Kind::Id => Color32::from_rgb(125, 72, 181),
            Kind::Text if dark => Color32::from_rgb(119, 214, 184),
            Kind::Text => Color32::from_rgb(8, 119, 85),
            Kind::Literal if dark => Color32::from_rgb(243, 197, 134),
            Kind::Literal => Color32::from_rgb(151, 87, 22),
            Kind::Branch(_) | Kind::Null => muted,
            _ => accent,
        };
        scroll.show_viewport(ui, |ui, view| {
            let mut y = 2.;
            let origin = ui.max_rect().min;
            for (i, card) in self.cards.iter_mut().enumerate() {
                let changed = edit.rows.contains_key(&i);
                let h = 2. * PAD + card.lines.len() as f32 * LINE;
                let top = y;
                y += h + GAP;
                if top > view.bottom() || y < view.top() {
                    continue;
                }
                let rect = Rect::from_min_size(origin + vec2(1., top), vec2(width, h));
                let p = ui.painter().with_clip_rect(rect);
                let hover = ui.rect_contains_pointer(rect);
                let deleted = edit.deleted(i);
                let border = if deleted {
                    ui.visuals().error_fg_color
                } else if changed {
                    accent
                } else if hover {
                    accent.gamma_multiply(0.34)
                } else {
                    muted.gamma_multiply(0.19)
                };
                p.rect(
                    rect,
                    9.,
                    if changed {
                        accent.gamma_multiply(0.055)
                    } else {
                        muted.gamma_multiply(0.025)
                    },
                    Stroke::new(1_f32, border),
                    StrokeKind::Inside,
                );
                let raw = || grid.rows[i][0].as_deref().unwrap_or("null");
                let base = ui.id().with((id, i));
                let at = rect.left_top() + vec2(21., PAD + LINE / 2.);
                let button = Rect::from_center_size(at, vec2(23., 21.));
                let fold = ui
                    .interact(button, base.with("fold"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                p.rect_filled(
                    button,
                    5.,
                    if fold.hovered() {
                        accent.gamma_multiply(0.14)
                    } else {
                        muted.gamma_multiply(0.085)
                    },
                );
                arrow(
                    &p,
                    at,
                    !card.collapsed,
                    if fold.hovered() { accent } else { muted },
                );
                if fold.clicked() {
                    card.collapsed = !card.collapsed;
                    card.rebuild(edit.row(grid, i)[0].as_deref().unwrap_or("null"));
                    ui.ctx().request_repaint();
                    continue;
                }
                let copy = Rect::from_center_size(pos2(rect.right() - 48., at.y), vec2(76., 22.));
                let copy_response = ui
                    .interact(copy, base.with("copy"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if copy_response.hovered() {
                    p.rect_filled(copy, 5., accent.gamma_multiply(0.09));
                }
                p.text(
                    copy.center(),
                    Align2::CENTER_CENTER,
                    "复制 JSON",
                    FontId::proportional(12.),
                    if hover { accent } else { muted },
                );
                if copy_response.clicked() {
                    ui.ctx().copy_text(
                        serde_json::to_string_pretty(&parse(
                            edit.row(grid, i)[0].as_deref().unwrap_or("null"),
                        ))
                        .unwrap_or_else(|_| raw().into()),
                    );
                }
                let can_delete = !changed && grid.target.is_some() && card.has_id;
                if can_delete || changed {
                    let reset =
                        Rect::from_center_size(copy.center() - vec2(78., 0.), vec2(76., 22.));
                    let resp = ui
                        .interact(reset, base.with("undo"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    p.text(
                        reset.center(),
                        Align2::CENTER_CENTER,
                        if deleted {
                            "撤销删除"
                        } else if changed {
                            "撤销"
                        } else {
                            "删除文档"
                        },
                        FontId::proportional(12.),
                        if changed && !deleted {
                            accent
                        } else {
                            ui.visuals().error_fg_color
                        },
                    );
                    if resp.clicked() && !edit.busy() {
                        if can_delete {
                            edit.delete(grid, MongoDB, i);
                        } else {
                            edit.undo(grid, i);
                        }
                        card.rebuild(grid.rows[i][0].as_deref().unwrap_or("null"));
                        ui.ctx().request_repaint();
                        continue;
                    }
                }
                let start = ((view.top() - top - PAD) / LINE).floor() as usize;
                let end = ((view.bottom() - top - PAD) / LINE).ceil() as usize;
                for n in start..end.min(card.lines.len()) {
                    let f = &card.lines[n];
                    let mut row = Rect::from_min_size(
                        rect.left_top() + vec2(38., PAD + n as f32 * LINE),
                        vec2((width - 48.).max(1.), LINE),
                    );
                    if n == 0 {
                        row.max.x = copy.left() - if changed || can_delete { 90. } else { 6. };
                    }
                    if row.width() > 265. {
                        row.max.x -= 85.;
                        p.text(
                            row.right_center() + vec2(8., 0.),
                            Align2::LEFT_CENTER,
                            f.ty,
                            FontId::monospace(11.),
                            muted,
                        );
                    }
                    if edit.editing(i, &f.path) {
                        let at = row.left_center()
                            + vec2(18. + (f.depth as f32 * 19.).min(row.width() * 0.5), 0.);
                        let mut label = row;
                        label.max.x -= 85.;
                        let key = p.with_clip_rect(label).text(
                            at,
                            Align2::LEFT_CENTER,
                            format!("{}:", f.key),
                            FontId::monospace(13.),
                            ui.visuals().text_color(),
                        );
                        let mut field_rect = row;
                        field_rect.min.x = (key.right() + 4.).min(label.right());
                        edit.input(ui, grid, field_rect, i, 0, &f.path);
                        continue;
                    }
                    if !deleted
                        && n > 0
                        && f.depth == 0
                        && f.kind != Kind::More
                        && grid.target.is_some()
                    {
                        let gutter = Rect::from_min_max(
                            pos2(rect.left() + 1., row.top()),
                            row.right_bottom(),
                        );
                        if ui.rect_contains_pointer(gutter) {
                            for (k, add) in [false, true].into_iter().enumerate() {
                                if !add && f.path == "/_id" {
                                    continue;
                                }
                                let btn = Rect::from_center_size(
                                    pos2(rect.left() + 10. + k as f32 * 18., row.center().y),
                                    vec2(18., 21.),
                                );
                                let action = ui
                                    .interact(btn, base.with((n, add)), Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(if add {
                                        "添加字段"
                                    } else {
                                        "删除字段"
                                    });
                                p.text(
                                    btn.center(),
                                    Align2::CENTER_CENTER,
                                    if add { "+" } else { "−" },
                                    FontId::proportional(16.),
                                    accent,
                                );
                                if action.clicked() {
                                    edit.field_action(grid, i, &f.path, add);
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                    let response = ui
                        .interact(row, base.with(n), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if response.hovered() {
                        p.rect_filled(row, 4., accent.gamma_multiply(0.073));
                    }
                    let painter = p.with_clip_rect(row);
                    let indent = (f.depth as f32 * 19.).min(row.width() * 0.5);
                    let mut pos = row.left_center() + vec2(18. + indent, 0.);
                    let branch =
                        matches!(f.kind,Kind::Branch(size) if size>0) || f.kind == Kind::More;
                    if branch {
                        arrow(
                            &painter,
                            pos - vec2(11., 0.),
                            f.kind == Kind::More || card.limits.contains_key(&f.path),
                            if response.hovered() { accent } else { muted },
                        );
                    }
                    if f.kind != Kind::More {
                        let key = format!("{}:", f.key);
                        let r = painter.text(
                            pos,
                            Align2::LEFT_CENTER,
                            &key,
                            FontId::monospace(13.),
                            ui.visuals().text_color(),
                        );
                        pos.x = r.right() + 7.;
                    }
                    let color = tone(&f.kind);
                    let mut job = text::LayoutJob::simple_singleline(
                        f.text.clone(),
                        FontId::monospace(13.),
                        color,
                    );
                    job.wrap = text::TextWrapping::truncate_at_width((row.right() - pos.x).max(1.));
                    let value = painter.layout_job(job);
                    let clipped = value.elided || f.text.ends_with('…');
                    painter.galley(pos - vec2(0., value.size().y / 2.), value, color);
                    if response.clicked() {
                        if branch {
                            card.toggle(n, edit.row(grid, i)[0].as_deref().unwrap_or("null"));
                            ui.ctx().request_repaint();
                            break;
                        }
                        if let Some(v) = parse(edit.row(grid, i)[0].as_deref().unwrap_or("null"))
                            .pointer(&f.path)
                        {
                            let text = v
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| v.to_string());
                            if response.double_clicked() {
                                edit.begin(grid, MongoDB, i, 0, &f.path);
                                ui.ctx().request_repaint();
                            } else {
                                ui.ctx().copy_text(text);
                            }
                        }
                    }
                    if !branch
                        && response.hovered()
                        && let Some(s) = crate::tools::stamp(&f.text)
                    {
                        response.clone().on_hover_text(s);
                    }
                    if !branch && clipped {
                        response.on_hover_text("单击复制完整值 · 双击编辑");
                    }
                }
            }
            ui.set_height(y);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_body_scrolls_both_ways() {
        let mut grid = Grid::default();
        grid.rows = vec![vec![Some(r#"{"device":"meter","active":true}"#.into())]; 40];
        for size in [vec2(900., 380.), vec2(520., 140.)] {
            let ctx = Context::default();
            let mut docs = Documents::default();
            let mut edit = edit::Edit::default();
            let mut frame = |delta: f32| {
                let mut offset = 0.;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    events: vec![
                        Event::PointerMoved((size * 0.5).to_pos2()),
                        Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: vec2(0., delta),
                            modifiers: Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        docs.show(ui, &grid, 1, false, &mut edit);
                        let id = ui.make_persistent_id(Id::new(("documents", 1_u64)));
                        offset = scroll_area::State::load(ctx, id).unwrap().offset.y;
                    });
                });
                offset
            };
            assert_eq!(frame(0.), 0.);
            let down = frame(-6.);
            assert!(down > 0.);
            assert!(frame(6.) < down);
        }
    }

    #[test]
    fn types_and_nested_arrays_preserve_precision_and_order() {
        let raw = r#"{"_id":{"$oid":"000000000000000000000001"},"n":{"$numberLong":"1713348379132605358"},"a/b~":[null,true,"测试记录换行\n",{"deep":2}],"date":{"$date":{"$numberLong":"0"}}}"#;
        let mut card = Card::new(raw);
        assert_eq!(card.lines.len(), 4);
        assert_eq!(card.lines[0].text, "ObjectId('000000000000000000000001')");
        assert_eq!(card.lines[1].text, "Long('1713348379132605358')");
        assert!(card.lines[3].text.contains("1970-01-01"));
        card.toggle(2, raw);
        assert_eq!(card.lines[3].kind, Kind::Null);
        assert_eq!(
            parse(raw).pointer(&card.lines[5].path).unwrap(),
            "测试记录换行\n"
        );
        card.toggle(6, raw);
        assert_eq!(card.lines[7].key, "deep");
        card.toggle(2, raw);
        assert_eq!(card.lines.len(), 4);
        assert_eq!(parse(raw).to_string(), raw);
    }

    #[test]
    fn long_documents_expand_in_batches() {
        let raw = serde_json::json!({"items":(0..52).collect::<Vec<_>>()}).to_string();
        let mut card = Card::new(&raw);
        card.toggle(0, &raw);
        assert_eq!(card.lines.len(), 26);
        card.toggle(25, &raw);
        assert_eq!(card.lines.len(), 50);
        card.toggle(49, &raw);
        assert_eq!(card.lines.len(), 53);
        assert_eq!(card.lines[52].text, "51");
    }
}
