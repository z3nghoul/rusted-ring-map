//! Interface texts by key.
//!
//! `locales/*.json` are built into the program. `*.json` files in the `locales` folder next to the
//! database are picked up at startup: a new language code adds a language, an existing one changes
//! its texts. Format: a flat "key -> text" object, placeholders as `{name}`.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{LazyLock, RwLock},
};

use gpui_kit::SharedString;
use tracker_core::Error;

// In gpui, line wrapping breaks the order of mixed Arabic and Latin runs.
const BUILTIN: [(&str, &str); 14] = [
    ("en", include_str!("../../../locales/en.json")),
    ("ru", include_str!("../../../locales/ru.json")),
    ("fr", include_str!("../../../locales/fr.json")),
    ("de", include_str!("../../../locales/de.json")),
    ("it", include_str!("../../../locales/it.json")),
    ("ja", include_str!("../../../locales/ja.json")),
    ("ko", include_str!("../../../locales/ko.json")),
    ("pl", include_str!("../../../locales/pl.json")),
    ("es-419", include_str!("../../../locales/es-419.json")),
    ("es", include_str!("../../../locales/es.json")),
    ("pt-BR", include_str!("../../../locales/pt-BR.json")),
    ("zh-CN", include_str!("../../../locales/zh-CN.json")),
    ("zh-TW", include_str!("../../../locales/zh-TW.json")),
    ("th", include_str!("../../../locales/th.json")),
];
const FALLBACK: &str = "en";

type Texts = HashMap<String, SharedString>;

struct State {
    languages: BTreeMap<String, Texts>,
    current: String,
    game: Texts,
}

static STATE: LazyLock<RwLock<State>> = LazyLock::new(|| {
    let parse = |(code, json): (&str, &str)| {
        (
            code.to_string(),
            serde_json::from_str(json).expect("built-in translations are covered by a test"),
        )
    };
    let languages = BTreeMap::from(BUILTIN.map(parse));
    RwLock::new(State {
        languages,
        current: FALLBACK.into(),
        game: Texts::new(),
    })
});

/// Text by key: `t!("key")` or `t!("key", name = value)`.
macro_rules! t {
    ($key:expr) => {
        $crate::i18n::text(&$key)
    };
    ($key:expr, $($name:ident = $value:expr),+) => {
        $crate::i18n::format(&$key, &[$((stringify!($name), &$value)),+])
    };
}
pub(crate) use t;

fn state() -> std::sync::RwLockReadGuard<'static, State> {
    STATE.read().unwrap_or_else(|e| e.into_inner())
}

/// No translation: the English text; none of that either: the key itself.
pub fn text(key: &str) -> SharedString {
    let state = state();
    let find = |code: &str| state.languages.get(code)?.get(key).cloned();
    find(&state.current)
        .and_then(|value| {
            if value == "@game" {
                let original = state.languages[FALLBACK].get(key)?;
                state.game.get(original.as_ref()).cloned()
            } else if value.contains("[[") {
                Some(insert_names(&value, &state.game).into())
            } else {
                Some(value)
            }
        })
        .or_else(|| find(FALLBACK))
        .unwrap_or_else(|| key.to_string().into())
}

// [[...]] refers to a name in the English table. If the game has no translation, the reader still
// sees the original name without brackets.
fn insert_names(value: &str, game: &Texts) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some((prefix, after)) = rest.split_once("[[") {
        let Some((name, tail)) = after.split_once("]]") else {
            break;
        };
        out.push_str(prefix);
        out.push_str(game.get(name).map_or(name, |s| s.as_ref()));
        rest = tail;
    }
    out + rest
}

pub fn format(key: &str, values: &[(&str, &dyn std::fmt::Display)]) -> SharedString {
    fill(&text(key), values).into()
}

