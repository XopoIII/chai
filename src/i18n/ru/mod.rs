//! Russian catalog loaded from `ru.tsv` and the help screen from `help.txt`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// One template catalog entry with its literal parts around placeholders.
enum Entry {
    Template {
        parts: Vec<&'static str>,
        translation: &'static str,
    },
}

struct Catalog {
    exact: BTreeMap<&'static str, &'static str>,
    templates: Vec<Entry>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(load)
}

struct PendingTemplate {
    source: &'static str,
    parts: Vec<&'static str>,
    translation: &'static str,
}

fn load() -> Catalog {
    let mut exact = BTreeMap::new();
    let mut templates: Vec<PendingTemplate> = Vec::new();
    for line in include_str!("ru.tsv").lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((source, translation)) = line.split_once('\t') else {
            continue;
        };
        let source = unescape(source);
        let translation = unescape(translation);
        // `ru.tsv` is included as a static string, so leaked slices live for
        // the whole process and match the `'static` fields of the catalog.
        let source: &'static str = Box::leak(source.into_boxed_str());
        let translation: &'static str = Box::leak(translation.into_boxed_str());
        let parts = split_template(source);
        if let Some(parts) = parts {
            templates.push(PendingTemplate {
                source,
                parts,
                translation,
            });
        } else {
            exact.insert(source, translation);
        }
    }
    templates.sort_by_key(|entry| std::cmp::Reverse(entry.source.len()));
    let templates = templates
        .into_iter()
        .map(|entry| Entry::Template {
            parts: entry.parts,
            translation: entry.translation,
        })
        .collect();
    Catalog { exact, templates }
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') | None => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// Splits a template such as `"not listening on 127.0.0.1:{port}"` into literal
/// parts around its deepest-brace placeholders. Returns `None` when the source
/// has no placeholders or uses escaped `{{`/`}}` braces.
fn split_template(source: &'static str) -> Option<Vec<&'static str>> {
    if source.contains("{{") || source.contains("}}") {
        return None;
    }
    let mut parts = Vec::new();
    let bytes = source.as_bytes();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut count = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'{' {
            index += 1;
            continue;
        }
        let close = source[index..].find('}').map(|offset| index + offset)?;
        if source[index + 1..close].contains('{') {
            return None;
        }
        parts.push(&source[start..index]);
        start = close + 1;
        index = close + 1;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    parts.push(&source[start..]);
    Some(parts)
}

fn match_template<'a>(parts: &[&str], text: &'a str) -> Option<Vec<&'a str>> {
    let first = parts.first()?;
    let last = parts.last()?;
    if parts.len() < 2 || !text.starts_with(first) || !text.ends_with(last) {
        return None;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    let mut captures = Vec::with_capacity(parts.len() - 1);
    for part in &parts[1..parts.len() - 1] {
        let position = rest.find(part)?;
        captures.push(&rest[..position]);
        rest = &rest[position + part.len()..];
    }
    captures.push(rest);
    Some(captures)
}

fn fill(translation: &str, captures: &[&str]) -> Option<String> {
    let mut out = String::with_capacity(translation.len() + captures.len() * 8);
    let mut rest = translation;
    let mut index = 0usize;
    while let Some(position) = rest.find("{}") {
        out.push_str(&rest[..position]);
        let capture = captures.get(index)?;
        out.push_str(capture);
        rest = &rest[position + 2..];
        index += 1;
    }
    out.push_str(rest);
    if index != captures.len() {
        return None;
    }
    Some(out)
}

/// Translates one rendered English string, when the catalog has a match.
pub(super) fn translate(text: &str) -> Option<String> {
    let catalog = catalog();
    if let Some(&translated) = catalog.exact.get(text) {
        return Some(translated.to_owned());
    }
    for Entry::Template { parts, translation } in &catalog.templates {
        if let Some(captures) = match_template(parts, text)
            && let Some(filled) = fill(translation, &captures)
        {
            return Some(filled);
        }
    }
    None
}

/// A short age with Russian unit abbreviations.
pub(super) fn age(seconds: u64) -> String {
    if seconds < 90 {
        format!("{seconds} с")
    } else if seconds < 5_400 {
        format!("{} мин", seconds / 60)
    } else {
        format!("{} ч", seconds / 3_600)
    }
}

/// Russian plural for `domain`: 1 домен, 2 домена, 5 доменов.
pub(super) fn domains(count: usize) -> String {
    let word = if count % 10 == 1 && count % 100 != 11 {
        "домен"
    } else if (2..=4).contains(&(count % 10)) && !(12..=14).contains(&(count % 100)) {
        "домена"
    } else {
        "доменов"
    };
    format!("{count} {word}")
}

/// The Russian help screen.
pub(super) fn help() -> &'static str {
    include_str!("help.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_has_two_columns_and_matching_placeholders() {
        for (line_number, line) in include_str!("ru.tsv").lines().enumerate() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((source, translation)) = line.split_once('\t') else {
                panic!("ru.tsv:{}: missing tab", line_number + 1);
            };
            let source_marks = split_template(Box::leak(unescape(source).into_boxed_str()))
                .map_or(0, |parts| parts.len() - 1);
            let translation_marks = translation.matches("{}").count();
            assert_eq!(
                source_marks,
                translation_marks,
                "ru.tsv:{}: placeholder count differs: {source:?}",
                line_number + 1
            );
        }
    }

    #[test]
    fn exact_and_template_entries_resolve() {
        assert!(translate("zqxjv").is_none());
        assert_eq!(
            translate("service: running").as_deref(),
            Some("служба: запущена")
        );
        assert_eq!(
            translate("not listening on 127.0.0.1:8899").as_deref(),
            Some("не слушает 127.0.0.1:8899")
        );
        assert_eq!(
            translate("4 domains routed").as_deref(),
            Some("маршрутизировано доменов: 4")
        );
    }

    #[test]
    fn russian_age_and_domain_plurals_agree() {
        assert_eq!(age(30), "30 с");
        assert_eq!(age(180), "3 мин");
        assert_eq!(age(7_200), "2 ч");
        assert_eq!(domains(1), "1 домен");
        assert_eq!(domains(3), "3 домена");
        assert_eq!(domains(11), "11 доменов");
        assert_eq!(domains(24), "24 домена");
        assert_eq!(domains(25), "25 доменов");
    }
}
