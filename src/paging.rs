use super::*;

pub const SIZE: usize = 200;
pub struct Page {
    pub query: String,
    pub collection: String,
    pub index: usize,
    more: bool,
}

pub fn automatic(p: &Profile, query: &str) -> bool {
    if p.engine != MongoDB {
        return sql::pageable(query);
    }
    mongo_read(query, true)
}

pub fn mongo_read(query: &str, paginate: bool) -> bool {
    match serde_json::from_str::<serde_json::Value>(query) {
        Ok(serde_json::Value::Object(_)) => true,
        Ok(serde_json::Value::Array(stages)) => !stages.iter().any(|stage| {
            (paginate && (stage.get("$skip").is_some() || stage.get("$limit").is_some()))
                || ["$out", "$merge", "$changeStream"]
                    .iter()
                    .any(|k| stage.get(k).is_some())
        }),
        _ => false,
    }
}

impl Page {
    pub fn new(query: String, collection: String) -> Self {
        Self {
            query,
            collection,
            index: 0,
            more: false,
        }
    }
    pub fn accept(&mut self, grid: &mut Grid) {
        self.more = grid.rows.len() > SIZE;
        grid.rows.truncate(SIZE);
    }
}

impl Tab {
    pub fn has_pages(&self) -> bool {
        self.job.is_none() && self.page.as_ref().is_some_and(|p| p.index > 0 || p.more)
    }

    pub fn pager(&mut self, ui: &mut Ui, rt: &tokio::runtime::Runtime) {
        if !self.has_pages() {
            return;
        }
        let page = self.page.as_ref().unwrap();
        let mut index = page.index;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if ui
                .add_enabled(index > 0, Button::new("上一页").small())
                .clicked()
            {
                index -= 1;
            }
            ui.label(
                RichText::new(format!("第 {} 页", page.index + 1))
                    .size(12.)
                    .color(brand::muted(ui)),
            );
            if ui
                .add_enabled(page.more, Button::new("下一页").small())
                .clicked()
            {
                index += 1;
            }
        });
        if index != page.index {
            self.edit_action(edit::Action::Page(index), rt, ui.ctx());
        }
    }

    pub fn load_page(&mut self, rt: &tokio::runtime::Runtime, c: &Context, index: usize) {
        let mut page = self.page.take().unwrap();
        self.clear_result();
        page.index = index;
        page.more = false;
        self.status = "执行中…".into();
        self.job = Some(start(
            rt,
            c,
            self.p.clone(),
            page.query.clone(),
            page.collection.clone(),
            db::Request::Page(index * SIZE),
        ));
        self.page = Some(page);
    }
}

#[test]
fn mongo_stages_and_page_boundaries() {
    let p = MongoDB.new_profile();
    assert!(mongo_read(r#"[{"$limit":5}]"#, false));
    assert!(!mongo_read(r#"[{"$limit":5},{"$out":"other"}]"#, false));
    assert!(automatic(&p, r#"{"limit":1}"#));
    assert!(automatic(&p, r#"[{"$match":{"a":1}}]"#));
    for stage in ["$limit", "$skip", "$out", "$merge"] {
        assert!(!automatic(&p, &format!(r#"[{{"{stage}":1}}]"#)));
    }
    let mut page = Page::new("{}".into(), "events".into());
    for n in [201, 200, 1, 0] {
        let mut g = Grid::default();
        g.rows = vec![vec![]; n];
        page.accept(&mut g);
        assert_eq!(page.more, n > 200);
        assert_eq!(g.rows.len(), n.min(200));
    }
}
