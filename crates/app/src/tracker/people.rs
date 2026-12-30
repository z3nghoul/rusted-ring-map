//! Characters in the app: state, shops and who sells
//! what. Those hidden by spoiler settings aren't named.

use std::{borrow::Cow, collections::BTreeMap};

use gpui_kit::SharedString;
use tracker_core::{
    After, Bought, Character, Goods, Marker, MarkerSet, Names, SearchIndex, State, Visibility,
    localized, matches,
};

use super::Tracker;
use crate::i18n::{self, t};

/// Where an item can be bought, or why it no longer can.
pub struct Sale {
    /// Marker of the seller; for one gone without a bell bearing it's their own.
    pub marker: usize,
    pub goods: Goods,
    /// Can no longer be bought.
    pub lost: bool,
}

/// Where everything that shops take as payment, or that unlocks goods, lies.
pub(super) fn holders(markers: &MarkerSet) -> BTreeMap<Names, Vec<usize>> {
    let shops = markers.characters().iter().flat_map(|c| &c.shop);
    let wanted = shops.flat_map(|goods| {
        let given = match &goods.after {
            Some(After::Give(item)) => Some(&item.name),
            _ => None,
        };
        given.into_iter().chain([&goods.currency])
    });
    let mut holders: BTreeMap<Names, Vec<usize>> = wanted
        .filter(|name| !name.is_empty())
        .map(|name| (name.clone(), vec![]))
        .collect();
    for (i, marker) in markers.all().iter().enumerate() {
        for item in &marker.items {
            if let Some(places) = holders.get_mut(&item.name)
                && places.last() != Some(&i)
            {
                places.push(i);
            }
        }
    }
    holders
}

impl Tracker {
    pub fn person(&self, i: usize) -> Option<&Character> {
        let place = self.marker(i).place.as_ref()?;
        self.markers.character(&place.person)
    }

    /// All visible markers of a person, the ones where they are now first.
    pub fn places(&self, id: &str) -> Vec<usize> {
        let mut places: Vec<usize> = (0..self.markers.all().len())
            .filter(|&i| {
                let place = self.marker(i).place.as_ref();
                place.is_some_and(|p| p.person == id) && self.visibility(i) != Visibility::Hidden
            })
            .collect();
        places.sort_by_key(|&i| self.snapshot.away[i]);
        places
    }

    /// The marker a person is shown by in search and links: only a named one.
    pub(super) fn face(&self, id: &str) -> Option<usize> {
        let mut places = self.places(id).into_iter();
        places.find(|&i| self.visibility(i) == Visibility::Full)
    }

    /// The character isn't here right now.
    pub fn is_away(&self, i: usize) -> bool {
        self.snapshot.away[i]
    }

    /// Alive, but at none of the spots right now.
    pub fn nowhere(&self, id: &str) -> bool {
        (0..self.markers.all().len()).all(|i| {
            let place = self.marker(i).place.as_ref();
            place.is_none_or(|p| p.person != id) || self.snapshot.away[i]
        })
    }

    pub fn state(&self, person: &Character) -> Option<State> {
        person.state(&self.marks)
    }

    pub fn lost(&self, person: &Character) -> bool {
        person.lost(&self.marks)
    }

    pub fn bell_given(&self, person: &Character) -> bool {
        person.bell_given(&self.marks)
    }

    pub fn bought(&self, goods: &Goods) -> Option<Bought> {
        goods.bought(&self.marks)
    }

    pub fn bought_by_hand(&self, goods: &Goods) -> bool {
        let key = goods.choice();
        key.is_some_and(|k| self.marks.choices.contains_key(&k))
    }

    /// Manual mark about a character or purchase; `None` goes back to the save.
    pub fn choose(&mut self, key: &str, value: Option<u8>) {
        self.attempt(|t| {
            t.store.set_choice(t.profile.id, key, value)?;
            t.reload()
        });
    }

