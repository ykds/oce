#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qualified() {
        assert_eq!(quote("a\"b"), "\"a\"\"b\"");
    }
    #[test]
    fn cursor_unicode() {
        assert_eq!(current("select '中;'; select 2;", 9), "select '中;'");
        assert_eq!(current("select '中;'; select 2;", 22), "select 2");
    }
    #[test]
    fn comments() {
        assert_eq!(current("select 1 /* ; */; select 2", 6), "select 1 /* ; */");
    }
    #[test]
    fn dollars() {
        assert_eq!(current("select $$;$$;select 2", 5), "select $$;$$");
    }
}
pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
pub fn current(s: &str, cursor: usize) -> &str {
    let pos = s.char_indices().nth(cursor).map_or(s.len(), |x| x.0);
    let (mut start, mut i, mut prev) = (0, 0, "");
    while i < s.len() {
        let r = &s[i..];
        let c = r.as_bytes()[0];
        if c == b';' {
            let v = s[start..i].trim();
            if !v.is_empty() {
                prev = v;
                if pos <= i {
                    return v;
                }
            }
            start = i + 1;
            i += 1;
            continue;
        }
        if r.starts_with("--") {
            i += r.find('\n').unwrap_or(r.len());
            continue;
        }
        if r.starts_with("/*") {
            i += r[2..].find("*/").map_or(r.len(), |x| x + 4);
            continue;
        }
        if matches!(c, b'\'' | b'"' | b'`') {
            i += r[1..].find(c as char).map_or(r.len(), |x| x + 2);
            continue;
        }
        if c == b'$' {
            if let Some(n) = r[1..].find('$') {
                let tag = &r[..n + 2];
                if r[1..n + 1].chars().all(|c| c.is_alphanumeric() || c == '_') {
                    i += r[tag.len()..]
                        .find(tag)
                        .map_or(r.len(), |x| x + 2 * tag.len());
                    continue;
                }
            }
        }
        i += r.chars().next().unwrap().len_utf8()
    }
    let v = s[start..].trim();
    if v.is_empty() { prev } else { v }
}

pub fn format_sql(source: &str, postgres: bool) -> String {
    use sqlformat::{Dialect, FormatOptions, Indent, QueryParams};
    let options = FormatOptions {
        dialect: if postgres {
            Dialect::PostgreSql
        } else {
            Dialect::Generic
        },
        indent: Indent::Spaces(4),
        lines_between_queries: 2,
        joins_as_top_level: true,
        max_inline_top_level: Some(42),
        ..Default::default()
    };
    sqlformat::format(source, &QueryParams::None, &options)
}

#[test]
fn format_preserves_literals_and_statements() {
    let input = "SELECT id, 'from  中' AS label FROM \"MyTable\" WHERE id = 42; SELECT 2;";
    let formatted = format_sql(input, true);
    assert!(formatted.contains("'from  中'") && formatted.contains("\"MyTable\""));
    assert!(formatted.contains("\nFROM") && formatted.contains("\nWHERE"));
    assert_eq!(formatted.matches(';').count(), 2);
    assert_eq!(format_sql(&formatted, true), formatted);
}

// Only paginate a single read query. Nested LIMITs and quoted identifiers
// belong to the user's expression, not to the outer result set.
pub fn pageable(source: &str) -> bool {
    read_query(source, true)
}
pub fn read_query(source: &str, paginate: bool) -> bool {
    scan_query(source, paginate, |_, _| {})
}

