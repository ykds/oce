use super::*;
use std::collections::HashMap;
use tokio::runtime::Runtime;

type Table = (String, String);

fn identifier((part, kind): (&str, Kind)) -> Option<&str> {
    let name = match kind {
        Kind::Identifier if part.len() > 2 && part.ends_with(part.as_bytes()[0] as char) => {
            &part[1..part.len() - 1]
        }
        Kind::Plain if part.starts_with(|c: char| c.is_alphabetic() || c == '_') => part,
        _ => return None,
    };
    // Only simple names are eligible for automatic metadata queries.
    (name.len() <= 256
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-$ .".contains(c)))
    .then_some(name)
}

// Inspect the entire statement, including FROM after a caret in the SELECT list.
// Do not mix scopes when a query contains a CTE, subquery or set operation.
fn sources(mut sql: &str, owner: Option<&str>) -> Vec<Table> {
    let mut tokens = Vec::new();
    let mut depth = 0usize;
    while !sql.is_empty() {
        let (part, kind) = token(sql);
        sql = &sql[part.len()..];
        if part.trim().is_empty() || kind == Kind::Comment {
            continue;
        }
        if part.eq_ignore_ascii_case("with")
            || part.eq_ignore_ascii_case("union")
            || part.eq_ignore_ascii_case("intersect")
            || part.eq_ignore_ascii_case("except")
            || (depth > 0 && part.eq_ignore_ascii_case("select"))
        {
            return vec![];
        }
        if depth == 0 {
            tokens.push((part, kind));
        }
        match part {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            _ => (),
        }
    }
    let mut tables = vec![];
    let mut in_from = false;
    for (i, &(word, kind)) in tokens.iter().enumerate() {
        if kind == Kind::Keyword {
            match word.to_ascii_uppercase().as_str() {
                "FROM" | "JOIN" => in_from = true,
                "ON" | "WHERE" | "GROUP" | "ORDER" | "HAVING" | "LIMIT" | "RETURNING" => {
                    in_from = false
                }
                _ => (),
            }
        }
        if !(word.eq_ignore_ascii_case("from")
            || word.eq_ignore_ascii_case("join")
            || (word == "," && in_from))
        {
            continue;
        }
        let mut rest = tokens[i + 1..].iter().copied().peekable();
        let Some(first) = rest.next().and_then(identifier) else {
            continue;
        };
        let (schema, name) = if rest.next_if(|t| t.0 == ".").is_some() {
            let Some(name) = rest.next().and_then(identifier) else {
                continue;
            };
            (first, name)
        } else {
            ("", first)
        };
        if rest.peek().is_some_and(|t| matches!(t.0, "." | "(")) {
            continue;
        }
        rest.next_if(|t| t.0.eq_ignore_ascii_case("as"));
        let alias = rest.next().and_then(identifier);
        if owner.is_some_and(|o| !alias.unwrap_or(name).eq_ignore_ascii_case(o)) {
            continue;
        }
        let table = (schema.to_owned(), name.to_owned());
        if !tables.contains(&table) {
            tables.push(table);
        }
    }
    tables
}

fn resolve(session: &sessions::Session, (schema, table): Table) -> Option<Table> {
    let p = &session.profile;
    match p.engine {
        Postgres => session
            .objects
            .iter()
            .filter(|(s, t)| {
                (schema.is_empty() || s.eq_ignore_ascii_case(&schema))
                    && t.eq_ignore_ascii_case(&table)
            })
            .min_by_key(|(s, t)| (s != "public", *t != table))
            .cloned(),
        ClickHouse | TDengine if schema.is_empty() || p.db == schema => {
            // TDengine's catalog is paged. A typed child table need not be loaded.
            Some((String::new(), table))
        }
        _ => None,
    }
}

struct Entry {
    job: Option<Job>,
    names: Vec<String>,
    started: Instant,
}

// A Session belongs to exactly one connection and database. Replacing it on
// refresh or reconnect drops the cache and aborts all its outstanding jobs.
#[derive(Default)]
pub(crate) struct Cache(HashMap<Table, Entry>);

const CAPACITY: usize = 32;
const MAX_PARALLEL: usize = 4;

impl Cache {
    fn update(&mut self) {
        self.0.retain(|_, entry| {
            if let Some((Ok(grid), _)) = poll(&mut entry.job) {
                entry.names = grid
                    .rows
                    .into_iter()
                    .filter_map(|row| row.into_iter().next().flatten())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            // A missing table or denied request should not be retried on every keystroke.
            let ttl = if entry.names.is_empty() { 10 } else { 300 };
            entry.started.elapsed() < Duration::from_secs(ttl)
        });
    }

    fn make_room(&mut self) {
        if self.0.len() >= CAPACITY {
            let oldest = self
                .0
                .iter()
                .filter(|(_, e)| e.job.is_none())
                .min_by_key(|(_, e)| e.started)
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                self.0.remove(&key);
            }
        }
    }
}

impl sessions::Session {
    pub fn completion_columns(
        &self,
        rt: &Runtime,
        ctx: &Context,
        sql: &str,
        owner: Option<&str>,
        add: &mut dyn FnMut(&str),
    ) -> bool {
        let mut cache = self.columns.borrow_mut();
        cache.update();
        let mut active = cache.0.values().filter(|entry| entry.job.is_some()).count();
        let mut waiting = false;
        for key in sources(sql, owner)
            .into_iter()
            .filter_map(|t| resolve(self, t))
            .take(8)
        {
            if let Some(entry) = cache.0.get(&key) {
                waiting |= entry.job.is_some();
                for name in &entry.names {
                    add(name);
                }
                continue;
            }
            waiting = true;
            if active >= MAX_PARALLEL {
                continue;
            }
            cache.make_room();
            let p = &self.profile;
            let sql = db::describe(p, &key.0, &key.1);
            let job = start(rt, ctx, p.clone(), sql, String::new(), db::Request::Columns);
            cache.0.insert(
                key,
                Entry {
                    job: Some(job),
                    names: vec![],
                    started: Instant::now(),
                },
            );
            active += 1;
        }
        waiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_sources_are_scoped_to_the_statement_and_alias() {
        let sql = "select * from old; select a.t, 'from wrong' FROM public.devices AS a /*join other b*/ LEFT JOIN `readings` b ON a.id=b.id; select * from later";
        let statement = sql::current(sql, 28);
        let devices = ("public".into(), "devices".into());
        let readings = ("".into(), "readings".into());
        assert_eq!(
            sources(statement, Some("a")),
            std::slice::from_ref(&devices)
        );
        assert_eq!(
            sources(statement, Some("B")),
            std::slice::from_ref(&readings)
        );
        assert_eq!(sources(statement, None), [devices, readings]);
        assert!(sources(statement, Some("unknown")).is_empty());
        assert_eq!(
            sources(
                "select count(*) from \"业务\".\"设备 表\" d where d.",
                Some("d")
            ),
            [("业务".into(), "设备 表".into())]
        );
        assert_eq!(
            sources("select * from t a, t b where t", None),
            [("".into(), "t".into())]
        );
        for sql in [
            "select 'from hidden'",
            "select * -- from hidden",
            "select * from (select * from x) a",
            "select * from fn()",
            "select * from `x;drop table users`",
            "select * from $$hidden$$",
            "with t as (select * from x) select * from t",
            "select $$from hidden$$",
        ] {
            assert!(sources(sql, None).is_empty(), "{sql}");
        }
    }

    #[test]
    fn completion_never_reuses_columns_from_another_table_or_session() {
        let ctx = Context::default();
        let mut app = App::new(&ctx);
        let mut profile = TDengine.new_profile();
        profile.db = "hps".into();
        app.accept_verified(profile.clone(), Grid::default());
        let session = &app.sessions.open[&profile.id];
        for (name, field) in [("meters", "time"), ("stats", "timestamp")] {
            session.columns.borrow_mut().0.insert(
                (String::new(), name.into()),
                Entry {
                    started: Instant::now(),
                    names: vec![field.into()],
                    job: None,
                },
            );
        }
        let sql = "SELECT * FROM meters a JOIN stats b ON a.id=b.id WHERE b.t";
        let fields = |owner| {
            let mut names = vec![];
            assert!(
                !session.completion_columns(&app.rt, &ctx, sql, owner, &mut |n| names
                    .push(n.to_owned()))
            );
            names
        };
        assert_eq!(fields(Some("a")), ["time"]);
        assert_eq!(fields(Some("b")), ["timestamp"]);
        assert_eq!(fields(None), ["time", "timestamp"]);
        assert!(fields(Some("missing")).is_empty());
        app.accept_catalog(profile.clone(), false, Grid::default(), true);
        assert!(app.sessions.open[&profile.id].columns.borrow().0.is_empty());
    }

    #[test]
    fn completion_cache_expires_and_bounds_entries() {
        let mut cache = Cache::default();
        let now = Instant::now();
        for i in 0..CAPACITY {
            cache.0.insert(
                ("public".into(), i.to_string()),
                Entry {
                    started: now - Duration::from_secs(i as u64),
                    job: None,
                    names: vec!["time".into()],
                },
            );
        }
        cache.make_room();
        assert_eq!(cache.0.len(), CAPACITY - 1);
        assert!(
            !cache
                .0
                .contains_key(&("public".into(), (CAPACITY - 1).to_string()))
        );
        for entry in cache.0.values_mut() {
            entry.started -= Duration::from_secs(301);
        }
        cache.update();
        assert!(cache.0.is_empty());
    }

    #[test]
    fn completion_resolves_only_the_requested_database_and_schema() {
        let mut p = Postgres.new_profile();
        p.db = "hps".into();
        let mut session = sessions::Session {
            profile: p,
            browsing: false,
            catalog_ready: true,
            next_catalog: None,
            tree: Default::default(),
            objects: vec![
                ("audit".into(), "meters".into()),
                ("public".into(), "meters".into()),
            ],
            columns: Default::default(),
        };
        let key = |s: &str| (s.to_string(), "meters".to_string());
        assert_eq!(resolve(&session, key("")), Some(key("public")));
        assert_eq!(resolve(&session, key("audit")), Some(key("audit")));
        assert_eq!(resolve(&session, key("unknown")), None);
        for engine in [TDengine, ClickHouse] {
            session.profile.engine = engine;
            assert_eq!(resolve(&session, key("hps")), Some(key("")));
            assert_eq!(resolve(&session, key("other")), None);
        }
        session.profile.engine = MongoDB;
        assert_eq!(resolve(&session, key("")), None);
    }
}
