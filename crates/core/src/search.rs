use std::collections::HashMap;

use crate::Marker;

/// Search over marker and item names in all languages at once.
pub struct SearchIndex {
    /// Unique words of all markers: the query is compared with each only once.
    words: Vec<Vec<char>>,
    /// Word indices of each marker, in the order of the source list.
    markers: Vec<Vec<usize>>,
}

impl SearchIndex {
    pub fn new<'a>(markers: impl IntoIterator<Item = &'a Marker>) -> Self {
        let mut ids: HashMap<Vec<char>, usize> = HashMap::new();
        let markers = markers
            .into_iter()
            .map(|m| {
                let items = m.items.iter().flat_map(|i| i.name.values());
                m.name
                    .values()
                    .chain(items)
                    .flat_map(|name| split(name))
                    .map(|word| {
                        let next = ids.len();
                        *ids.entry(word).or_insert(next)
                    })
                    .collect()
            })
            .collect();
        let mut words = vec![vec![]; ids.len()];
        for (word, id) in ids {
            words[id] = word;
        }
        Self { words, markers }
    }

    /// Indices of matching markers, best first. Every word of the query must match.
    /// The caller filters out markers hidden by spoiler settings.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let penalties: Vec<Vec<Option<u32>>> = split(query)
            .iter()
            .map(|q| self.words.iter().map(|w| penalty(q, w)).collect())
            .collect();
        if penalties.is_empty() {
            return vec![];
        }
        let mut hits: Vec<(u32, usize)> = self
            .markers
            .iter()
            .enumerate()
            .filter_map(|(i, words)| {
                let score = penalties
                    .iter()
                    .map(|p| words.iter().filter_map(|&w| p[w]).min())
                    .sum::<Option<u32>>()?;
                Some((score, i))
            })
            .collect();
        hits.sort_unstable();
        hits.into_iter().map(|(_, i)| i).collect()
    }
}

/// Does the name match the query, by the same rules as search?
pub fn matches(query: &str, names: &crate::Names) -> bool {
    score(&split(query), names).is_some()
}

/// The name contains every query word without typos, whole or as a prefix.
pub fn names_exactly(query: &str, names: &crate::Names) -> bool {
    let words: Vec<Vec<char>> = names.values().flat_map(|name| split(name)).collect();
    let query = split(query);
    !query.is_empty() && query.iter().all(|q| words.iter().any(|w| w.starts_with(q)))
}

/// Which item of a marker matches the query better than the marker's name does. The item that gave
/// the marker its name doesn't beat the name.
pub fn closest_item(query: &str, marker: &Marker) -> Option<usize> {
    let query = split(query);
    let items = marker.items.iter().enumerate();
    let (best, n) = items
        .filter_map(|(n, item)| Some((score(&query, &item.name)?, n)))
        .min()?;
    let own = score(&query, &marker.name);
    let better = own.is_none_or(|own| best < own) || marker.items[n].name == marker.name;
    better.then_some(n)
}

/// How much worse than an exact match the name is; `None` if some query word didn't match.
fn score(query: &[Vec<char>], names: &crate::Names) -> Option<u32> {
    let words: Vec<Vec<char>> = names.values().flat_map(|name| split(name)).collect();
    let closest = |q: &Vec<char>| words.iter().filter_map(|w| penalty(q, w)).min();
    (!query.is_empty())
        .then(|| query.iter().map(closest).sum())
        .flatten()
}

fn split(text: &str) -> Vec<Vec<char>> {
    text.to_lowercase()
        .replace('ё', "е")
        .replace(
            [
                '\u{0640}', '\u{064b}', '\u{064c}', '\u{064d}', '\u{064e}', '\u{064f}', '\u{0650}',
                '\u{0651}', '\u{0652}',
            ],
            "",
        )
        .replace(['\'', '’'], "")
        .replace('\u{200b}', "")
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '\u{e31}'..='\u{e4e}'))
        .filter(|w| !w.is_empty())
        .map(|w| w.chars().collect())
        .collect()
}

/// How much worse than an exact match the word is; `None` if it doesn't fit.
fn penalty(query: &[char], word: &[char]) -> Option<u32> {
    if word.starts_with(query) {
        return Some(u32::from(word.len() != query.len()));
    }
    let unspaced = matches!(
        query.first(),
        Some('ก'..='๛' | '぀'..='ヿ' | '㐀'..='鿿' | '가'..='힣')
    );
    if (query.len() >= 3 || unspaced) && word.windows(query.len()).any(|w| w == query) {
        return Some(2);
    }
    let allowed = match query.len() {
        0..=3 => return None,
        4..=6 => 1,
        _ => 2,
    };
    let typos = prefix_distance(query, word);
    (typos <= allowed).then_some(2 + typos)
}

