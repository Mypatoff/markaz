//! The three UI languages. Texts live in `i18n/{uz,ru,en}.json` (built into the program) as flat
//! `"area.name": "text"` pairs; `{name}` marks a value filled in by the code.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Lang {
    Uz,
    Ru,
    En,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Uz, Lang::Ru, Lang::En];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Uz => "uz",
            Lang::Ru => "ru",
            Lang::En => "en",
        }
    }

    /// The language's name in itself, for the language switcher.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Uz => "O'zbekcha",
            Lang::Ru => "Русский",
            Lang::En => "English",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|lang| lang.code() == code)
    }
}

type Dictionary = HashMap<String, String>;

static DICTIONARIES: LazyLock<HashMap<Lang, Dictionary>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    all.insert(Lang::Uz, parse(include_str!("../i18n/uz.json")));
    all.insert(Lang::Ru, parse(include_str!("../i18n/ru.json")));
    all.insert(Lang::En, parse(include_str!("../i18n/en.json")));
    all
});

fn parse(json: &str) -> Dictionary {
    // A broken file is a programming mistake, and the tests load every file.
    serde_json::from_str(json).expect("an i18n file is not valid JSON")
}

/// The text for `key` in `lang`. A missing key shows the key itself, so it is easy to spot
/// (and the tests make sure that never ships).
pub fn get(lang: Lang, key: &str) -> &'static str {
    match DICTIONARIES[&lang].get(key) {
        Some(text) => text.as_str(),
        None => {
            tracing::warn!("missing text {key:?} in {}", lang.code());
            // Leaking is fine: it only happens for a missing key, which the tests forbid.
            Box::leak(key.to_owned().into_boxed_str())
        }
    }
}

/// True when `key` exists (in English, and so in every language - a test makes sure).
pub fn has(key: &str) -> bool {
    DICTIONARIES[&Lang::En].contains_key(key)
}

/// Like `get`, then replaces `{name}` placeholders with values.
pub fn format(lang: Lang, key: &str, values: &[(&str, &str)]) -> String {
    let mut text = get(lang, key).to_owned();
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn keys(lang: Lang) -> BTreeSet<&'static str> {
        DICTIONARIES[&lang].keys().map(String::as_str).collect()
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let Some(len) = rest[start..].find('}') else {
                break;
            };
            found.insert(rest[start..start + len + 1].to_owned());
            rest = &rest[start + len + 1..];
        }
        found
    }

    #[test]
    fn every_language_has_exactly_the_english_keys() {
        let english = keys(Lang::En);
        for lang in Lang::ALL {
            let other = keys(lang);
            let missing: Vec<_> = english.difference(&other).collect();
            let extra: Vec<_> = other.difference(&english).collect();
            assert!(missing.is_empty(), "{} is missing {missing:?}", lang.code());
            assert!(
                extra.is_empty(),
                "{} has keys English does not: {extra:?}",
                lang.code()
            );
        }
    }

    #[test]
    fn texts_are_filled_and_keep_their_placeholders() {
        for (key, english) in &DICTIONARIES[&Lang::En] {
            for lang in Lang::ALL {
                let text = get(lang, key);
                assert!(!text.trim().is_empty(), "{} {key} is empty", lang.code());
                assert_eq!(
                    placeholders(text),
                    placeholders(english),
                    "{} {key} has different {{placeholders}} than English",
                    lang.code()
                );
            }
        }
    }

    /// Every `p.t("...")` / `p.t_with("...")` used in a template must exist (askama cannot check this at compile time).
    #[test]
    fn every_key_used_in_templates_exists() {
        let english = keys(Lang::En);
        let mut used = Vec::new();
        collect_template_keys(std::path::Path::new("templates"), &mut used);
        assert!(
            !used.is_empty(),
            "no p.t(\"...\") calls found in templates/"
        );
        for (file, key) in used {
            assert!(
                english.contains(key.as_str()),
                "{file}: unknown text key {key:?}"
            );
        }
    }

    fn collect_template_keys(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect_template_keys(&path, out);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for call in ["p.t(\"", "p.t_with(\""] {
                let mut rest = text.as_str();
                while let Some(start) = rest.find(call) {
                    rest = &rest[start + call.len()..];
                    let end = rest.find('"').unwrap();
                    out.push((path.display().to_string(), rest[..end].to_owned()));
                    rest = &rest[end..];
                }
            }
        }
    }

    #[test]
    fn format_fills_placeholders() {
        assert_eq!(
            format(Lang::En, "login.locked", &[("seconds", "42")]),
            "Too many wrong passwords. Try again in 42 seconds."
        );
    }
}
