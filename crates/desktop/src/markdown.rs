//! Presentation only. Never interpret a model string as HTML or a command.
use serde::Serialize;
use std::time::{Duration, Instant};

// Keep the raw prefix so a delimiter split between tokens can be reinterpreted.
// The final reply always bypasses the refresh limit.
#[derive(Default)]
pub struct Draft {
    source: String,
    rendered: Option<Instant>,
}

impl Draft {
    pub fn push(&mut self, delta: &str) -> Option<Vec<Part>> {
        self.source.push_str(delta);
        if self
            .rendered
            .is_some_and(|last| last.elapsed() < Duration::from_millis(40))
        {
            return None;
        }
        self.rendered = Some(Instant::now());
        Some(parse(&self.source))
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Part {
    Text(String),
    Element {
        tag: &'static str,
        children: Vec<Part>,
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
}

fn element(tag: &'static str, children: Vec<Part>) -> Part {
    Part::Element {
        tag,
        children,
        value: None,
    }
}

fn labeled(tag: &'static str, children: Vec<Part>, label: &str) -> Part {
    Part::Element {
        tag,
        children,
        value: Some(label.to_owned()),
    }
}

const DEPTH: usize = 12;

fn span(source: &str, depth: usize) -> Option<(usize, Part)> {
    if source.starts_with('`') {
        let marker = &source[..source.bytes().take_while(|&b| b == b'`').count()];
        let body = &source[marker.len()..];
        let end = body.find(marker)?;
        return Some((
            end + 2 * marker.len(),
            element("code", vec![Part::Text(body[..end].replace('\n', " "))]),
        ));
    }
    let image = source.starts_with("![");
    if image || source.starts_with('[') {
        let (label, tail) = source[1 + usize::from(image)..].split_once("](")?;
        if label.contains(['[', ']', '\n']) {
            return None;
        }
        let (url, rest) = tail.split_once(')')?;
        if url.contains(['(', '\n']) {
            return None;
        }
        let url = url.trim().trim_matches(['<', '>']);
        let content = inline(label, depth + 1);
        let part = if !image && (url.starts_with("https://") || url.starts_with("http://")) {
            labeled("link", content, url)
        } else {
            element("span", content)
        };
        return Some((source.len() - rest.len(), part));
    }
    let marker = ["***", "___", "**", "__", "~~", "*", "_"]
        .into_iter()
        .find(|m| source.starts_with(m))?;
    let tail = &source[marker.len()..];
    if tail.starts_with(char::is_whitespace) {
        return None;
    }
    let mut end = tail.find(marker)?;
    if marker.len() == 2 && tail[end + 2..].starts_with(&marker[..1]) {
        end += 1;
    }
    let body = &tail[..end];
    if body.is_empty() || body.ends_with(char::is_whitespace) {
        return None;
    }
    let inner = inline(body, depth + 1);
    let part = match marker {
        "~~" => element("del", inner),
        "*" | "_" => element("em", inner),
        "***" | "___" => element("strong", vec![element("em", inner)]),
        _ => element("strong", inner),
    };
    Some((end + 2 * marker.len(), part))
}

fn inline(source: &str, depth: usize) -> Vec<Part> {
    if depth >= DEPTH {
        return vec![Part::Text(source.to_owned())];
    }
    let mut result = Vec::new();
    let mut text = String::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        if c == '\\'
            && let Some(next) = after.chars().next().filter(char::is_ascii_punctuation)
        {
            text.push(next);
            rest = &after[1..];
            continue;
        }
        let in_word = c == '_'
            && text.ends_with(char::is_alphanumeric)
            && after.starts_with(char::is_alphanumeric);
        if !in_word
            && matches!(c, '*' | '_' | '~' | '`' | '[' | '!')
            && let Some((n, part)) = span(rest, depth)
        {
            if !text.is_empty() {
                result.push(Part::Text(std::mem::take(&mut text)));
            }
            result.push(part);
            rest = &rest[n..];
        } else {
            // Keep an unmatched run of punctuation literal, even mid-stream.
            text.push(c);
            rest = after;
            if matches!(c, '*' | '_' | '~' | '`') {
                let next = rest.trim_start_matches(c);
                text.push_str(&rest[..rest.len() - next.len()]);
                rest = next;
            }
        }
    }
    if !text.is_empty() {
        result.push(Part::Text(text));
    }
    result
}

fn marker(line: &str) -> Option<(&str, &str)> {
    let c = line.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let rest = line.trim_start_matches(c);
    let width = line.len() - rest.len();
    (width >= 3).then_some((&line[..width], rest.trim()))
}

const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];

fn heading(line: &str) -> Option<Part> {
    let title = line.trim_start_matches('#');
    let level = line.len() - title.len();
    if !(1..=6).contains(&level) || !title.starts_with(char::is_whitespace) {
        return None;
    }
    let name = title.trim_end_matches('#');
    let name = if name.ends_with(char::is_whitespace) {
        name
    } else {
        title
    };
    Some(element(HEADINGS[level - 1], inline(name.trim(), 0)))
}

fn rule(line: &str) -> bool {
    let Some(c @ ('-' | '*' | '_')) = line.chars().next() else {
        return false;
    };
    line.chars().all(|ch| ch == c || ch.is_whitespace()) && line.matches(c).count() >= 3
}

fn bullet(line: &str) -> Option<(Option<u32>, &str)> {
    let (prefix, body) = line.split_once([' ', '\t'])?;
    if matches!(prefix, "-" | "+" | "*") {
        return Some((None, body.trim_start()));
    }
    let n = prefix.strip_suffix(['.', ')'])?;
    if n.len() > 9 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((Some(n.parse().ok()?), body.trim_start()))
}

fn list(lines: &[&str], depth: usize, number: Option<u32>) -> (usize, Part) {
    let mut items = Vec::new();
    let mut i = 0;
    while let Some((n, body)) = lines.get(i).and_then(|line| bullet(line)) {
        if n.is_some() != number.is_some() {
            break;
        }
        let mut item = vec![body];
        i += 1;
        while let Some(line) = lines.get(i) {
            if line.trim().is_empty() {
                i += 1;
                if !lines.get(i).is_some_and(|s| s.starts_with(' ')) {
                    break;
                }
                item.push("");
            } else if let Some(rest) = line.strip_prefix(' ') {
                item.push(rest.strip_prefix(' ').unwrap_or(rest));
                i += 1;
            } else {
                break;
            }
        }
        items.push(element("li", blocks(&item, depth + 1)));
    }
    let list = match number {
        Some(start) => labeled("ol", items, &start.to_string()),
        None => element("ul", items),
    };
    (i, list)
}

fn cells(line: &str) -> Vec<&str> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut start = 0;
    let mut code = false;
    let mut result = Vec::new();
    for (i, c) in line.char_indices() {
        if i != 0 && line.as_bytes()[i - 1] == b'\\' {
            continue;
        }
        if c == '`' {
            code = !code;
        }
        if c == '|' && !code {
            result.push(line[start..i].trim());
            start = i + 1;
        }
    }
    if start < line.len() {
        result.push(line[start..].trim());
    }
    result
}

