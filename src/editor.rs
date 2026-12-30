use super::*;
pub(crate) mod columns;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plain,
    Keyword,
    Number,
    String,
    Function,
    Comment,
    Identifier,
}

fn token(src: &str) -> (&str, Kind) {
    use Kind::*;
    let first = src.chars().next().unwrap();
    let end = |cond: fn(char) -> bool| src.find(|c| !cond(c)).unwrap_or(src.len());
    let (len, kind) = if src.starts_with("--") {
        (src.find('\n').unwrap_or(src.len()), Comment)
    } else if let Some(rest) = src.strip_prefix("/*") {
        (rest.find("*/").map_or(src.len(), |i| i + 4), Comment)
    } else if let Some(rest) = src.strip_prefix('$')
        && let Some(i) = rest.find('$')
        && rest[..i].chars().all(|c| c.is_alphanumeric() || c == '_')
    {
        let tag = &src[..i + 2];
        let end = src[tag.len()..]
            .find(tag)
            .map_or(src.len(), |n| n + 2 * tag.len());
        (end, String)
    } else if matches!(first, '\'' | '"' | '`') {
        let mut it = src.char_indices().skip(1).peekable();
        let mut len = src.len();
        while let Some((i, ch)) = it.next() {
            if ch == '\\' {
                it.next();
            } else if ch == first {
                if it.peek().is_some_and(|(_, c)| *c == first) {
                    it.next();
                } else {
                    len = i + 1;
                    break;
                }
            }
        }
        (len, if first == '\'' { String } else { Identifier })
    } else if first.is_ascii_digit() {
        (end(|ch| ch.is_ascii_digit() || ch == '.'), Number)
    } else if first.is_alphabetic() || first == '_' {
        let len = end(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$');
        let kind = match src[..len].to_ascii_uppercase().as_str() {
            "SELECT" | "FROM" | "WHERE" | "ORDER" | "BY" | "GROUP" | "AS" | "INSERT" | "UPDATE"
            | "DELETE" | "INTO" | "CREATE" | "TABLE" | "JOIN" | "ON" | "LIMIT" | "AND" | "OR"
            | "SHOW" | "NULL" | "TRUE" | "FALSE" | "WITH" | "DISTINCT" | "BETWEEN" | "CASE"
            | "WHEN" | "THEN" | "ELSE" | "END" | "ASC" | "DESC" | "IN" | "IS" | "NOT" | "LIKE"
            | "ILIKE" | "HAVING" | "UNION" | "ALL" | "LEFT" | "RIGHT" | "INNER" | "OUTER"
            | "FULL" | "OFFSET" | "VALUES" | "SET" | "RETURNING" | "DESCRIBE" => Keyword,
            _ if src[len..].starts_with('(') => Function,
            _ => Plain,
        };
        (len, kind)
    } else if first.is_whitespace() {
        (end(char::is_whitespace), Plain)
    } else {
        (first.len_utf8(), Plain)
    };
    (&src[..len], kind)
}

// Use the highlighter's token boundaries so comments and literals cannot change
// the completion context. Only the statement up to the caret matters.
pub fn completion_tokens<'a>(mut sql: &'a str, word: &str) -> Option<Vec<&'a str>> {
    let mut tokens = Vec::new();
    while !sql.is_empty() {
        let (part, kind) = token(sql);
        sql = &sql[part.len()..];
        if sql.is_empty() {
            if part == "." && word.is_empty() {
                tokens.push(part);
                return Some(tokens);
            }
            return (!word.is_empty()
                && part == word
                && matches!(kind, Kind::Plain | Kind::Keyword))
            .then_some(tokens);
        }
        if part == ";" {
            tokens.clear();
        } else if kind != Kind::Comment && !part.trim().is_empty() {
            tokens.push(part);
        }
    }
    None
}

pub fn highlight(ui: &Ui, mut src: &str, width: f32) -> std::sync::Arc<Galley> {
    let dark = ui.visuals().dark_mode;
    let mut job = text::LayoutJob::default();
    while !src.is_empty() {
        let (word, kind) = token(src);
        let color = match kind {
            Kind::Keyword => brand::accent(ui),
            Kind::Number => {
                if dark {
                    Color32::from_rgb(255, 190, 109)
                } else {
                    Color32::from_rgb(173, 79, 8)
                }
            }
            Kind::String => {
                if dark {
                    Color32::from_rgb(99, 220, 177)
                } else {
                    Color32::from_rgb(8, 119, 85)
                }
            }
            Kind::Function => {
                if dark {
                    Color32::from_rgb(208, 160, 255)
                } else {
                    Color32::from_rgb(123, 56, 189)
                }
            }
            Kind::Comment => brand::muted(ui),
            Kind::Identifier => {
                if dark {
                    Color32::from_rgb(143, 209, 241)
                } else {
                    Color32::from_rgb(26, 88, 125)
                }
            }
            Kind::Plain => ui.visuals().text_color(),
        };
        job.append(
            word,
            0.,
            TextFormat {
                font_id: FontId::monospace(14.),
                line_height: Some(22.),
                color,
                ..Default::default()
            },
        );
        src = &src[word.len()..];
    }
    job.wrap.max_width = width;
    ui.fonts(|f| f.layout_job(job))
}

#[test]
fn highlights_without_altering_text() {
    use Kind::*;
    for (s, expected, kind) in [
        ("select 1", "select", Keyword),
        ("COUNT(*)", "COUNT", Function),
        ("12.5,", "12.5", Number),
        ("'中''文' AS", "'中''文'", String),
        ("$q$from t;$q$ AS", "$q$from t;$q$", String),
        ("-- SELECT\nx", "-- SELECT", Comment),
        ("/* 表 */1", "/* 表 */", Comment),
        ("\"FROM\".", "\"FROM\"", Identifier),
        ("未关闭", "未关闭", Plain),
    ] {
        assert_eq!(token(s), (expected, kind));
    }
}

pub fn execute_button(ui: &mut Ui) -> bool {
    let hint = Hotkey::Run.label(ui.ctx()).replace("Enter", "↵");
    let width = ui
        .painter()
        .layout_no_wrap(hint.clone(), FontId::proportional(12.), Color32::WHITE)
        .size()
        .x
        .max(24.)
        + 14.;
    let (rect, r) = ui.allocate_exact_size(vec2(66. + width, 31.), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "执行"));
    let p = ui.painter();
    let k = ui
        .ctx()
        .animate_bool_with_time(r.id.with("over"), r.hovered() || r.has_focus(), 0.1);
    p.rect_filled(
        rect,
        8.,
        BLUE.lerp_to_gamma(Color32::from_rgb(78, 79, 177), k),
    );
    let a = rect.left_center() + vec2(16., 0.);
    p.add(Shape::convex_polygon(
        vec![a + vec2(-4., -5.), a + vec2(5., 0.), a + vec2(-4., 5.)],
        Color32::WHITE,
        Stroke::NONE,
    ));
    p.text(
        a + vec2(11., 0.),
        Align2::LEFT_CENTER,
        "执行",
        FontId::proportional(14.),
        Color32::WHITE,
    );
    let key = Rect::from_center_size(
        rect.right_center() - vec2(6. + width / 2., 0.),
        vec2(width, 19.),
    );
    p.rect_filled(key, 4., Color32::from_black_alpha(26));
    p.text(
        key.center(),
        Align2::CENTER_CENTER,
        hint,
        FontId::proportional(12.),
        Color32::WHITE,
    );
    r.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("执行选区或当前语句")
        .clicked()
}
