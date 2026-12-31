//! Classify native SQL on the desktop and honor the exact saved grants, including legacy subsets.
use super::*;
use crate::db;
use sqlparser::{
    ast::{self, ObjectName, Statement, Visit, Visitor},
    dialect::{ClickHouseDialect, Dialect, GenericDialect, PostgreSqlDialect},
    parser::Parser,
    tokenizer::{Token, Tokenizer},
};
use std::ops::ControlFlow;

#[cfg(test)]
mod tests;

#[derive(PartialEq, Debug, Clone, Copy)]
enum Kind {
    Query,
    Dml,
    Ddl,
    Dcl,
}

type Table = (String, String);

struct Plan {
    kind: Kind,
    reads: bool,
    returning: bool,
    added: Option<Table>,
    removed: Vec<Table>,
}

impl Plan {
    fn check(&self, p: Permissions) -> Result<()> {
        let (allowed, label) = match self.kind {
            Kind::Query => (p.sql_query, "查询数据"),
            Kind::Dml => (p.sql_dml, "修改数据"),
            Kind::Ddl => (p.sql_ddl, "修改结构"),
            Kind::Dcl => (p.sql_dcl, "管理表权限"),
        };
        ensure!(allowed, "原生 SQL「{label}」未授权，请检查 MCP 权限");
        ensure!(
            !self.reads || p.sql_query,
            "原生 SQL 查询未授权，读取其他表、SELECT 和 RETURNING 还需开启「查询数据」"
        );
        Ok(())
    }
}

fn table(p: &Profile, name: &ObjectName) -> Result<Table> {
    let part = |i: usize| -> Result<String> {
        let ident = name.0[i]
            .as_ident()
            .ok_or_else(|| anyhow::anyhow!("不支持动态对象名"))?;
        ensure!(
            !ident.value.is_empty() && (p.engine != Postgres || ident.value.len() <= 63),
            "对象名为空或过长"
        );
        Ok(if p.engine == Postgres && ident.quote_style.is_none() {
            ident.value.to_ascii_lowercase()
        } else {
            ident.value.clone()
        })
    };
    ensure!((1..=2).contains(&name.0.len()), "禁止跨库访问");
    let schema = if name.0.len() == 2 {
        Some(part(0)?)
    } else {
        None
    };
    let schema = match p.engine {
        Postgres => schema.unwrap_or_else(|| "public".into()),
        ClickHouse | TDengine => {
            ensure!(schema.as_ref().is_none_or(|s| s == &p.db), "禁止跨库访问");
            if p.engine == ClickHouse {
                p.db.clone()
            } else {
                String::new()
            }
        }
        MongoDB => bail!("MongoDB 不支持 SQL"),
    };
    Ok((schema, part(name.0.len() - 1)?))
}

// sqlparser models UPDATE and DELETE but not ClickHouse's ALTER mutation spelling.
// Normalize only the parser input. Send the original SQL, including comments, to the driver.
fn clickhouse_mutation(tokens: &mut Vec<Token>) {
    use sqlparser::keywords::Keyword;
    let keyword = |t: &Token| match t {
        Token::Word(w) => w.keyword,
        _ => Keyword::NoKeyword,
    };
    if tokens.len() < 5
        || keyword(&tokens[0]) != Keyword::ALTER
        || keyword(&tokens[1]) != Keyword::TABLE
    {
        return;
    }
    let verb = if tokens[3] == Token::Period { 5 } else { 3 };
    let Some(action) = tokens.get(verb).map(keyword) else {
        return;
    };
    match action {
        Keyword::UPDATE => {
            tokens[verb] = Token::make_keyword("SET");
            tokens.splice(..2, [Token::make_keyword("UPDATE")]);
        }
        Keyword::DELETE => {
            tokens.remove(verb);
            tokens[0] = Token::make_keyword("DELETE");
            tokens[1] = Token::make_keyword("FROM");
        }
        _ => {}
    }
}