// Display hint only. Write targets always come from database metadata.
pub fn single_table(source: &str) -> Option<&str> {
    let mut table = None;
    let mut ambiguous = false;
    let valid = scan_query(source, false, |word, rest| match word {
        "FROM" if table.is_none() => table = Some(rest.trim_start()),
        "WITH" | "FROM" | "JOIN" | "UNION" | "INTERSECT" | "EXCEPT" => ambiguous = true,
        "," if table.is_some() => ambiguous = true,
        _ => {}
    });
    if !valid || ambiguous {
        return None;
    }
    let name = table?;
    let mut rest = name;
    loop {
        let first = rest.chars().next()?;
        if matches!(first, '"' | '`') {
            rest = &rest[1..];
            loop {
                rest = &rest[rest.find(first)? + 1..];
                if let Some(next) = rest.strip_prefix(first) {
                    rest = next;
                } else {
                    break;
                }
            }
        } else {
            let n = rest
                .find(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$'))
                .unwrap_or(rest.len());
            if n == 0 {
                return None;
            }
            rest = &rest[n..];
        }
        if let Some(next) = rest.strip_prefix('.') {
            rest = next;
        } else {
            break;
        }
    }
    if rest.trim_start().starts_with(['(', '.']) {
        return None;
    }
    Some(&name[..name.len() - rest.len()])
}

fn scan_query<'a>(source: &'a str, paginate: bool, mut outer: impl FnMut(&str, &'a str)) -> bool {
    let mut s = source.trim().trim_end_matches(';').trim_end();
    let (mut depth, mut started, mut select, mut from) = (0usize, false, false, false);
    while !s.is_empty() {
        if s.starts_with("--") || s.starts_with('#') {
            s = &s[s.find('\n').unwrap_or(s.len())..];
        } else if let Some(rest) = s.strip_prefix("/*") {
            let Some(end) = rest.find("*/") else {
                return false;
            };
            s = &rest[end + 2..];
        } else if let Some(rest) = s.strip_prefix('$')
            && let Some(n) = rest.find('$')
            && rest[..n].chars().all(|c| c.is_alphanumeric() || c == '_')
        {
            let tag = &s[..n + 2];
            let Some(end) = s[tag.len()..].find(tag) else {
                return false;
            };
            s = &s[end + 2 * tag.len()..];
        } else {
            let c = s.chars().next().unwrap();
            if c.is_ascii_alphabetic() || c == '_' {
                let end = s
                    .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
                    .unwrap_or(s.len());
                let word = s[..end].to_ascii_uppercase();
                if !started && !matches!(word.as_str(), "WITH" | "SELECT") {
                    return false;
                }
                started = true;
                if depth == 0 {
                    outer(&word, &s[end..]);
                }
                match word.as_str() {
                    "UPDATE" | "INSERT" | "DELETE" | "MERGE" | "INTO" => return false,
                    "LIMIT" | "OFFSET" | "FETCH" | "FORMAT" | "SETTINGS" | "FOR" | "SLIMIT"
                    | "SOFFSET"
                        if depth == 0
                            && (paginate
                                || matches!(word.as_str(), "FOR" | "FORMAT" | "SETTINGS")) =>
                    {
                        return false;
                    }
                    "SELECT" if depth == 0 => select = true,
                    "FROM" | "UNION" | "GENERATE_SERIES" | "UNNEST" | "ARRAYJOIN" if depth == 0 => {
                        from = true
                    }
                    _ => {}
                }
                s = &s[end..];
                continue;
            }
            s = &s[c.len_utf8()..];
            match c {
                '\'' | '"' | '`' => loop {
                    let Some(next) = s.chars().next() else {
                        return false;
                    };
                    s = &s[next.len_utf8()..];
                    if next == c {
                        if let Some(rest) = s.strip_prefix(c) {
                            s = rest;
                        } else {
                            break;
                        }
                    } else if next == '\\'
                        && let Some(ch) = s.chars().next()
                    {
                        s = &s[ch.len_utf8()..];
                    }
                },
                ',' if depth == 0 => outer(",", s),
                '(' => depth += 1,
                ')' if depth > 0 => depth -= 1,
                ')' | ';' => return false,
                _ => {}
            }
        }
    }
    select && from && depth == 0
}

#[test]
fn only_outer_read_queries_get_default_pages() {
    for q in [
        "SELECT * FROM t;",
        "SELECT generate_series(1, 5000)",
        "WITH t AS (select * from x limit 2) SELECT * FROM t",
        "select 'limit', $$ offset $$ from \"limit\" -- LIMIT 1",
        "select * from (select * from a limit 1) b",
    ] {
        assert!(pageable(q), "{q}");
    }
    for q in [
        "select * from t LIMIT 25 OFFSET 5",
        "select * from t offset 5",
        "select * from t fetch first 2 rows only",
        "delete from t returning *",
        "with t as (delete from x returning *) select * from t",
        "select * from t; select * from b",
        "SHOW TABLES",
        "select * from t for update",
    ] {
        assert!(!pageable(q), "{q}");
    }
}

#[test]
fn displayed_table_ignores_literals_and_ambiguous_queries() {
    assert_eq!(
        single_table("select 'from bad', id FROM \"a b\".\"设备\" where id=1"),
        Some("\"a b\".\"设备\"")
    );
    assert_eq!(
        single_table("SELECT * FROM `meters` LIMIT 2"),
        Some("`meters`")
    );
    for q in [
        "select * from a join b using (id)",
        "select * from a,b",
        "select * from (select * from a) t",
        "select * from a union select * from b",
    ] {
        assert_eq!(single_table(q), None);
    }
}