/// Single pass: braces inside substituted values are left alone.
fn fill(template: &str, values: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let known = rest.find('}').and_then(|end| {
            let value = values.iter().find(|(name, _)| *name == &rest[1..end])?;
            Some((end, value.1))
        });
        match known {
            Some((end, value)) => {
                out.push_str(&value.to_string());
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// Current language code.
pub fn current() -> String {
    state().current.clone()
}

/// Code and name of each language.
pub fn languages() -> Vec<(String, SharedString)> {
    let name = |(code, texts): (&String, &Texts)| {
        (
            code.clone(),
            texts
                .get("language.name")
                .cloned()
                .unwrap_or_else(|| code.clone().into()),
        )
    };
    state().languages.iter().map(name).collect()
}

/// Switches language; `ru-RU` takes `ru`. An unknown language changes nothing.
pub fn set_language(code: &str) {
    let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
    let short = code.split(['-', '_']).next().unwrap_or(code);
    if let Some(code) = [code, short]
        .into_iter()
        .find(|c| state.languages.contains_key(*c))
    {
        state.game.clear();
        state.current = code.to_string();
        gpui_kit::component::set_locale(code);
    }
}

fn placeholders(text: &str) -> Option<Vec<&str>> {
    let mut parts = text.split('{');
    if parts.next()?.contains('}') {
        return None;
    }
    let mut names = vec![];
    for part in parts {
        let (name, tail) = part.split_once('}')?;
        if name.is_empty() || tail.contains('}') {
            return None;
        }
        names.push(name);
    }
    names.sort_unstable();
    Some(names)
}

fn parse_override(json: &str) -> std::result::Result<Texts, String> {
    let texts: Texts = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let state = state();
    for (key, text) in &texts {
        let Some(base) = state.languages[FALLBACK].get(key) else {
            return Err(format!("Unknown key: {key}"));
        };
        if text.trim().is_empty() || placeholders(base) != placeholders(text) {
            return Err(format!(
                "{key}: expected {:?}",
                placeholders(base).unwrap_or_default()
            ));
        }
    }
    Ok(texts)
}

/// The map's own labels are taken from the current translation on every open. Identical
/// puzzle points have their own keys, even when the labels match in the original.
pub fn translate_map(data: &mut tracker_core::MarkerData) {
    let source: Texts = serde_json::from_str(BUILTIN[0].1).unwrap();
    let by_text: HashMap<&str, &str> = source
        .iter()
        .filter(|(key, _)| key.starts_with("hint.") || key.starts_with("enemy."))
        .map(|(key, value)| (value.as_ref(), key.as_str()))
        .collect();
    let lang = current();
    // Localized names of item categories come from the user's copy of the game.
    let mut game = Texts::new();
    data.visit_names(|names| {
        if let (Some(en), Some(value)) = (names.get("en"), names.get(&lang))
            && en != value
        {
            game.entry(en.clone())
                .or_insert_with(|| value.clone().into());
        }
    });
    STATE.write().unwrap_or_else(|e| e.into_inner()).game = game;
    data.visit_names(|names| {
        if let Some(en) = names.get("en") {
            let translated = if en.starts_with("hint.") && source.contains_key(en) {
                text(en)
            } else if let Some(key) = by_text.get(en.as_str()) {
                text(key)
            } else if let Some(enemy) = en.strip_prefix("Dropped by: ") {
                let enemy = by_text.get(enemy).map_or_else(
                    || insert_names(&format!("[[{enemy}]]"), &state().game),
                    |key| text(key).to_string(),
                );
                t!("hint.drop", enemy = enemy)
            } else {
                return;
            };
            names.insert(lang.clone(), translated.to_string());
        }
    });

    for marker in &mut data.markers {
        let mut parts = marker.id.split(':');
        let (Some(kind @ ("puzzle" | "gesture")), Some(id)) = (parts.next(), parts.next()) else {
            continue;
        };
        let key = format!("{kind}.{id}");
        if kind == "puzzle" {
            marker
                .name
                .insert(lang.clone(), text(&marker.id.replace(':', ".")).to_string());
        }
        marker
            .note
            .insert(lang.clone(), text(&format!("{key}.hint")).to_string());
        let until = format!("{key}.until");
        if let Some(u) = &mut marker.until
            && source.contains_key(&until)
        {
            u.text.insert(lang.clone(), text(&until).to_string());
        }
    }
}

/// Adds translations from a folder. Returns messages about files that couldn't be read.
pub fn load_folder(folder: &Path) -> Vec<SharedString> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![];
    };
    let mut problems = vec![];
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|json| parse_override(&json));
        match parsed {
            Ok(texts) => {
                let code = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
                state.languages.entry(code).or_default().extend(texts);
            }
            Err(e) => {
                let file = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                problems.push(t!("error.locale", file = file, detail = e));
            }
        }
    }
    problems
}