fn analyze(p: &Profile, sql: &str) -> Result<Plan> {
    use Statement::*;
    use ast::{AlterTableOperation as Alter, ObjectType, RenameTableNameKind};
    let dialect: &dyn Dialect = match p.engine {
        Postgres => &PostgreSqlDialect {},
        ClickHouse => &ClickHouseDialect {},
        TDengine => &GenericDialect {},
        MongoDB => bail!("MongoDB 不支持 SQL"),
    };
    ensure!(!sql.contains('\0') && !p.db.is_empty(), "无效 SQL 或未选库");
    let mut tokens = Tokenizer::new(dialect, sql)
        .tokenize()
        .map_err(|_| anyhow::anyhow!("无法解析 SQL 词法"))?;
    // Bound the AST as well as the protocol frame. Never evaluate a valid prefix alone.
    tokens.retain(|t| !matches!(t, Token::Whitespace(_)));
    let count = tokens.len();
    if p.engine == ClickHouse {
        clickhouse_mutation(&mut tokens);
    }
    ensure!(
        (1..=1024).contains(&count),
        "SQL 为空或超过 1024 个词法单元"
    );
    let mut parser = Parser::new(dialect)
        .with_recursion_limit(48)
        .with_tokens(tokens);
    let stmt = parser
        .parse_statement()
        .map_err(|_| anyhow::anyhow!("无法校验该 SQL，请检查语法和数据库方言"))?;
    let _ = parser.consume_token(&Token::SemiColon);
    ensure!(
        parser.peek_token().token == Token::EOF,
        "仅允许一条完整 SQL"
    );

    let mut plan = Plan {
        kind: Kind::Query,
        reads: false,
        returning: false,
        added: None,
        removed: vec![],
    };
    let pg = p.engine == Postgres;
    let target = |name: &ObjectName| -> Result<Table> {
        let t = table(p, name)?;
        ensure!(
            !pg || !(t.0.starts_with("pg_") || t.0 == "information_schema"),
            "禁止修改系统 schema"
        );
        Ok(t)
    };
    plan.kind = match &stmt {
        Query(_) | ExplainTable { .. } => Kind::Query,
        Explain {
            statement,
            analyze: false,
            options: None,
            ..
        } if matches!(**statement, Query(_)) => Kind::Query,
        ShowVariable { .. } if pg => Kind::Query,
        ShowTables { show_options, .. } if !pg && show_options.show_in.is_none() => Kind::Query,
        ShowCreate {
            obj_type: ast::ShowCreateObject::Table | ast::ShowCreateObject::View,
            obj_name,
        } => {
            table(p, obj_name)?;
            Kind::Query
        }
        Insert(i)
            if matches!(i.table, ast::TableObject::TableName(_))
                && i.settings.is_none()
                && i.format_clause.is_none()
                && i.output.is_none()
                && !i.overwrite
                && i.multi_table_insert_type.is_none() =>
        {
            plan.returning = i.returning.is_some();
            Kind::Dml
        }
        Update(u) if u.on_cluster.is_none() && u.settings.is_none() && u.output.is_none() => {
            ensure!(u.selection.is_some(), "UPDATE 必须带 WHERE");
            plan.reads = u.from.is_some() || !u.table.joins.is_empty();
            plan.returning = u.returning.is_some();
            Kind::Dml
        }
        Delete(d) if d.on_cluster.is_none() && d.settings.is_none() && d.output.is_none() => {
            ensure!(d.selection.is_some(), "DELETE 必须带 WHERE");
            plan.reads = d.using.is_some();
            plan.returning = d.returning.is_some();
            Kind::Dml
        }
        Merge(m) if pg && m.output.is_none() => {
            plan.reads = true;
            Kind::Dml
        }
        CreateIndex(i) => {
            target(&i.table_name)?;
            if let Some(name) = &i.name {
                target(name)?;
            }
            Kind::Ddl
        }
        CreateTable(t)
            if !t.external
                && !t.temporary
                && t.on_cluster.is_none()
                && t.query.is_none()
                && t.like.is_none()
                && t.clone.is_none()
                && t.location.is_none()
                && t.inherits.is_none()
                && t.partition_of.is_none() =>
        {
            if p.engine == ClickHouse {
                // Exclude engines that access files, network services or other databases.
                let opt = t
                    .table_options
                    .to_string()
                    .replace(' ', "")
                    .to_ascii_lowercase();
                ensure!(
                    matches!(
                        opt.as_str(),
                        "engine=mergetree"
                            | "engine=mergetree()"
                            | "engine=replacingmergetree"
                            | "engine=replacingmergetree()"
                            | "engine=memory"
                            | "engine=memory()"
                    ),
                    "只允许本地 MergeTree、ReplacingMergeTree 或 Memory 引擎"
                );
            }
            plan.added = Some(target(&t.name)?);
            Kind::Ddl
        }
        CreateView(v) if pg && !v.temporary && !v.materialized && v.to.is_none() => {
            plan.added = Some(target(&v.name)?);
            Kind::Ddl
        }
        AlterTable(t) if t.on_cluster.is_none() && t.location.is_none() => {
            let old = target(&t.name)?;
            for op in &t.operations {
                match op {
                    Alter::AddColumn { .. }
                    | Alter::DropColumn { .. }
                    | Alter::AlterColumn { .. }
                    | Alter::RenameColumn { .. }
                    | Alter::AddConstraint { .. }
                    | Alter::DropConstraint { .. }
                    | Alter::RenameConstraint { .. }
                    | Alter::ValidateConstraint { .. }
                    | Alter::ModifyColumn { .. }
                    | Alter::DropIndex { .. } => {}
                    Alter::RenameTable {
                        table_name: RenameTableNameKind::To(new),
                    } if t.operations.len() == 1 && new.0.len() == 1 => {
                        plan.added = Some((old.0.clone(), target(new)?.1));
                        plan.removed.push(old.clone());
                    }
                    _ => bail!("不支持该 ALTER TABLE 操作"),
                }
            }
            Kind::Ddl
        }
        Drop {
            object_type,
            names,
            cascade: false,
            table: None,
            ..
        } if matches!(
            object_type,
            ObjectType::Table | ObjectType::View | ObjectType::Index
        ) =>
        {
            for n in names {
                let t = target(n)?;
                if *object_type != ObjectType::Index {
                    plan.removed.push(t);
                }
            }
            Kind::Ddl
        }
        Truncate(t) if t.on_cluster.is_none() && t.cascade.is_none() => {
            for n in &t.table_names {
                target(&n.name)?;
            }
            Kind::Ddl
        }
        Grant(ast::Grant {
            objects: Some(ast::GrantObjects::Tables(tables)),
            ..
        })
        | Revoke(ast::Revoke {
            objects: Some(ast::GrantObjects::Tables(tables)),
            ..
        }) if pg => {
            for name in tables {
                target(name)?;
            }
            Kind::Dcl
        }
        _ => bail!("不支持或无法安全限定范围的 SQL，库操作请使用 oce_ddl"),
    };
    let mut guard = Guard {
        p,
        root: &stmt,
        reads: plan.reads || plan.returning,
    };
    if let ControlFlow::Break(reason) = stmt.visit(&mut guard) {
        bail!("{reason}");
    }
    plan.reads = guard.reads;
    Ok(plan)
}

