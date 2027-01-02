//! What's found, what's visible under the spoiler settings, and the counters.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::{
    Bought, CUSTOM_CATEGORY, Layer, Marker, MarkerSet, Marks, State, Status, ViewState, fog,
};

/// Items where the shop entry and the map find are one and the same thing, so counted once.
const UNIQUE_ITEMS: [&str; 17] = [
    "weapon",
    "shield",
    "armor",
    "talisman",
    "ash_of_war",
    "sorcery",
    "incantation",
    "spirit_ashes",
    "cookbook",
    "spellbook",
    "painting",
    "whetblade",
    "map_fragment",
    "bell_bearing",
    "remembrance",
    "tool",
    "key_item",
];

/// Categories whose finds open a region.
const REGION_OPENERS: [&str; 2] = ["site_of_grace", "map_fragment"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Neither on the map nor in the counters.
    Hidden,
    /// Only the category icon shows.
    Masked,
    Full,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub found: usize,
    pub total: usize,
}

impl Count {
    fn add(&mut self, found: bool) {
        self.found += usize::from(found);
        self.total += 1;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub name: String,
    pub layer: Layer,
    pub open: bool,
    /// Opened by the user rather than by finds, so it can be closed again.
    pub manual: bool,
}

/// Counters of one map, base game or DLC. Markers sharing a flag are one find: each counter
/// takes it once, and its layer is that of the first visible place in marker file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub categories: HashMap<String, Count>,
    pub layers: HashMap<Layer, Count>,
    pub all: Count,
    /// One-time things only, the ones with a flag.
    pub unique: Count,
}

/// State of every marker. Indices: game markers first, then the user's own.
#[derive(Default)]
pub struct Snapshot {
    pub status: Vec<Status>,
    pub visibility: Vec<Visibility>,
    /// The save shows the `until` event has happened: this is no longer in the game.
    pub gone: Vec<bool>,
    /// The character isn't here right now.
    pub away: Vec<bool>,
    /// Characters who already have something that can't be bought.
    pub lost_goods: HashSet<String>,
    /// Limited goods: category, shop layer, name and whether it's bought.
    goods: Vec<(u32, String, Layer, String, bool)>,
    pub regions: Vec<Region>,
    /// Found pieces of each layer's picture. Everything with spoilers on.
    pub pieces: HashMap<Layer, u32>,
    /// The marker is on covered ground: it isn't drawn, even if found.
    pub covered: Vec<bool>,
}

