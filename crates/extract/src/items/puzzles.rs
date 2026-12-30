//! Puzzles, gestures and marker links. What links to what is written by hand in
//! `reference/puzzles.toml`; positions, tile flags and gesture names come from the game files.

use std::collections::HashSet;

use serde::Deserialize;

use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    hint: Vec<Hint>,
    puzzle: Vec<Puzzle>,
    gesture: Vec<Gesture>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hint {
    id: String,
    ru: String,
    en: String,
}

#[derive(Deserialize)]
struct Text {
    ru: String,
    en: String,
}

/// An object from the scripts, or an existing marker.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum At {
    Entity(u32),
    Marker(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Puzzle {
    id: String,
    at: At,
    flag: Option<u32>,
    ru: String,
    en: String,
    hint: Text,
    #[serde(default)]
    links: Vec<String>,
    #[serde(default)]
    points: Vec<Point>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    at: u32,
    flag: Option<u32>,
    ru: String,
    en: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gesture {
    goods: u32,
    flag: u32,
    at: Vec<At>,
    hint: Text,
    #[serde(default)]
    links: Vec<String>,
    until: Option<Lost>,
    #[serde(default)]
    stays: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lost {
    flag: u32,
    ru: String,
    en: String,
}

fn file() -> File {
    toml::from_str(include_str!("../../../../reference/puzzles.toml"))
        .expect("reference/puzzles.toml is in git and checked by a test")
}

/// Items whose names and pictures will be needed.
pub fn gestures() -> Vec<u32> {
    file().gesture.into_iter().map(|g| g.goods).collect()
}

/// Adds puzzle and gesture markers, and hints and links to existing ones.
pub fn extract(scene: &Scene, items: &mut Items, bosses: &mut [Marker], graces: &[Marker]) {
    let file = file();
    let mut skipped = vec![];
    let mut made: Vec<Marker> = vec![];
    {
        let known = || items.data.markers.iter().chain(&*bosses).chain(graces);
        let mut place = |id: String, category: &str, name: Names, at: &At| {
            let marker = match at {
                At::Entity(entity) => scene.entities.get(entity).and_then(|&spot| {
                    let mut marker = scene.marker(id.clone(), category, name, spot)?;
                    marker.until = scene.until(&[spot]);
                    Some(marker)
                }),
                At::Marker(other) => known().find(|m| m.id == *other).map(|m| {
                    let mut marker = marker(
                        id.clone(),
                        category,
                        name,
                        m.layer,
                        MapPlace {
                            dlc: false,
                            pos: m.pos,
                        },
                        MapId([0; 3]),
                        None,
                    );
                    marker.map.clone_from(&m.map);
                    marker.region.clone_from(&m.region);
                    marker.parent.clone_from(&m.parent);
                    marker
                }),
            };
            if marker.is_none() {
                skipped.push((id, "the game files have no such spot".to_string()));
            }
            marker
        };

        for puzzle in &file.puzzle {
            let main = format!("puzzle:{}", puzzle.id);
            let name = names_of(&puzzle.ru, &puzzle.en);
            let note = names_of(&puzzle.hint.ru, &puzzle.hint.en);
            let Some(mut marker) = place(main.clone(), "puzzle", name, &puzzle.at) else {
                continue;
            };
            marker.flag = puzzle.flag;
            marker.note.clone_from(&note);
            marker.links.clone_from(&puzzle.links);
            made.push(marker);
            for point in &puzzle.points {
                let id = format!("{main}:{}", point.at);
                let name = names_of(&point.ru, &point.en);
                if let Some(mut marker) = place(id, "puzzle", name, &At::Entity(point.at)) {
                    marker.flag = point.flag;
                    marker.note.clone_from(&note);
                    marker.links = vec![main.clone()];
                    made.push(marker);
                }
            }
        }
        for gesture in &file.gesture {
            let Some((name, picture)) = scene.tables.gestures.get(&gesture.goods) else {
                continue;
            };
            for at in &gesture.at {
                let id = match at {
                    At::Entity(entity) => format!("gesture:{}:{entity}", gesture.flag),
                    At::Marker(_) => format!("gesture:{}", gesture.flag),
                };
                let Some(mut marker) = place(id, "gesture", name.clone(), at) else {
                    continue;
                };
                marker.flag = Some(gesture.flag);
                marker.picture = Some(picture.clone());
                marker.note = names_of(&gesture.hint.ru, &gesture.hint.en);
                marker.links.clone_from(&gesture.links);
                if gesture.stays {
                    marker.until = None;
                }
                if let Some(lost) = &gesture.until {
                    marker.until = Some(Until {
                        moves: false,
                        flag: lost.flag,
                        text: names_of(&lost.ru, &lost.en),
                    });
                }
                made.push(marker);
            }
        }
    }
    items.data.markers.extend(made);
    for hint in &file.hint {
        let mut all = items.data.markers.iter_mut().chain(&mut *bosses);
        if let Some(marker) = all.find(|m| m.id == hint.id) {
            marker.note = names_of(&hint.ru, &hint.en);
        }
    }
    paintings(&mut items.data.markers);

    // Without the DLC some markers are missing, so links to them aren't needed.
    let ids: HashSet<String> = items
        .data
        .markers
        .iter()
        .chain(&*bosses)
        .chain(graces)
        .map(|m| m.id.clone())
        .collect();
    for marker in &mut items.data.markers {
        let id = &marker.id;
        marker.links.retain(|link| {
            let found = ids.contains(link);
            if !found {
                skipped.push((id.clone(), format!("no linked marker {link}")));
            }
            found
        });
    }
    items.skipped.extend(skipped);
}

/// A painting and its reward: the scripts give the lot numbered as the painting plus 300.
fn paintings(markers: &mut [Marker]) {
    let lot = |id: &str| {
        id.strip_prefix("lot:")?
            .split(':')
            .next()?
            .parse::<u32>()
            .ok()
    };
    let rewards: Vec<(u32, String)> = markers
        .iter()
        .filter_map(|m| Some((lot(&m.id)?, m.id.clone())))
        .collect();
    for painting in markers.iter_mut().filter(|m| m.category == "painting") {
        let Some(reward) = lot(&painting.id).map(|n| n + 300) else {
            continue;
        };
        let found = rewards.iter().filter(|(n, _)| *n == reward);
        painting.links = found.map(|(_, id)| id.clone()).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_file_is_sound() {
        let file = file();
        let mut ids = HashSet::new();
        for puzzle in &file.puzzle {
            assert!(ids.insert(puzzle.id.clone()), "{}", puzzle.id);
            let hint = &puzzle.hint;
            assert!(!puzzle.ru.is_empty() && !hint.ru.is_empty() && !hint.en.is_empty());
        }
        for gesture in &file.gesture {
            assert!(ids.insert(gesture.flag.to_string()), "{}", gesture.flag);
            assert!(!gesture.at.is_empty() && !gesture.hint.ru.is_empty());
        }
    }

    #[test]
    fn painting_leads_to_its_reward() {
        let place = MapPlace {
            dlc: false,
            pos: [0.0; 3],
        };
        let new = |id: &str, category: &str| {
            let layer = tracker_core::Layer::Surface;
            marker(
                id.into(),
                category,
                Names::new(),
                layer,
                place,
                MapId([60, 0, 0]),
                None,
            )
        };
        let mut all = [
            new("lot:80010:a:b", "painting"),
            new("lot:80310:c:d", "larval_tear"),
            new("lot:80320:e:f", "weapon"),
        ];
        paintings(&mut all);
        assert_eq!(all[0].links, ["lot:80310:c:d"]);
        assert!(all[1].links.is_empty() && all[2].links.is_empty());
    }
}