// Walk every CTE, subquery, join and expression, including those inside DDL.
struct Guard<'a> {
    p: &'a Profile,
    root: &'a Statement,
    reads: bool,
}
type Check = ControlFlow<&'static str>;
impl Visitor for Guard<'_> {
    type Break = &'static str;
    fn pre_visit_statement(&mut self, s: &Statement) -> Check {
        if !std::ptr::eq(s, self.root) && !matches!(s, Statement::Query(_)) {
            return Check::Break("禁止嵌套写入或管理语句");
        }
        Check::Continue(())
    }
    fn pre_visit_select(&mut self, s: &ast::Select) -> Check {
        self.reads = true;
        if s.into.is_some() {
            return Check::Break("禁止 SELECT INTO");
        }
        Check::Continue(())
    }
    fn pre_visit_query(&mut self, q: &ast::Query) -> Check {
        if !q.locks.is_empty()
            || q.settings.is_some()
            || q.format_clause.is_some()
            || !q.pipe_operators.is_empty()
            || matches!(*q.body, ast::SetExpr::Table(_))
        {
            return Check::Break("不支持锁定、设置、格式或 TABLE 简写");
        }
        Check::Continue(())
    }
    fn pre_visit_relation(&mut self, name: &ObjectName) -> Check {
        if table(self.p, name).is_err() {
            return Check::Break("禁止跨库或动态表名");
        }
        Check::Continue(())
    }
    fn pre_visit_table_factor(&mut self, f: &ast::TableFactor) -> Check {
        use ast::TableFactor::*;
        match f {
            Table { args: None, .. } | Derived { .. } | NestedJoin { .. } => Check::Continue(()),
            _ => Check::Break("不支持表函数或动态数据源"),
        }
    }
    fn pre_visit_expr(&mut self, e: &ast::Expr) -> Check {
        if matches!(
            e,
            ast::Expr::In {
                target: ast::InTarget::Table { .. },
                ..
            }
        ) {
            return Check::Break("请使用 IN 子查询");
        }
        if let ast::Expr::Function(f) = e {
            let mut parts = f.name.0.as_slice();
            if parts.len() == 2
                && self.p.engine == Postgres
                && parts[0].as_ident().is_some_and(|i| i.value == "pg_catalog")
            {
                parts = &parts[1..];
            }
            if parts.len() != 1 || !parts[0].as_ident().is_some_and(|i| safe_function(&i.value)) {
                return Check::Break("原生 SQL 含未获支持的函数，不能确认其副作用");
            }
        }
        Check::Continue(())
    }
}

