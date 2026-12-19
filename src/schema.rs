use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub enum Row {
    Header {
        first: usize,
        count: usize,
        open: bool,
    },
    Table(usize),
}

#[derive(Default)]
pub struct Tree {
    pub rows: Vec<Row>,
    system: bool,
    expanded: HashMap<String, bool>,
    cache: Option<(String, bool)>,
}

impl Tree {
    pub fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Schema").size(13.).color(brand::muted(ui)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.checkbox(&mut self.system, RichText::new("显示系统对象").size(12.))
                    .on_hover_text("包含 pg_catalog、information_schema 等系统模式");
            });
        });
    }

    pub fn invalidate(&mut self) {
        self.cache = None;
        self.rows.clear();
    }
    // The catalog is ordered by schema. Cache only row indices until the next refresh.
    pub fn update(&mut self, objects: &[(String, String)], needle: &str) {
        if self
            .cache
            .as_ref()
            .is_some_and(|(q, system)| q == needle && *system == self.system)
        {
            return;
        }
        self.rows.clear();
        let mut first = 0;
        for group in objects.chunk_by(|a, b| a.0 == b.0) {
            let start = first;
            first += group.len();
            let name = &group[0].0;
            if !self.system && (name == "information_schema" || name.starts_with("pg_")) {
                continue;
            }
            let open =
                !needle.is_empty() || self.expanded.get(name).copied().unwrap_or(name == "public");
            let header = self.rows.len();
            self.rows.push(Row::Header {
                first: start,
                count: group.len(),
                open,
            });
            if !open {
                continue;
            }
            if needle.is_empty() {
                self.rows.extend((start..first).map(Row::Table));
            } else {
                for (i, (_, table)) in group.iter().enumerate() {
                    if format!("{name}.{table}").to_lowercase().contains(needle) {
                        self.rows.push(Row::Table(start + i));
                    }
                }
                let count = self.rows.len() - header - 1;
                if count == 0 {
                    self.rows.pop();
                } else {
                    self.rows[header] = Row::Header {
                        first: start,
                        count,
                        open,
                    };
                }
            }
        }
        self.cache = Some((needle.to_owned(), self.system));
    }
    pub fn header(&mut self, ui: &mut Ui, name: &str, count: usize, open: bool, searching: bool) {
        let (rect, r) = ui.allocate_exact_size(
            vec2(ui.available_width(), 24.),
            if searching {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        let color = brand::muted(ui);
        let p = ui.painter();
        p.rect_filled(
            rect,
            5.,
            color.gamma_multiply(if r.hovered() { 0.09 } else { 0. }),
        );
        let m = rect.left_center() + vec2(12., 0.);
        let k = ui
            .ctx()
            .animate_bool_with_time(ui.id().with(("chevron", name)), open, 0.12);
        let rot = emath::Rot2::from_angle(k * std::f32::consts::FRAC_PI_2);
        let points = [(-2., -4.), (2., 0.), (-2., 4.)];
        p.line(
            points.map(|(x, y)| m + rot * vec2(x, y)).to_vec(),
            Stroke::new(1.6_f32, color),
        );
        let end = p.text(
            rect.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            count,
            FontId::proportional(12.),
            color,
        );
        let mut clip = rect;
        clip.max.x = end.left() - 6.;
        p.with_clip_rect(clip).text(
            m + vec2(12., 0.),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(14.),
            color,
        );
        if !searching
            && r.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(name)
                .clicked()
        {
            self.expanded.insert(name.to_owned(), !open);
            self.cache = None;
            ui.ctx().request_repaint();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_name_tables_use_selected_schema() {
        let p = Postgres.new_profile();
        for s in ["public", "audit"] {
            assert_eq!(
                db::preview(&p, s, "devices"),
                format!(
                    r#"SELECT *
FROM "{s}"."devices""#
                )
            );
            assert!(db::describe(&p, s, "devices").contains(&format!(
                "WHERE table_schema = '{s}'\n  AND table_name = 'devices'"
            )));
        }
    }
    #[test]
    fn groups_and_search_keep_qualified_identity() {
        let objects = [
            ("public", "devices"),
            ("public", "events"),
            ("audit", "devices"),
            ("information_schema", "tables"),
            ("pg_catalog", "pg_class"),
        ]
        .map(|(s, t)| (s.to_owned(), t.to_owned()));
        let mut tree = Tree::default();
        tree.update(&objects, "");
        assert_eq!(tree.rows.len(), 4);
        assert!(matches!(tree.rows[1], Row::Table(0)));
        tree.update(&objects, "devices");
        assert_eq!(tree.rows.len(), 4);
        assert!(matches!(tree.rows[3], Row::Table(2)));
        tree.update(&objects, "audit.devices");
        assert!(matches!(tree.rows[1], Row::Table(2)));
        tree.update(&objects, "pg_class");
        assert!(tree.rows.is_empty());
        tree.system = true;
        tree.update(&objects, "pg_class");
        assert!(matches!(tree.rows[1], Row::Table(4)));
        tree.update(&objects, "");
        assert_eq!(tree.rows.len(), 6);
    }
}