    /// A character's shop by talk script: own goods, plus others' for whoever takes bell bearings.
    pub fn shelves(&self, person: &Character) -> Vec<(Option<usize>, Vec<Goods>)> {
        let shop = |p: &Character| -> Vec<Goods> {
            let goods = p.shop.iter().filter(|g| !g.is_absent(&self.marks));
            goods.cloned().collect()
        };
        let mut shelves = vec![(None, shop(person))];
        if person.takes_bells {
            for other in self.markers.characters() {
                if other.bell_given(&self.marks)
                    && let Some(face) = self.face(&other.id)
                {
                    shelves.push((Some(face), shop(other)));
                }
            }
        }
        shelves
    }

    /// The Twin Maiden Husks marker.
    pub fn twins(&self) -> Option<usize> {
        let twins = self.markers.characters().iter().find(|c| c.takes_bells)?;
        self.face(&twins.id)
    }

    /// Marker holding the bell bearing of a gone merchant.
    pub fn bell_place(&self, person: &Character) -> Option<usize> {
        let name = &person.bell.as_ref()?.name;
        (0..self.markers.all().len()).find(|&i| {
            let marker = self.marker(i);
            self.visibility(i) == Visibility::Full
                && marker.categories().any(|c| c == "bell_bearing")
                && marker.items.iter().any(|item| item.name == *name)
        })
    }

    /// Who sells goods matching `wanted`.
    pub fn sales(&self, wanted: impl Fn(&Goods) -> bool) -> Vec<Sale> {
        let mut sales = vec![];
        for person in self.markers.characters() {
            let goods: Vec<&Goods> = {
                let goods = person.shop.iter().filter(|g| !g.is_absent(&self.marks));
                goods.filter(|g| wanted(g)).collect()
            };
            if goods.is_empty() {
                continue;
            }
            let (seller, lost) = if !person.lost(&self.marks) {
                (self.face(&person.id), false)
            } else if person.bell.is_some() && person.bell_given(&self.marks) {
                (self.twins(), false)
            } else {
                // The bearing isn't handed in yet: you can buy once you bring it.
                (self.face(&person.id), person.bell.is_none())
            };
            let Some(marker) = seller else { continue };
            sales.extend(goods.into_iter().map(|goods| Sale {
                marker,
                goods: goods.clone(),
                lost,
            }));
        }
        sales
    }

    /// Goods of this marker or all others matching a search query.
    pub fn sales_like(&self, query: &str) -> Vec<Sale> {
        self.sales(|g| {
            (matches(query, &g.item.name)
                || g.ash.as_ref().is_some_and(|a| matches(query, &a.name)))
                && self.is_known(g)
        })
    }

    /// Sellers of an item with this name.
    pub fn sellers(&self, name: &Names) -> Vec<Sale> {
        self.sales(|g| g.item.name == *name && self.is_known(g))
    }

    /// "1500 runes · bought". An item not in the shop yet names the reason instead of the stock.
    pub fn terms(&self, goods: &Goods, lost: bool) -> SharedString {
        let language = i18n::current();
        let price = if goods.currency.is_empty() {
            t!("shop.runes", price = goods.price)
        } else {
            let currency = localized(&goods.currency, &language);
            match goods.price {
                1 => currency.to_string().into(),
                price => format!("{price} × {currency}").into(),
            }
        };
        let left = match (goods.stock, self.bought(goods)) {
            (_, Some(Bought::All)) => t!("shop.bought"),
            _ if lost => t!("shop.lost"),
            _ if let Some(reason) = self.release(goods) => reason,
            (None, _) => t!("shop.endless"),
            (_, Some(Bought::Part)) => t!("shop.partly"),
            (_, Some(Bought::No)) if goods.quantity > 1 => {
                t!("shop.left", count = goods.quantity)
            }
            (_, Some(Bought::No)) => t!("shop.available"),
            (_, None) => t!("shop.unknown"),
        };
        let edition = t!("marker.edition");
        // While the save doesn't show the edition, the edition is the reason.
        if goods.is_edition() && left != edition {
            return format!("{price} · {left} · {edition}").into();
        }
        format!("{price} · {left}").into()
    }