// Native SQL is still constrained to known scalar, analytic and metadata functions.
fn safe_function(name: &str) -> bool {
    const FUNCTIONS: &str = "
        count sum min max avg stddev variance round floor ceil ceiling abs sqrt pow power mod
        greatest least coalesce nullif if ifnull isnull multiif cast convert lower upper length
        char_length trim ltrim rtrim left right concat concat_ws substring substr replace
        split_part regexp_replace date_trunc date_part now current_date current_timestamp
        current_database current_schema timezone to_char to_date to_timestamp extract array_agg
        string_agg json_agg jsonb_agg json_build_object jsonb_build_object jsonb_extract_path_text
        jsonb_typeof to_json to_jsonb row_number rank dense_rank lag lead first_value last_value
        ntile bool_and bool_or pg_get_indexdef pg_get_constraintdef pg_get_viewdef pg_get_expr
        pg_get_partkeydef pg_size_pretty pg_total_relation_size pg_table_size pg_relation_size
        pg_indexes_size format_type obj_description col_description gen_random_uuid version tuple
        todate todatetime tostartofhour tostartofday tostartofmonth today yesterday tostring
        toint32 toint64 touint32 touint64 tofloat64 uniq uniqexact countif sumif argmin argmax
        grouparray first last last_row spread twa diff percentile";
    FUNCTIONS
        .split_ascii_whitespace()
        .any(|f| name.eq_ignore_ascii_case(f))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    sql: String,
}

impl Worker {
    pub(super) async fn native_sql(&mut self, args: Value) -> Result<Value> {
        let Request { sql } = serde_json::from_value(args)
            .map_err(|_| anyhow::anyhow!("仅接受 connection 和 sql 字符串"))?;
        let plan = analyze(&self.p, &sql)?;
        plan.check(self.policy.current())?;
        let read = plan.kind == Kind::Query;
        let pg;
        let client = if self.p.engine == Postgres {
            // Use a dedicated session so native SQL cannot change the structured read pool.
            let (c, g) = db::pg_connect(&self.p, read)
                .await
                .map_err(|_| anyhow::anyhow!("无法建立 PostgreSQL 连接"))?;
            c.batch_execute("SET search_path TO public")
                .await
                .map_err(|_| anyhow::anyhow!("无法设置默认 schema"))?;
            if read || plan.returning {
                // PostgreSQL's extended protocol rejects more than one statement. Use the
                // same session for text results after server-side validation.
                c.prepare(&sql).await.map_err(|_| {
                    anyhow::anyhow!("PostgreSQL 未通过单语句校验，请检查语法、对象和权限")
                })?;
            }
            pg = query::Client::Pg(c, g);
            &pg
        } else {
            query::Client::get(&self.p, &mut self.driver)
                .await
                .map_err(|_| anyhow::anyhow!("无法连接数据库"))?
        };
        plan.check(self.policy.current())?;
        if !read {
            self.fields = Default::default();
        }
        let result = execute(client, &self.p, &plan, &sql).await;
        let Ok(value) = result else {
            self.driver = None;
            if read {
                bail!("查询失败，请核对语法、权限和结果大小");
            }
            bail!("原生 SQL 执行未确认，请先核实结果，避免重复提交");
        };
        if !plan.removed.is_empty() {
            self.objects.retain(|t| !plan.removed.contains(t));
        }
        if let Some(t) = plan.added
            && !self.objects.contains(&t)
        {
            self.objects.push(t);
        }
        Ok(value)
    }
}

async fn execute(client: &query::Client, p: &Profile, plan: &Plan, sql: &str) -> Result<Value> {
    use query::Client;
    let read = plan.kind == Kind::Query;
    let mut grid = match client {
        Client::Pg(c, _) if !read && !plan.returning => {
            let affected = c.execute(sql, &[]).await?;
            return Ok(if plan.kind == Kind::Dml {
                json!({"affected":affected})
            } else {
                json!({"submitted":true})
            });
        }
        Client::Http(c) => db::http_sql(c, p, sql, false, read).await?,
        Client::Ws(c) if !read => {
            use taos::AsyncQueryable;
            let affected = c.exec(sql).await?;
            return Ok(if plan.kind == Kind::Dml {
                json!({"affected":affected})
            } else {
                json!({"submitted":true})
            });
        }
        _ => client.execute_sql(p, sql).await?,
    };
    if !read && !plan.returning {
        return Ok(json!({"submitted":true}));
    }
    let more = grid.limited || grid.rows.len() > 200;
    grid.rows.truncate(200);
    let mut result = json!({"columns":grid.cols,"rows":grid.rows,"more":more});
    if !read {
        if grid.limited {
            bail!("写入结果过大");
        }
        result["submitted"] = json!(true);
    }
    Ok(result)
}