impl Snapshot {
    pub fn new(markers: &MarkerSet, custom: &[Marker], marks: &Marks, view: &ViewState) -> Self {
        let all = || markers.all().iter().chain(custom);
        let mut status: Vec<Status> = all().map(|m| marks.status(m)).collect();
        // An old profile may have only one of the places marked by hand.
        for group in &markers.sign_groups {
            if group.iter().any(|&i| status[i].found()) {
                for &i in group {
                    status[i] = Status::Manual(true);
                }
            }
        }

        let found_regions: HashSet<&str> = all()
            .zip(&status)
            .filter(|(m, s)| s.found() && m.categories().any(|c| REGION_OPENERS.contains(&c)))
            .filter_map(|(m, _)| m.region.as_deref())
            .collect();
        let is_open =
            |region: &str| found_regions.contains(region) || view.opened_regions.contains(region);

        // A region opened by hand opens its fragments too, or there would be nothing to see in it.
        let fragment = |id: &str| {
            markers.position(id).is_some_and(|i| {
                let region = markers.all()[i].region.as_ref();
                status[i].found() || region.is_some_and(|r| view.opened_regions.contains(r))
            })
        };
        let pieces: HashMap<Layer, u32> = [Layer::Surface, Layer::Underground, Layer::Dlc]
            .into_iter()
            .map(|layer| match view.show_spoilers {
                true => (layer, fog::ALL),
                false => (layer, fog::found(markers.pieces(), layer, fragment)),
            })
            .collect();
        let covered: Vec<bool> = all()
            .map(|m| {
                let by_hand = view.revealed.contains(&m.id)
                    || (m.region.as_ref()).is_some_and(|r| view.opened_regions.contains(r));
                !by_hand && fog::covers(&m.fog, pieces[&m.layer])
            })
            .collect();

        let mut visibility: Vec<_> = all()
            .enumerate()
            .map(|(i, marker)| {
                let own = i >= markers.all().len();
                let absent = marks.lacks_edition() && markers.is_edition(&marker.id);
                if absent && !status[i].found() {
                    return Visibility::Hidden;
                }
                if own
                    || view.show_spoilers
                    || status[i].found()
                    || view.revealed.contains(&marker.id)
                {
                    return Visibility::Full;
                }
                let closed = marker.region.as_deref().is_some_and(|r| !is_open(r));
                // As in the game: covered ground shows where its fragment is, and nothing else.
                let fragment = markers.opens_map(&marker.id);
                if covered[i] || closed && !fragment {
                    Visibility::Hidden
                } else if marker.renewable() || marker.place.is_some() {
                    // It can't be found, so nothing would reveal it later.
                    Visibility::Full
                } else {
                    Visibility::Masked
                }
            })
            .collect();

        // It used to be possible to reveal any one of an arena's signs by hand.
        for group in &markers.sign_groups {
            if markers.arena_signs(group[0]).is_some()
                && group.iter().any(|&i| visibility[i] == Visibility::Full)
            {
                for &i in group {
                    visibility[i] = Visibility::Full;
                }
            }
        }

        let names: BTreeSet<(Layer, &str)> = all()
            .filter_map(|m| Some((m.layer, m.region.as_deref()?)))
            .collect();
        let regions = names
            .into_iter()
            .map(|(layer, name)| Region {
                name: name.into(),
                layer,
                open: is_open(name),
                manual: !found_regions.contains(name) && view.opened_regions.contains(name),
            })
            .collect();
        // No data about the event, so hide nothing.
        let gone = all()
            .map(|m| {
                let event = m.until.as_ref().map(|u| u.flag);
                event.and_then(|f| marks.save_flags.get(&f)) == Some(&true)
            })
            .collect();
        let present: Vec<bool> = all()
            .map(|m| m.place.as_ref().is_none_or(|p| p.present(marks)))
            .collect();
        // Where scripts place a character for sure, their other "always there" copies don't count.
        let scripted: HashSet<&str> = all()
            .zip(&present)
            .filter_map(|(m, &here)| {
                m.place
                    .as_ref()
                    .filter(|p| here && p.scripted() && p.known(marks))
            })
            .map(|p| p.person.as_str())
            .collect();
        let present: Vec<bool> = all()
            .zip(present)
            .map(|(m, here)| {
                let doubt = m.place.as_ref();
                here && !doubt
                    .is_some_and(|p| !p.scripted() && scripted.contains(p.person.as_str()))
            })
            .collect();
        // A dead one is nowhere, but still has to be findable, so keep the first spot.
        let mut somewhere: HashSet<&str> = all()
            .zip(&present)
            .filter(|(_, here)| **here)
            .filter_map(|(m, _)| Some(m.place.as_ref()?.person.as_str()))
            .collect();
        let mut away: Vec<bool> = all()
            .zip(&present)
            .map(|(m, &here)| {
                let person = m.place.as_ref().map(|p| p.person.as_str());
                let grave = person.is_some_and(|id| {
                    let dead = |c: &crate::Character| c.state(marks) == Some(State::Dead);
                    markers.character(id).is_some_and(dead) && somewhere.insert(id)
                });
                !here && !grave
            })
            .collect();
        // What a character carries moves with them. Where a dead one fell isn't known.
        let left = |i: usize| {
            let carrier = markers.carrier(i).filter(|&who| away[who]);
            let place = carrier.and_then(|who| markers.all()[who].place.as_ref());
            place.is_some_and(|p| {
                let person = markers.character(&p.person);
                person.and_then(|c| c.state(marks)) != Some(State::Dead)
            })
        };
        let moved: Vec<usize> = (0..markers.all().len())
            .filter(|&i| left(i))
            .filter(|&i| {
                let mut spots = markers.spots(i).iter();
                spots.any(|&other| !left(other))
            })
            .collect();
        for i in moved {
            away[i] = true;
        }

        let (mut goods, mut lost_goods) = (vec![], HashSet::new());
        for person in markers.characters() {
            let shop = all()
                .zip(&visibility)
                .find(|(m, v): &(&Marker, &Visibility)| {
                    let here = m.place.as_ref().is_some_and(|p| p.person == person.id);
                    here && **v != Visibility::Hidden
                });
            let Some((place, _)) = shop else { continue };
            let lost = person.lost(marks) && person.bell.is_none();
            for g in &person.shop {
                let Some(flag) = g.stock.filter(|_| !g.is_absent(marks)) else {
                    continue;
                };
                let bought = g.bought(marks) == Some(Bought::All);
                if lost && !bought {
                    lost_goods.insert(person.id.clone());
                }
                let name = crate::localized(&g.item.name, "en").to_string();
                goods.push((flag, g.category.clone(), place.layer, name, bought));
            }
        }
        Self {
            status,
            visibility,
            gone,
            away,
            lost_goods,
            goods,
            regions,
            pieces,
            covered,
        }
    }

