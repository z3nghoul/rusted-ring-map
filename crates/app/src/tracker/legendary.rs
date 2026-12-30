//! Legendary items from the four base game achievements.

use gpui_kit::SharedString;
use tracker_core::{Bought, MarkerSet, Names, Visibility, localized};

use super::Tracker;
use crate::i18n;

/// An item and the markers where it can be taken: marker index and item index in it.
pub(super) struct Legend {
    name: Names,
    places: Vec<(usize, usize)>,
}

pub struct LegendRow {
    /// Where the row leads.
    pub marker: usize,
    pub item: Option<usize>,
    pub name: SharedString,
    pub got: bool,
}

pub struct LegendList {
    pub key: &'static str,
    pub total: usize,
    pub rows: Vec<LegendRow>,
    /// How many items are in closed areas.
    pub hidden: usize,
}

pub(super) fn load(markers: &MarkerSet) -> [(&'static str, Vec<Legend>); 4] {
    let find = |names: Vec<String>| -> Vec<Legend> {
        let wanted = |name: &str, item: &Names| {
            // Game names sometimes contain a non-breaking space.
            let english = item.get("en");
            let plain = |c| if c == '\u{a0}' { ' ' } else { c };
            english.is_some_and(|en| en.chars().map(plain).eq(name.chars()))
        };
        let legends = names.into_iter().map(|name| {
            let mut own = Names::from([("en".to_string(), name.clone())]);
            let mut places = vec![];
            for (i, marker) in markers.all().iter().enumerate() {
                for (n, item) in marker.items.iter().enumerate() {
                    if wanted(&name, &item.name) {
                        own.clone_from(&item.name);
                        places.push((i, n));
                    }
                }
            }
            let mut goods = markers.characters().iter().flat_map(|c| &c.shop);
            if let Some(goods) = goods.find(|g| wanted(&name, &g.item.name)) {
                own.clone_from(&goods.item.name);
            }
            Legend { name: own, places }
        });
        legends.collect()
    };
    tracker_core::legendary().map(|(key, names)| (key, find(names)))
}

impl Tracker {
    pub fn legendary(&self) -> Vec<LegendList> {
        let lists = self.legends.iter().map(|(key, legends)| {
            let rows: Vec<LegendRow> = legends.iter().filter_map(|l| self.legend(l)).collect();
            LegendList {
                key,
                total: legends.len(),
                hidden: legends.len() - rows.len(),
                rows,
            }
        });
        lists.collect()
    }

    /// Picture of the item itself, if it can be named already.
    pub fn legend_picture(&self, row: &LegendRow) -> Option<&str> {
        let marker = self.marker(row.marker);
        if let Some(n) = row.item {
            return marker.items[n].picture.as_deref();
        }
        let mut goods = self.person(row.marker)?.shop.iter();
        let own = |name| localized(name, &i18n::current()) == row.name.as_ref();
        goods.find(|g| own(&g.item.name))?.item.picture.as_deref()
    }

    /// `None`: none of the places is open yet.
    fn legend(&self, legend: &Legend) -> Option<LegendRow> {
        let own_name = || SharedString::from(localized(&legend.name, &i18n::current()).to_string());
        let mut goods = self.markers.characters().iter().flat_map(|c| &c.shop);
        let bought =
            goods.any(|g| g.item.name == legend.name && self.bought(g) == Some(Bought::All));
        let taken = |&&(i, _): &&(usize, usize)| self.status(i).found();
        let full = |&&(i, _): &&(usize, usize)| self.visibility(i) == Visibility::Full;
        let seen = |&&(i, _): &&(usize, usize)| self.visibility(i) != Visibility::Hidden;
        let places = || legend.places.iter();
        let taken = places().find(taken);
        if let Some(&(marker, n)) = taken.or_else(|| places().find(full)) {
            return Some(LegendRow {
                marker,
                item: Some(n),
                name: own_name(),
                got: taken.is_some() || bought,
            });
        }
        if let Some(sale) = self.sellers(&legend.name).into_iter().next() {
            return Some(LegendRow {
                marker: sale.marker,
                item: None,
                name: own_name(),
                got: bought,
            });
        }
        // The place is open but its content is still secret: the row takes the marker's own name.
        let &(marker, _) = places().find(seen)?;
        Some(LegendRow {
            marker,
            item: None,
            name: self.name(marker),
            got: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use tracker_core::{Categories, Character, Goods, Item, Names, Place};

    use super::Tracker;
    use crate::demo;

    #[test]
    fn legends_follow_the_save_and_keep_secrets() {
        let item = |name: &str| Item {
            name: Names::from([("en".into(), name.into()), ("ru".into(), name.into())]),
            count: 1,
            ..Default::default()
        };
        let mut data = demo::markers(500, &Categories::builtin());
        let mut add = |id: &str, flag, items: Vec<Item>| {
            let mut marker = data.markers[0].clone();
            marker.id = id.into();
            marker.category = "weapon".into();
            marker.region = None;
            marker.flag = flag;
            marker.items = items;
            data.markers.push(marker);
        };
        // Two places for one item: either is enough.
        add("lot:1", Some(9001), vec![item("Devourer's Scepter")]);
        add("lot:2", Some(9002), vec![item("Devourer's Scepter")]);
        add("lot:3", Some(9003), vec![item("Erdtree's Favor\u{a0}+2")]);
        add("npc", None, vec![]);
        data.markers.last_mut().unwrap().place = Some(Place {
            person: "p".into(),
            hidden: vec![],
        });
        data.characters.push(Character {
            id: "p".into(),
            shop: vec![Goods {
                item: item("Greyoll's Roar"),
                stock: Some(9004),
                quantity: 1,
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut t = Tracker::for_test(data);
        let rows = |t: &Tracker| -> Vec<(String, String, bool)> {
            let rows = t.legendary().into_iter().flat_map(|l| l.rows);
            rows.map(|r| (t.marker(r.marker).id.clone(), r.name.to_string(), r.got))
                .collect()
        };
        let row = |id: &str, name: &str, got| (id.to_string(), name.to_string(), got);
        let totals: Vec<_> = t.legendary().iter().map(|l| l.total).collect();
        assert_eq!(totals, [9, 8, 7, 6]);
        assert_eq!(
            rows(&t),
            [
                row("lot:1", "Devourer's Scepter", false),
                row("lot:3", "Erdtree's Favor\u{a0}+2", false),
                row("npc", "Greyoll's Roar", false),
            ]
        );
        t.change_view(|view| view.show_spoilers = false);
        assert!(rows(&t).iter().all(|r| !r.1.contains("Scepter")));
        t.set_save_flags(vec![(9002, true), (9003, false), (9004, true)]);
        assert_eq!(rows(&t)[0], row("lot:2", "Devourer's Scepter", true));
        t.change_view(|view| view.show_spoilers = true);
        assert_eq!(rows(&t)[2], row("npc", "Greyoll's Roar", true));
    }
}