/// Number of typos (insertion, omission, substitution, swapped
/// neighbours) between the query and the closest prefix of the word.
fn prefix_distance(query: &[char], word: &[char]) -> u32 {
    let mut before_prev: Vec<u32> = vec![];
    let mut prev: Vec<u32> = (0..=word.len() as u32).collect();
    for i in 1..=query.len() {
        let mut row = vec![i as u32];
        for j in 1..=word.len() {
            let replace = prev[j - 1] + u32::from(query[i - 1] != word[j - 1]);
            let mut best = replace.min(prev[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && query[i - 1] == word[j - 2] && query[i - 2] == word[j - 1] {
                best = best.min(before_prev[j - 2] + 1);
            }
            row.push(best);
        }
        before_prev = std::mem::replace(&mut prev, row);
    }
    prev.into_iter().min().unwrap_or(u32::MAX)
}

#[test]
fn search_across_scripts() {
    for (name, query) in [
        ("東西南北", "西南"),
        ("東西の山", "の山"),
        ("동서남북", "서남"),
        ("ภูเขา\u{200b}สูง", "เขาสูง"),
    ] {
        let names = [
            ("en".into(), "Mountain".into()),
            ("test".into(), name.into()),
        ]
        .into();
        assert!(matches(query, &names));
        assert!(matches("mountain", &names));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Item, marker::test_marker};

    fn index() -> SearchIndex {
        let mut chest = test_marker("d", "Сундук", "Chest", None);
        chest.items.push(Item {
            picture: None,
            name: [
                ("ru", "Меч ночи и пламени"),
                ("en", "Sword of Night and Flame"),
            ]
            .map(|(l, n)| (l.into(), n.into()))
            .into(),
            count: 1,
            category: None,
        });
        SearchIndex::new(&[
            test_marker(
                "a",
                "Маления, клинок Микеллы",
                "Malenia, Blade of Miquella",
                None,
            ),
            test_marker("b", "Чёрный клинок", "Black Blade", None),
            test_marker("c", "Годрик Сторукий", "Godrick the Grafted", None),
            chest,
        ])
    }

    #[test]
    fn finds_names_and_items_in_both_languages() {
        let s = index();
        assert_eq!(s.search("годрик"), [2]);
        assert_eq!(s.search("GODR"), [2]);
        assert_eq!(s.search("ночи меч"), [3]);
        assert_eq!(s.search("клинок"), [0, 1]);
        assert_eq!(s.search("клинок микеллы"), [0]);
    }

    #[test]
    fn exact_name_has_every_word_and_no_typos() {
        let name = crate::Names::from([("ru".into(), "Рыцарь Чёрного клинка".into())]);
        assert!(names_exactly("черн рыцарь", &name));
        assert!(!names_exactly("рыцарь кузнец", &name));
        assert!(!names_exactly("рыцрь", &name));
        assert!(!names_exactly("", &name));
    }

    #[test]
    fn yo_equals_ye() {
        let s = index();
        assert_eq!(s.search("черный"), [1]);
        assert_eq!(s.search("ЧЁРНЫЙ"), [1]);
    }

    #[test]
    fn tolerates_typos() {
        let s = index();
        assert_eq!(s.search("мелания"), [0], "two substitutions in a long word");
        assert_eq!(s.search("годирк"), [2], "transposition");
        assert_eq!(s.search("malena"), [0], "omission");
        assert_eq!(s.search("gidrick"), [2], "substitution");
    }

    #[test]
    fn ignores_noise() {
        let s = index();
        assert!(s.search("").is_empty());
        assert!(s.search(" ,. ").is_empty());
        assert!(s.search("радан").is_empty());
        assert!(s.search("годрик клинок").is_empty());
    }

    #[test]
    fn exact_beats_prefix_and_typo() {
        let s = SearchIndex::new(&[
            test_marker("a", "Рунд", "", None),
            test_marker("b", "Руна силы", "", None),
            test_marker("c", "Рунами", "", None),
        ]);
        assert_eq!(s.search("руна"), [1, 2, 0]);
    }
}