    /// An item can be named if neither it nor its price gives away a hidden boss.
    pub fn is_known(&self, goods: &Goods) -> bool {
        if matches!(self.bought(goods), Some(Bought::All | Bought::Part)) {
            return true;
        }
        if goods.is_absent(&self.marks) {
            return false;
        }
        let boss = match &goods.after {
            Some(After::Boss(id)) if self.release(goods).is_some() => self.index_of(id),
            _ => None,
        };
        let price = match self.held(&goods.currency) {
            &[i] if super::is_boss(self.marker(i)) => Some(i),
            _ => None,
        };
        let mut secrets = boss.into_iter().chain(price);
        secrets.all(|i| self.visibility(i) == Visibility::Full)
    }

    /// Why an item isn't in the shop yet. A hidden boss or bell bearing isn't named.
    pub fn release(&self, goods: &Goods) -> Option<SharedString> {
        let flag = goods.release?;
        if self.marks.save_flags.get(&flag) == Some(&true) {
            return None;
        }
        let language = i18n::current();
        let known = |i: &usize| self.visibility(*i) == Visibility::Full;
        Some(match &goods.after {
            Some(After::Boss(id)) => match self.index_of(id).filter(known) {
                Some(i) => t!("shop.after_boss", name = self.name(i)),
                None => t!("shop.after_hidden_boss"),
            },
            Some(After::Give(item)) if self.held(&item.name).iter().any(known) => {
                let name = localized(&item.name, &language).to_string();
                t!("shop.after_item", item = name)
            }
            Some(After::Give(_)) => t!("shop.after_hidden_item"),
            Some(After::Note(text)) => localized(text, &language).to_string().into(),
            None => t!("shop.later"),
        })
    }

    fn held(&self, item: &Names) -> &[usize] {
        self.holders.get(item).map_or(&[], Vec::as_slice)
    }

    /// For search: a merchant's place is also found by the name of an item.
    pub(super) fn searchable<'a>(
        &self,
        marker: &'a Marker,
        shown: impl Fn(&Goods) -> bool,
    ) -> Cow<'a, Marker> {
        let place = marker.place.as_ref();
        let Some(person) = place.and_then(|place| self.markers.character(&place.person)) else {
            return Cow::Borrowed(marker);
        };
        let goods = person.shop.iter().filter(|g| shown(g));
        Cow::Owned(Marker {
            items: goods
                .flat_map(|g| std::iter::once(&g.item).chain(&g.ash))
                .cloned()
                .collect(),
            ..marker.clone()
        })
    }

    /// The seller was found, and not through a hidden item.
    pub(super) fn is_found_openly(&self, i: usize, query: &str) -> bool {
        let secret = |person: &Character| person.shop.iter().any(|g| !self.is_known(g));
        !self.person(i).is_some_and(secret) || {
            let open = self.searchable(self.marker(i), |g| self.is_known(g));
            !SearchIndex::new([&*open]).search(query).is_empty()
        }
    }

    /// Only one of a person's places stays in search. A dead one without a handed-in
    /// bearing, and the Twins who got someone else's, are already listed among sellers.
    pub(super) fn one_place_each(&self, hits: &mut Vec<usize>, query: &str) -> Vec<usize> {
        let sellers: Vec<usize> = self.sales_like(query).iter().map(|s| s.marker).collect();
        for &seller in &sellers {
            if !hits.contains(&seller) && self.visibility(seller) == Visibility::Full {
                hits.push(seller);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        hits.retain_mut(|i| {
            let Some(person) = self.person(*i) else {
                return true;
            };
            let face = self.face(&person.id);
            *i = face.unwrap_or(*i);
            seen.insert(person.id.clone())
        });
        sellers
    }
}
