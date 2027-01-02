//! Search: markers, items in them, random drops.

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::SharedString;
use tracker_core::{
    Dropper, Names, RandomDrop, Visibility, closest_item, localized, matches, names_exactly,
};

use super::Tracker;
use crate::i18n::{self, t};

/// A search row.
pub struct FoundRow {
    pub marker: usize,
    pub name: SharedString,
    /// Category, area or number of possible places.
    pub about: SharedString,
    /// Index of the marker item it was found by.
    pub item: Option<usize>,
}

/// Random drop matching the query: information only, nowhere to go.
pub struct DropRow {
    pub name: SharedString,
    pub about: SharedString,
}

impl Tracker {
    /// Searches what's open: names of hidden markers must not leak.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let mut hits = self.search.search(query);
        hits.retain(|&i| {
            self.visibility(i) == Visibility::Full
                && !self.secondary_sign(i)
                && self.is_found_openly(i, query)
        });
        let sellers = self.one_place_each(&mut hits, query);
        // There are hundreds of bushes of one plant: one-time finds matter
        // more. First what is itself called that, then sellers: an item
        // can have dozens of places on the map, and shops would drown.
        hits.sort_by_key(|&i| {
            let rank = match i {
                _ if self.is_called(i, query) => 0,
                _ if sellers.contains(&i) => 1,
                _ => 2,
            };
            (rank, self.is_renewable(i))
        });
        // Among identical names, found ones go lower, and so do spots a character has left.
        let mut first: BTreeMap<&Names, usize> = BTreeMap::new();
        for (n, &i) in hits.iter().enumerate() {
            first.entry(&self.marker(i).name).or_insert(n);
        }
        hits.sort_by_key(|&i| {
            let name = first[&self.marker(i).name];
            (name, self.status(i).found(), self.is_away(i))
        });
        // A find with several possible places takes one row.
        let mut repeated = BTreeSet::new();
        hits.retain(|&i| {
            let new = !repeated.contains(&i);
            if new {
                repeated.extend(self.siblings(i));
            }
            new
        });
        hits
    }

    /// First search rows and the total found. Repeats show the area instead of the category.
    pub fn found_rows(&self, query: &str, limit: usize) -> (Vec<FoundRow>, usize) {
        let hits = self.search(query);
        let total = hits.len();
        let mut rows: Vec<FoundRow> = hits
            .into_iter()
            .take(limit)
            .map(|i| {
                let (name, about, item) = self.result(i, query);
                FoundRow {
                    marker: i,
                    name,
                    about,
                    item,
                }
            })
            .collect();
        let mut same: BTreeMap<SharedString, usize> = BTreeMap::new();
        for row in &rows {
            *same.entry(row.name.clone()).or_default() += 1;
        }
        for row in &mut rows {
            let places = 1 + self.siblings(row.marker).len();
            if let Some(count) = self.arena_count(row.marker) {
                row.about = t!("marker.arena_signs", count = count);
            } else if places > 1 {
                row.about = t!("search.places", count = places);
            } else if let Some(region) = &self.marker(row.marker).region
                && same[&row.name] > 1
            {
                row.about = self.region_name(region);
            }
        }
        (rows, total)
    }

    /// The query matches the marker's own name, not the item it was named after.
    fn is_called(&self, i: usize, query: &str) -> bool {
        let marker = self.marker(i);
        names_exactly(query, &marker.name) && !marker.items.iter().any(|g| g.name == marker.name)
    }

    /// A search row: name and category of the marker or
    /// of its best matching item, and the item index.
    pub fn result(&self, i: usize, query: &str) -> (SharedString, SharedString, Option<usize>) {
        let marker = self.marker(i);
        // A merchant's goods are listed separately.
        let known = marker.place.is_none() && self.visibility(i) == Visibility::Full;
        let found = known.then(|| closest_item(query, marker)).flatten();
        let item = found.map(|n| &marker.items[n]);
        let Some(item) = item.filter(|item| item.name != marker.name) else {
            return (self.name(i), self.category_name(i), found);
        };
        let category = item.category.as_ref().unwrap_or(&marker.category);
        let name = localized(&item.name, &i18n::current()).to_string();
        (name.into(), t!(format!("category.{category}")), found)
    }

    /// Which matches of the query drop at random from enemies in open areas.
    pub fn drop_rows(&self, query: &str) -> Vec<DropRow> {
        let open = |region: &String| {
            let mut regions = self.snapshot.regions.iter();
            self.view().show_spoilers || regions.any(|r| r.open && r.name == *region)
        };
        // Pieces of one set drop from the same enemies, so one row is enough.
        // Last field: all pieces share the same areas.
        let mut sets: Vec<(&RandomDrop, usize, bool)> = vec![];
        let mut hits: Vec<_> = self.markers.drops().iter().collect();
        hits.retain(|d| matches(query, &d.item.name));
        hits.sort_by_key(|d| !names_exactly(query, &d.item.name));
        for drop in hits {
            let armor = |d: &RandomDrop| d.item.category.as_deref() == Some("armor");
            let names = |d: &RandomDrop| -> BTreeSet<Names> {
                d.from.iter().map(|f| f.name.clone()).collect()
            };
            let same = |d: &RandomDrop| armor(d) && armor(drop) && names(d) == names(drop);
            match sets.iter_mut().find(|(first, ..)| same(first)) {
                Some((first, more, one_place)) => {
                    *more += 1;
                    *one_place &= first.from == drop.from;
                }
                None => sets.push((drop, 0, true)),
            }
        }
        let language = i18n::current();
        let row = |(drop, more, one_place): (&RandomDrop, usize, bool)| {
            let seen = |d: &&Dropper| d.regions.is_empty() || d.regions.iter().any(open);
            let from: Vec<&Dropper> = drop.from.iter().filter(seen).collect();
            let first = from.first()?;
            let mut who = match first.name.is_empty() {
                true => t!("search.enemy").to_string(),
                false => localized(&first.name, &language).to_string(),
            };
            if from.len() > 1 {
                who = t!("search.enemies", name = who, count = from.len() - 1).to_string();
            } else if one_place
                && let (1, Some(region)) = (first.regions.len(), first.regions.first())
            {
                who = format!("{who}, {}", self.region_name(region));
            }
            let mut name = localized(&drop.item.name, &language).to_string();
            if more > 0 {
                name += &format!(" +{more}");
            }
            Some(DropRow {
                name: name.into(),
                about: t!("search.random", from = who),
            })
        };
        sets.into_iter().filter_map(row).collect()
    }
}