fn table(lines: &[&str]) -> Option<(usize, Part)> {
    let sep = lines.get(1)?.trim();
    if !lines[0].contains('|') || !sep.contains('|') || !sep.contains("---") {
        return None;
    }
    let header = cells(lines[0]);
    let align = cells(sep);
    if header.is_empty()
        || header.len() != align.len()
        || !align.iter().all(|s| {
            let dashes = s.trim_matches(':');
            dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
        })
    {
        return None;
    }
    let row = |fields: Vec<&str>, tag| {
        element(
            "tr",
            fields
                .into_iter()
                .zip(&align)
                .map(|(field, col)| {
                    let side = match (col.starts_with(':'), col.ends_with(':')) {
                        (true, true) => "center",
                        (_, true) => "right",
                        _ => "left",
                    };
                    labeled(tag, inline(field, 0), side)
                })
                .collect(),
        )
    };
    let rows: Vec<_> = lines[2..]
        .iter()
        .take_while(|s| s.contains('|'))
        .map(|s| row(cells(s), "td"))
        .collect();
    Some((
        rows.len() + 2,
        element(
            "table",
            vec![
                element("thead", vec![row(header, "th")]),
                element("tbody", rows),
            ],
        ),
    ))
}

fn blocks(lines: &[&str], depth: usize) -> Vec<Part> {
    if depth >= DEPTH {
        return vec![Part::Text(lines.join("\n"))];
    }
    let mut out = Vec::new();
    let mut paragraph = Vec::new();
    let flush = |out: &mut Vec<Part>, p: &mut Vec<&str>| {
        if !p.is_empty() {
            out.push(element("p", inline(&p.join("\n"), 0)));
            p.clear();
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        let next = lines.get(i + 1).map(|s| s.trim()).unwrap_or_default();
        let (used, block) = if line.is_empty() {
            flush(&mut out, &mut paragraph);
            i += 1;
            continue;
        } else if let Some((open, info)) = marker(line) {
            let code = &lines[i + 1..];
            let end = code
                .iter()
                .position(|s| {
                    s.trim()
                        .strip_prefix(open)
                        .is_some_and(|more| more.bytes().all(|b| b == open.as_bytes()[0]))
                })
                .unwrap_or(code.len());
            let lang = info.split_whitespace().next().unwrap_or_default();
            (
                1 + end + usize::from(end < code.len()),
                labeled("pre", vec![Part::Text(code[..end].join("\n"))], lang),
            )
        } else if let Some(title) = heading(line) {
            (1, title)
        } else if rule(line) {
            (1, element("hr", vec![]))
        } else if line.starts_with('>') {
            let quotes: Vec<_> = lines[i..]
                .iter()
                .map_while(|s| {
                    s.trim_start()
                        .strip_prefix('>')
                        .map(|v| v.strip_prefix(' ').unwrap_or(v))
                })
                .collect();
            (
                quotes.len(),
                element("blockquote", blocks(&quotes, depth + 1)),
            )
        } else if let Some((start, _)) = bullet(lines[i]) {
            list(&lines[i..], depth, start)
        } else if let Some(data) = table(&lines[i..]) {
            data
        } else if next.len() >= 2
            && (next.trim_matches('-').is_empty() || next.trim_matches('=').is_empty())
        {
            (
                2,
                element(
                    if next.starts_with('=') { "h1" } else { "h2" },
                    inline(line, 0),
                ),
            )
        } else {
            paragraph.push(lines[i]);
            i += 1;
            continue;
        };
        flush(&mut out, &mut paragraph);
        out.push(block);
        i += used;
    }
    flush(&mut out, &mut paragraph);
    out
}

pub fn parse(source: &str) -> Vec<Part> {
    blocks(&source.lines().collect::<Vec<_>>(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn render(source: &str) -> Value {
        json!(parse(source))
    }

    #[test]
    fn headings_and_inline_marks_preserve_escaped_and_literal_text() {
        let doc = render(
            "### Résumé\r\n\r\n**Café** *été* ~~froid~~ `foo_bar` \\*mot\\* snake_case et nom_long",
        );
        assert_eq!(doc[0], json!({"tag":"h3","children":["Résumé"]}));
        let body = &doc[1]["children"];
        assert_eq!(body[0]["tag"], "strong");
        assert_eq!(body[2]["tag"], "em");
        assert_eq!(body[4]["tag"], "del");
        assert_eq!(body[6]["tag"], "code");
        assert_eq!(body[7], " *mot* snake_case et nom_long");
        assert_eq!(render("Titre\n--")[0]["tag"], "h2");
        assert_eq!(render("Voici\n-")[0]["tag"], "p");
        assert_eq!(render("Voici\n- item")[1]["tag"], "ul");
    }

    #[test]
    fn partial_response_is_reparsed_after_delimiters_arrive() {
        let mut draft = Draft::default();
        assert_eq!(json!(draft.push("**bon"))[0]["children"][0], "**bon");
        draft.push("jour");
        draft.rendered = None;
        assert_eq!(json!(draft.push("**")), render("**bonjour**"));
        let start = "```html\n  <b>**brut** & texte</b>";
        let pre = render(start);
        assert_eq!(
            pre[0],
            json!({"tag":"pre","value":"html","children":["  <b>**brut** & texte</b>"]})
        );
        assert_eq!(pre, render(&format!("{start}\n```")));
    }

    #[test]
    fn nested_lists_quotes_and_tables_keep_content_and_alignment() {
        let doc = render(
            "3. Parent\n  - Enfant\n4. Suite\n\n> **À retenir**\n\n---\n\n|Clé|Valeur|\n|:---|---:|\n|a\\|b|`x|y`|",
        );
        assert_eq!(doc[0]["tag"], "ol");
        assert_eq!(doc[0]["value"], "3");
        assert_eq!(doc[0]["children"][0]["children"][1]["tag"], "ul");
        assert_eq!(doc[1]["tag"], "blockquote");
        assert_eq!(doc[2]["tag"], "hr");
        assert_eq!(doc[3]["tag"], "table");
        let cells = &doc[3]["children"][1]["children"][0]["children"];
        assert_eq!(cells[0]["children"][0], "a|b");
        assert_eq!(cells[1]["value"], "right");
        assert_eq!(cells[1]["children"][0]["children"][0], "x|y");
    }

    #[test]
    fn model_markup_and_images_have_no_executable_representation() {
        let doc = render(
            "<script>bad()</script>\n\n![photo](https://test.invalid/p) [x](javascript:bad) [site](https://test.invalid/)",
        );
        assert_eq!(doc[0]["children"][0], "<script>bad()</script>");
        let parts = &doc[1]["children"];
        assert_eq!(parts[0], json!({"tag":"span","children":["photo"]}));
        assert_eq!(parts[2], json!({"tag":"span","children":["x"]}));
        assert_eq!(parts[4]["tag"], "link");
        assert_eq!(parts[4]["value"], "https://test.invalid/");
        assert!(parse("").is_empty());
        assert_eq!(parse(&">".repeat(8192)).len(), 1);
    }
}