    /// A layer isn't shown until one of its regions is open.
    pub fn layer_known(&self, layer: Layer, view: &ViewState) -> bool {
        layer == Layer::Surface
            || view.show_spoilers
            || self.regions.iter().any(|r| r.layer == layer && r.open)
    }

    pub fn totals(&self, markers: &MarkerSet, custom: &[Marker], dlc: bool) -> Totals {
        let mut totals = Totals::default();
        let extra_signs: HashSet<usize> = markers
            .sign_groups
            .iter()
            .flat_map(|group| {
                group
                    .iter()
                    .copied()
                    .filter(|&i| self.visibility[i] != Visibility::Hidden)
                    .skip(1)
            })
            .collect();
        let counted: Vec<(&Marker, bool)> = markers
            .all()
            .iter()
            .chain(custom)
            .enumerate()
            .filter(|(i, marker)| {
                self.visibility[*i] != Visibility::Hidden
                    && (marker.layer == Layer::Dlc) == dlc
                    && marker.counted()
                    && (marker.category != "summoning_sigil" || !extra_signs.contains(i))
            })
            .map(|(i, marker)| (marker, self.status[i].found()))
            .collect();
        // A unique item bought from any seller is obtained, wherever else it may lie.
        let bought_names: HashSet<(&str, &str)> = self
            .goods
            .iter()
            .filter(|(_, category, _, _, bought)| {
                *bought && UNIQUE_ITEMS.contains(&category.as_str())
            })
            .map(|(_, category, _, name, _)| (category.as_str(), name.as_str()))
            .collect();
        // Everything in the marker is already bought: found for the item counters, not on the map.
        let bought = |m: &Marker| {
            !m.items.is_empty()
                && m.items.iter().all(|item| {
                    let name = crate::localized(&item.name, "en");
                    m.categories().any(|c| bought_names.contains(&(c, name)))
                })
        };
        let found_flags: HashSet<u32> = counted
            .iter()
            .filter_map(|(marker, found)| marker.flag.filter(|_| *found))
            .collect();
        // Counters that already took the find; `None` is the overall one.
        let mut taken: HashSet<(u32, Option<&str>)> = HashSet::new();
        for (marker, found) in counted {
            let found = found || marker.flag.is_some_and(|f| found_flags.contains(&f));
            let mut first = |counter| marker.flag.is_none_or(|f| taken.insert((f, counter)));
            let bought = bought(marker);
            let obtained = |category: &str| bought && UNIQUE_ITEMS.contains(&category);
            // Own markers aren't part of the playthrough: category counter only.
            if marker.category == CUSTOM_CATEGORY {
                let count = totals.categories.entry(CUSTOM_CATEGORY.into()).or_default();
                count.add(found);
                continue;
            }
            // An enemy with loot is in several categories but counts once overall.
            for category in marker.categories() {
                if first(Some(category)) {
                    let count = totals.categories.entry(category.into()).or_default();
                    count.add(found || obtained(category));
                }
            }
            let found = found || obtained(&marker.category);
            if first(None) {
                totals.layers.entry(marker.layer).or_default().add(found);
                totals.all.add(found);
                if marker.flag.is_some() {
                    totals.unique.add(found);
                }
            }
        }
        // Characters count once per person in their own category, not in overall progress.
        let mut people = HashSet::new();
        for (i, marker) in markers.all().iter().enumerate() {
            let Some(place) = &marker.place else { continue };
            if self.visibility[i] != Visibility::Hidden
                && (marker.layer == Layer::Dlc) == dlc
                && people.insert(&place.person)
            {
                let count = totals
                    .categories
                    .entry(marker.category.clone())
                    .or_default();
                count.add(false);
            }
        }
        // Unique items already counted from markers.
        let mut names: HashSet<(&str, &str)> = markers
            .all()
            .iter()
            .enumerate()
            .filter(|(i, m)| self.visibility[*i] != Visibility::Hidden && m.flag.is_some())
            .flat_map(|(_, m)| {
                let unique = m.categories().filter(|c| UNIQUE_ITEMS.contains(c));
                unique.flat_map(|c| {
                    let items = m.items.iter();
                    items.map(move |item| (c, crate::localized(&item.name, "en")))
                })
            })
            .collect();
        // Both halves of the world are walked together: an item sold in both counts once.
        let mut goods: Vec<_> = self.goods.iter().collect();
        goods.sort_by_key(|g| g.2 == Layer::Dlc);
        for (flag, category, layer, name, bought) in goods {
            let unique = UNIQUE_ITEMS.contains(&category.as_str());
            if !taken.insert((*flag, None)) || unique && !names.insert((category, name)) {
                continue;
            }
            if (*layer == Layer::Dlc) != dlc {
                continue;
            }
            let found = *bought || bought_names.contains(&(category.as_str(), name.as_str()));
            let count = totals.categories.entry(category.clone()).or_default();
            count.add(found);
            totals.layers.entry(*layer).or_default().add(found);
            totals.all.add(found);
            totals.unique.add(found);
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marker::test_marker;

    /// 0 grace and 1 boss in the west; 2 boss and 3 its twin underground in the east;
    /// 4 item without a flag in the west; 5 DLC with no region; 6 own marker.
    fn setup() -> (MarkerSet, Vec<Marker>, Marks, ViewState) {
        let marker = |id: &str, category: &str, region: &str, layer, flag| Marker {
            category: category.into(),
            region: (!region.is_empty()).then(|| region.into()),
            layer,
            ..test_marker(id, "", "", flag)
        };
        let set = MarkerSet::new(vec![
            marker("grace", "site_of_grace", "Запад", Layer::Surface, Some(1)),
            marker("west", "boss", "Запад", Layer::Surface, Some(2)),
            marker("east", "boss", "Восток", Layer::Underground, Some(3)),
            marker("twin", "boss", "Восток", Layer::Underground, Some(3)),
            marker("plain", "talisman", "Запад", Layer::Surface, None),
            marker("dlc", "boss", "", Layer::Dlc, None),
        ])
        .unwrap();
        let own = marker("custom:1", "custom", "", Layer::Surface, None);
        (set, vec![own], Marks::default(), ViewState::default())
    }

    #[test]
    fn regions_hide_markers_until_opened() {
        use Visibility::*;
        let (set, own, mut marks, mut view) = setup();
        let see =
            |marks: &Marks, view: &ViewState| Snapshot::new(&set, &own, marks, view).visibility;
        assert_eq!(
            see(&marks, &view),
            [Hidden, Hidden, Hidden, Hidden, Hidden, Masked, Full]
        );

        marks.save_flags.insert(1, true);
        assert_eq!(
            see(&marks, &view),
            [Full, Masked, Hidden, Hidden, Masked, Masked, Full]
        );

        view.opened_regions.insert("Восток".into());
        view.revealed.insert("west".into());
        assert_eq!(
            see(&marks, &view),
            [Full, Full, Masked, Masked, Masked, Masked, Full]
        );

        view.show_spoilers = true;
        assert_eq!(see(&Marks::default(), &view), [Full; 7]);
    }

    #[test]
    fn renewables_follow_regions_but_not_progress() {
        let mut plant = test_marker("plant", "", "", None);
        plant.category = "renewable".into();
        plant.region = Some("Запад".into());
        let set = MarkerSet::new(vec![plant]).unwrap();
        let mut view = ViewState::default();
        let see = |view: &ViewState| Snapshot::new(&set, &[], &Marks::default(), view);
        assert_eq!(see(&view).visibility, [Visibility::Hidden]);
        view.opened_regions.insert("Запад".into());
        assert_eq!(see(&view).visibility, [Visibility::Full]);
        assert_eq!(see(&view).totals(&set, &[], false), Totals::default());
    }

    #[test]
    fn enemy_counts_in_every_category_but_once_in_total() {
        let mut enemy = test_marker("enemy", "", "", Some(1));
        enemy.category = "unique_enemy".into();
        enemy.also = vec!["weapon".into(), "unique_enemy".into()];
        let set = MarkerSet::new(vec![enemy]).unwrap();
        let mut marks = Marks::default();
        marks.save_flags.insert(1, true);
        let view = ViewState::default();
        let totals = Snapshot::new(&set, &[], &marks, &view).totals(&set, &[], false);
        let one = Count { found: 1, total: 1 };
        assert_eq!((totals.all, totals.unique), (one, one));
        assert_eq!(totals.categories["unique_enemy"], one);
        assert_eq!(totals.categories["weapon"], one);
    }

    #[test]
    fn regions_and_layers_open_from_finds_or_by_hand() {
        let (set, own, mut marks, mut view) = setup();
        marks.manual.insert("grace".into(), true);
        view.opened_regions.insert("Запад".into());
        let snapshot = Snapshot::new(&set, &own, &marks, &view);
        let region = |name: &str| snapshot.regions.iter().find(|r| r.name == name).unwrap();
        assert!(region("Запад").open && !region("Запад").manual);
        assert!(!region("Восток").open);
        assert!(!snapshot.layer_known(Layer::Underground, &view));
        view.opened_regions.insert("Восток".into());
        let snapshot = Snapshot::new(&set, &own, &marks, &view);
        assert!(snapshot.layer_known(Layer::Underground, &view));
    }

    /// West and east have a fragment each; the strait between them needs both.
    #[test]
    fn covered_ground_shows_only_its_fragment() {
        use Visibility::*;
        let marker = |id: &str, category: &str, region: &str, flag, fog: &[u32]| Marker {
            category: category.into(),
            region: Some(region.into()),
            fog: fog.to_vec(),
            ..test_marker(id, "", "", flag)
        };
        let piece = |bit, needs: &[&str]| fog::Piece {
            layer: Layer::Surface,
            bit,
            needs: needs.iter().map(|s| (*s).into()).collect(),
        };
        let set = MarkerSet::from_data(crate::MarkerData {
            markers: vec![
                marker("west map", "map_fragment", "west", Some(1), &[]),
                marker("east map", "map_fragment", "east", Some(2), &[]),
                marker("west grace", "site_of_grace", "west", Some(3), &[0b001]),
                marker("west boss", "boss", "west", Some(4), &[0b001]),
                marker("ship", "boss", "west", Some(5), &[0b100]),
                marker("east boss", "boss", "east", Some(6), &[0b010, 0b100]),
            ],
            pieces: vec![
                piece(0, &["west map"]),
                piece(1, &["east map"]),
                piece(2, &["west map", "east map"]),
            ],
            ..Default::default()
        })
        .unwrap();
        let see = |found: &[u32], view: &ViewState| {
            let marks = Marks {
                save_flags: found.iter().map(|f| (*f, true)).collect(),
                ..Default::default()
            };
            let snapshot = Snapshot::new(&set, &[], &marks, view);
            let pieces = snapshot.pieces[&Layer::Surface];
            (snapshot.visibility, snapshot.covered, pieces)
        };
        let mut view = ViewState::default();
        let (visibility, _, pieces) = see(&[], &view);
        assert_eq!(pieces, 0);
        assert_eq!(visibility, [Masked, Masked, Hidden, Hidden, Hidden, Hidden]);

        // Been there without the fragment: the region is open, but the ground isn't.
        let (visibility, covered, _) = see(&[3], &view);
        assert_eq!(visibility, [Masked, Masked, Full, Hidden, Hidden, Hidden]);
        assert!(covered[2], "a found one counts but isn't drawn");

        let (visibility, covered, pieces) = see(&[1, 3], &view);
        assert_eq!(pieces, 0b001);
        assert_eq!(visibility, [Full, Masked, Full, Masked, Hidden, Hidden]);
        assert!(!covered[2]);

        let (visibility, _, pieces) = see(&[1, 2], &view);
        assert_eq!(pieces, 0b111);
        assert_eq!(visibility, [Full, Full, Masked, Masked, Masked, Masked]);

        view.opened_regions.insert("east".into());
        let (visibility, covered, pieces) = see(&[], &view);
        assert_eq!((visibility[5], covered[5], pieces), (Masked, false, 0b010));
        view.show_spoilers = true;
        let (visibility, covered, pieces) = see(&[], &view);
        assert_eq!((visibility, pieces), (vec![Full; 6], fog::ALL));
        assert!(!covered.contains(&true));
    }

    #[test]
    fn totals_skip_closed_regions_and_count_a_flag_once() {
        let (set, own, mut marks, mut view) = setup();
        marks.save_flags.insert(1, true);
        let totals = Snapshot::new(&set, &own, &marks, &view).totals(&set, &own, false);
        assert_eq!(totals.categories["boss"], Count { found: 0, total: 1 });
        assert_eq!(totals.all, Count { found: 1, total: 3 });

        view.show_spoilers = true;
        marks.manual.insert("twin".into(), true);
        let snapshot = Snapshot::new(&set, &own, &marks, &view);
        let totals = snapshot.totals(&set, &own, false);
        assert_eq!(totals.categories["boss"], Count { found: 1, total: 2 });
        // Flags 1, 2, 3 and the flagless item: the twin adds
        // nothing to boss 3, own markers aren't progress.
        assert_eq!(totals.all, Count { found: 2, total: 4 });
        assert_eq!(totals.categories["custom"], Count { found: 0, total: 1 });
        assert_eq!(totals.unique, Count { found: 2, total: 3 });
        assert_eq!(
            totals.layers[&Layer::Underground],
            Count { found: 1, total: 1 }
        );
        assert_eq!(
            snapshot.totals(&set, &own, true).all,
            Count { found: 0, total: 1 }
        );
    }

    #[test]
    fn find_in_two_layers_belongs_to_the_first_visible_place() {
        let place = |id: &str, region: &str, layer| Marker {
            category: "golden_seed".into(),
            region: Some(region.into()),
            layer,
            ..test_marker(id, "", "", Some(7))
        };
        let set = MarkerSet::new(vec![
            place("up", "Запад", Layer::Surface),
            place("down", "Восток", Layer::Underground),
        ])
        .unwrap();
        let count = |open: &[&str]| {
            let mut view = ViewState::default();
            view.opened_regions.extend(open.iter().map(|r| (*r).into()));
            Snapshot::new(&set, &[], &Marks::default(), &view).totals(&set, &[], false)
        };
        let one = Count { found: 0, total: 1 };
        let both = count(&["Запад", "Восток"]);
        assert_eq!((both.all, both.categories["golden_seed"]), (one, one));
        assert_eq!(both.layers, [(Layer::Surface, one)].into());
        let below = count(&["Восток"]);
        assert_eq!(below.layers, [(Layer::Underground, one)].into());
    }
}

#[cfg(test)]
mod people_tests {
    use super::*;
    use crate::{Character, EDITION_FLAG, Goods, Item, MarkerData, Place, marker::test_marker};

    /// Two merchants sell one sorcery that also lies on the map; the first one has keys too.
    fn data() -> MarkerData {
        let item = |name: &str| Item {
            name: [("en".to_string(), name.to_string())].into(),
            count: 1,
            ..Default::default()
        };
        let place = |id: &str, person: &str| Marker {
            category: "merchant".into(),
            region: Some("West".into()),
            place: Some(Place {
                person: person.into(),
                hidden: vec![],
            }),
            ..test_marker(id, "", "", None)
        };
        let goods = |name: &str, category: &str, flag| Goods {
            item: item(name),
            category: category.into(),
            stock: Some(flag),
            quantity: 1,
            ..Default::default()
        };
        let mut chest = test_marker("chest", "", "", Some(1));
        chest.category = "sorcery".into();
        chest.items = vec![item("Comet")];
        MarkerData {
            markers: vec![chest, place("a", "pa"), place("b", "pb")],
            characters: vec![
                Character {
                    id: "pa".into(),
                    dead: Some(3),
                    shop: vec![
                        goods("Comet", "sorcery", 10),
                        goods("Arc", "sorcery", 20),
                        goods("Key", "stonesword_key", 30),
                    ],
                    ..Default::default()
                },
                Character {
                    id: "pb".into(),
                    shop: vec![
                        goods("Arc", "sorcery", 40),
                        goods("Key", "stonesword_key", 50),
                    ],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn unique_items_count_once_and_people_stay_out_of_progress() {
        let set = MarkerSet::from_data(data()).unwrap();
        let mut marks = Marks::default();
        marks.save_flags.insert(20, true);
        let view = ViewState {
            show_spoilers: true,
            ..Default::default()
        };
        let totals = Snapshot::new(&set, &[], &marks, &view).totals(&set, &[], false);
        // The comet from the map and the "arc" from two shops; different keys.
        assert_eq!(totals.categories["sorcery"], Count { found: 1, total: 2 });
        assert_eq!(
            totals.categories["stonesword_key"],
            Count { found: 0, total: 2 }
        );
        assert_eq!(totals.categories["merchant"], Count { found: 0, total: 2 });
        assert_eq!(totals.all, Count { found: 1, total: 4 });
    }

    #[test]
    fn without_the_edition_its_finds_are_neither_shown_nor_counted() {
        let mut data = data();
        data.edition.insert("chest".into());
        data.characters[1].shop[0].release = Some(EDITION_FLAG);
        data.characters[0].shop.clear();
        let set = MarkerSet::from_data(data).unwrap();
        let view = ViewState {
            show_spoilers: true,
            ..Default::default()
        };
        let sorceries = |flags: &[(u32, bool)]| {
            let mut marks = Marks::default();
            marks.save_flags.extend(flags.iter().copied());
            let snapshot = Snapshot::new(&set, &[], &marks, &view);
            let totals = snapshot.totals(&set, &[], false);
            let count = totals.categories.get("sorcery").map_or(0, |c| c.total);
            (snapshot.visibility[0], count)
        };
        assert_eq!(
            sorceries(&[]),
            (Visibility::Full, 2),
            "the save says nothing"
        );
        assert_eq!(sorceries(&[(EDITION_FLAG, true)]), (Visibility::Full, 2));
        assert_eq!(sorceries(&[(EDITION_FLAG, false)]), (Visibility::Hidden, 0));
        let got = [(EDITION_FLAG, false), (1, true), (40, true)];
        assert_eq!(sorceries(&got), (Visibility::Full, 2), "already found");
    }

    fn sorceries(flag: u32) -> (Snapshot, Count) {
        let set = MarkerSet::from_data(data()).unwrap();
        let mut marks = Marks::default();
        marks.save_flags.insert(flag, true);
        let view = ViewState {
            show_spoilers: true,
            ..Default::default()
        };
        let snapshot = Snapshot::new(&set, &[], &marks, &view);
        let count = snapshot.totals(&set, &[], false).categories["sorcery"];
        (snapshot, count)
    }

    #[test]
    fn bought_from_either_seller_is_found() {
        // The "arc" was bought from the second seller while the first one comes first in the list.
        assert_eq!(sorceries(40).1, Count { found: 1, total: 2 });
    }

    #[test]
    fn bought_item_from_the_map_is_counted_but_the_chest_stays_closed() {
        let (snapshot, count) = sorceries(10);
        assert_eq!(count, Count { found: 1, total: 2 });
        assert!(!snapshot.status[0].found());
    }

    #[test]
    fn without_save_data_nobody_is_away() {
        let mut data = data();
        // One spot is removed by a script with flag 8, the other only exists with it.
        let off = |want| vec![vec![vec![crate::Cond::flag(8, want)]]];
        data.markers[1].place.as_mut().unwrap().hidden = off(true);
        let mut second = data.markers[1].clone();
        second.id = "a2".into();
        second.place.as_mut().unwrap().hidden = off(false);
        data.markers.push(second);
        let set = MarkerSet::from_data(data).unwrap();
        let see = |marks: &Marks| Snapshot::new(&set, &[], marks, &ViewState::default()).away;
        assert_eq!(see(&Marks::default()), [false; 4]);
        let mut marks = Marks::default();
        marks.save_flags.insert(8, true);
        assert_eq!(see(&marks), [false, true, false, false]);
    }

    #[test]
    fn a_find_follows_the_character_who_has_it() {
        let npc = |spot: &str, hidden| Marker {
            place: Some(crate::Place {
                person: "pa".into(),
                hidden: vec![vec![vec![crate::Cond::flag(8, hidden)]]],
            }),
            ..test_marker(&format!("npc:{spot}"), "", "", None)
        };
        let seed = |spot: &str| test_marker(&format!("lot:7:{spot}"), "", "", Some(70));
        let mut data = data();
        // They leave "a" for "b" with flag 8.
        data.markers = vec![npc("a", true), npc("b", false), seed("a"), seed("b")];
        let set = MarkerSet::from_data(data).unwrap();
        let see = |flags: &[(u32, bool)]| {
            let mut marks = Marks::default();
            marks.save_flags.extend(flags.iter().copied());
            let away = Snapshot::new(&set, &[], &marks, &ViewState::default()).away;
            [away[2], away[3]]
        };
        assert_eq!(see(&[]), [false, false], "the save says nothing");
        assert_eq!(see(&[(8, false)]), [false, true]);
        assert_eq!(see(&[(8, true)]), [true, false]);
        assert_eq!(see(&[(8, true), (3, true)]), [false, false], "dead");
    }

    #[test]
    fn dead_merchant_stays_on_the_map_and_loses_goods() {
        let set = MarkerSet::from_data(data()).unwrap();
        let mut marks = Marks::default();
        marks.save_flags.insert(3, true);
        let view = ViewState::default();
        let snapshot = Snapshot::new(&set, &[], &marks, &view);
        assert!(
            snapshot.lost_goods.is_empty(),
            "region closed: don't name it"
        );
        let view = ViewState {
            show_spoilers: true,
            ..Default::default()
        };
        let snapshot = Snapshot::new(&set, &[], &marks, &view);
        assert_eq!(snapshot.lost_goods, ["pa".to_string()].into());
        assert_eq!(snapshot.away, [false, false, false]);
    }
}