pub fn error(error: &Error) -> SharedString {
    match error {
        Error::Sqlite(e) => t!("error.database", detail = e),
        Error::Json(e) => t!("error.json", detail = e),
        Error::Io(e) => t!("error.file", detail = e),
        Error::NewerSchema(version) => t!("error.newer_schema", detail = version),
        Error::NotFound(what) => t!(format!("error.not_found.{what}")),
        Error::Invalid(why, detail) => t!(format!("error.invalid.{why}"), detail = detail),
    }
}

pub fn save_error(error: &tracker_save::Error) -> SharedString {
    use tracker_save::Error;
    match error {
        Error::Io(e) => t!("error.file", detail = e),
        Error::Table(e) => t!("error.json", detail = e),
        Error::Busy => text("save.error.busy"),
        Error::NotASave => text("save.error.not_a_save"),
        Error::Truncated => text("save.error.truncated"),
        Error::Damaged => text("save.error.damaged"),
        Error::UnknownVersion(version) => t!("save.error.version", version = version),
        Error::NoCharacter => text("save.error.no_character"),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_override;
    use std::{collections::BTreeSet, fs, path::PathBuf};

    use super::{BUILTIN, Texts, fill, languages, load_folder};
    use tracker_core::Categories;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn builtin() -> Vec<(&'static str, Texts)> {
        BUILTIN
            .map(|(code, json)| (code, serde_json::from_str(json).unwrap()))
            .into()
    }

    /// Sources of a folder and its subfolders, except this file.
    fn sources(folder: &str) -> Vec<String> {
        let mut found = vec![];
        let mut folders = vec![root().join(folder)];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if !path.ends_with("i18n.rs") {
                    found.push(fs::read_to_string(&path).unwrap());
                }
            }
        }
        found
    }

    /// All strings like `prefix"..."` in the folder's sources.
    fn literals(folder: &str, prefix: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for source in sources(folder) {
            let source: String = source.split_whitespace().collect();
            let after = source.split(prefix).skip(1);
            found.extend(after.filter_map(|s| Some(s.split_once('"')?.0.to_string())));
        }
        found
    }

    #[test]
    fn translations_match_each_other() {
        let files = fs::read_dir(root().join("locales")).unwrap().count();
        assert_eq!(
            files,
            BUILTIN.len(),
            "add the new file from locales to BUILTIN"
        );
        let holes = |text: &str| -> BTreeSet<String> {
            text.split('{')
                .skip(1)
                .filter_map(|s| Some(s.split_once('}')?.0.into()))
                .collect()
        };
        let all = builtin();
        for (code, texts) in &all[1..] {
            let keys = |t: &Texts| t.keys().cloned().collect::<BTreeSet<_>>();
            assert_eq!(keys(texts), keys(&all[0].1), "{code}");
            for (key, text) in texts {
                assert_eq!(holes(text), holes(&all[0].1[key]), "{code} {key}");
                assert_eq!(
                    super::placeholders(text),
                    super::placeholders(&all[0].1[key]),
                    "{code} {key}"
                );
                assert!(!text.trim().is_empty(), "{code} {key}");
                assert_eq!(
                    text.matches("[[").count(),
                    text.matches("]]").count(),
                    "{code} {key}"
                );
            }
        }
    }

    #[test]
    fn every_used_key_has_text() {
        let texts = &builtin()[0].1;
        let mut keys = literals("crates/app/src", "t!(\"");
        // `format!("` ends the same way as `t!("`, but keys never have placeholders.
        keys.retain(|key| !key.contains('{'));
        assert!(keys.len() > 30, "source parsing is broken: {keys:?}");
        let core = "crates/core/src";
        keys.extend(
            literals(core, "Error::NotFound(\"")
                .iter()
                .map(|k| format!("error.not_found.{k}")),
        );
        keys.extend(
            literals(core, "Error::Invalid(\"")
                .iter()
                .map(|k| format!("error.invalid.{k}")),
        );
        let categories = Categories::builtin();
        keys.extend(categories.all.iter().map(|c| format!("category.{}", c.id)));
        keys.extend(categories.groups.iter().map(|g| format!("group.{g}")));
        let missing: Vec<_> = keys.iter().filter(|k| !texts.contains_key(*k)).collect();
        assert!(missing.is_empty(), "missing translations: {missing:?}");
    }

    /// An unused text would still have to be translated into every language.
    #[test]
    fn every_text_is_used() {
        let own = include_str!("i18n.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        let mut code = own.to_string();
        code.extend(sources("crates/app/src"));
        code.extend(sources("crates/core/src"));
        let categories = Categories::builtin();
        let reference = sources("reference").join("\n");
        let extract = sources("crates/extract/src").join("\n");
        let quests = tracker_core::Quests::builtin();
        let texts = &builtin()[0].1;
        let named = |text: &str| code.contains(&format!("\"{text}\""));
        let used = |key: &str| {
            let (kind, name) = key.split_once('.').unwrap_or(("", key));
            match kind {
                "step" => name.rsplit_once('.').is_some_and(|(id, field)| {
                    quests.step(id).is_some_and(|step| match field {
                        "what" => step
                            .what
                            .get("en")
                            .is_some_and(|s| s == texts[key].as_ref()),
                        "hint" => step
                            .hint
                            .get("en")
                            .is_some_and(|s| s == texts[key].as_ref()),
                        _ => false,
                    })
                }),
                "event" => quests.events.contains_key(name),
                "enemy" | "gesture" | "puzzle" => reference.contains(texts[key].as_ref()),
                "hint" => {
                    named(key)
                        || reference.contains(texts[key].as_ref())
                        || extract.contains(texts[key].as_ref())
                        || extract.contains(&format!(r#""{key}""#))
                }
                "category" => categories.index(name).is_some(),
                "group" => categories.groups.iter().any(|group| group == name),
                // The key is built from a name: the code only has the name.
                "sec" | "legendary" | "error" => {
                    named(key) || named(name.rsplit('.').next().unwrap_or(name))
                }
                _ => named(key),
            }
        };
        let mut extra: Vec<_> = texts.keys().filter(|key| !used(key)).collect();
        extra.sort();
        assert!(extra.is_empty(), "unused keys: {extra:?}");
    }

    #[test]
    fn override_checks_keys_and_arguments() {
        assert!(parse_override(r#"{"no.such.key":"x"}"#).is_err());
        assert!(parse_override(r#"{"map.zoom":"{wrong}"}"#).is_err());
        assert!(parse_override(r#"{"map.zoom":"{zoom}%"}"#).is_ok());
    }

    #[test]
    fn placeholders_are_filled_once() {
        assert_eq!(
            fill("{a} и {b}, {c}", &[("a", &"{b}"), ("b", &2)]),
            "{b} и 2, {c}"
        );
        assert_eq!(fill("{", &[]), "{");
    }

    #[test]
    fn folder_adds_languages_and_reports_broken_files() {
        let dir = std::env::temp_dir().join(format!("rrm-locales-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("xx.json"), r#"{"language.name":"Test"}"#).unwrap();
        fs::write(dir.join("yy.json"), "{").unwrap();
        fs::write(dir.join("readme.txt"), "?").unwrap();
        let problems = load_folder(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("yy.json"));
        let codes: Vec<String> = languages().into_iter().map(|(code, _)| code).collect();
        let mut expected: Vec<_> = BUILTIN.iter().map(|p| p.0).chain(["xx"]).collect();
        expected.sort();
        assert_eq!(codes, expected);
    }
}
