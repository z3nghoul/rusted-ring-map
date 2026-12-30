//! Characters: where they stand, whether they're alive, what they sell and what was bought.
//!
//! The state comes from the save only, and quests read the same one by `id`. Only purchases can be
//! marked by hand.

use serde::{Deserialize, Serialize};

use crate::{EDITION_FLAG, Item, Marks, Names};

/// Condition on flags `from..=to`: "all set" (`all`) or "any set", and whether we expect that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cond {
    pub from: u32,
    pub to: u32,
    pub all: bool,
    pub want: bool,
}

impl Cond {
    pub fn flag(flag: u32, want: bool) -> Self {
        Self {
            from: flag,
            to: flag,
            all: true,
            want,
        }
    }

    /// Whether it definitely holds. An unread flag
    /// proves nothing, so such a condition hides nobody.
    fn holds(&self, marks: &Marks) -> bool {
        let flags = (self.from..=self.to).map(|f| marks.save_flags.get(&f).copied());
        // One unset flag decides "all", one set flag decides "any".
        let decides = !self.all;
        let mut known = true;
        for flag in flags {
            if flag == Some(decides) {
                return decides == self.want;
            }
            known &= flag.is_some();
        }
        known && decides != self.want
    }
}

/// One copy of a character on the maps: sets of conditions, any of which removes it.
pub type Copy = Vec<Vec<Cond>>;

/// A character's location: a marker with this field isn't a find.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Id in `MarkerData::characters`.
    pub person: String,
    /// Neighbouring map files list one spot several times, each with its own conditions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<Copy>,
}

impl Place {
    /// Scripts control every copy, so such a spot is
    /// more trustworthy than one that's "always" there.
    pub fn scripted(&self) -> bool {
        !self.hidden.is_empty() && self.hidden.iter().all(|copy| !copy.is_empty())
    }

    /// Did the save give us anything this spot depends on?
    pub fn known(&self, marks: &Marks) -> bool {
        let mut conds = self.hidden.iter().flatten().flatten();
        conds.any(|c| (c.from..=c.to).any(|f| marks.save_flags.contains_key(&f)))
    }

    pub fn present(&self, marks: &Marks) -> bool {
        let shown = |copy: &Copy| !copy.iter().any(|all| all.iter().all(|c| c.holds(marks)));
        self.hidden.is_empty() || self.hidden.iter().any(shown)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Character {
    /// Stable: `person:<flag block>`, or `person:n<NpcName>` without a block.
    pub id: String,
    pub name: Names,
    /// Start of a block of 20 state flags; quest steps begin at `+5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<u32>,
    /// Death flag, only where a script confirms it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostile: Option<u32>,
    /// Bell bearing: handing it in moves the goods to the Twin Maiden Husks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bell: Option<Bell>,
    /// Bell bearings are handed to this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takes_bells: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shop: Vec<Goods>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bell {
    pub name: Names,
    /// The "bearing handed in" flag.
    pub given: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Goods {
    /// A removable Ash of War comes with the same purchase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ash: Option<Item>,
    /// `count` is how many one purchase gives.
    pub item: Item,
    /// Item category from `categories.toml`.
    pub category: String,
    pub price: u32,
    /// Currency; empty means runes.
    #[serde(default, skip_serializing_if = "Names::is_empty")]
    pub currency: Names,
    /// Limited stock only: the first flag of the purchase counter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock: Option<u32>,
    #[serde(default)]
    pub quantity: u32,
    /// Until this flag is set the shop doesn't carry the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<u32>,
    /// What to do to unlock it. `None` with a `release` means: continue the seller's quest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<After>,
}

/// What makes an item appear in the shop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum After {
    /// Id of a boss marker.
    Boss(String),
    /// Something to hand in: bell bearing, scroll, prayerbook.
    Give(Item),
    /// Free text.
    Note(Names),
}

impl Goods {
    /// Only exists with the Tarnished Edition.
    pub fn is_edition(&self) -> bool {
        self.release == Some(EDITION_FLAG)
    }

    /// The player will never have this: no edition, and it isn't bought.
    pub fn is_absent(&self, marks: &Marks) -> bool {
        self.is_edition()
            && marks.lacks_edition()
            && !matches!(self.bought(marks), Some(Bought::All | Bought::Part))
    }

    /// Counter flags: as many bits as `quantity` needs.
    pub fn stock_flags(&self) -> std::ops::Range<u32> {
        match self.stock {
            Some(flag) => flag..flag + (u32::BITS - self.quantity.leading_zeros()),
            None => 0..0,
        }
    }

    /// Key of the manual "bought" mark.
    pub fn choice(&self) -> Option<String> {
        self.stock.map(|flag| format!("buy:{flag}"))
    }

    /// `None`: the save doesn't say and the user hasn't marked it.
    pub fn bought(&self, marks: &Marks) -> Option<Bought> {
        let key = self.choice()?;
        if let Some(&manual) = marks.choices.get(&key) {
            return Some(if manual == 1 { Bought::All } else { Bought::No });
        }
        let mut count = 0;
        for flag in self.stock_flags() {
            // Most significant bit first, like numbers in the game scripts.
            count = count << 1 | u32::from(*marks.save_flags.get(&flag)?);
        }
        Some(match count {
            0 => Bought::No,
            n if n == self.quantity => Bought::All,
            // shortcut: bit order not verified against a save, so no number is reported.
            _ => Bought::Part,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bought {
    No,
    Part,
    All,
}

/// Character state, from the save only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Alive,
    Dead,
    Hostile,
}

impl Character {
    /// `None`: no data.
    pub fn state(&self, marks: &Marks) -> Option<State> {
        let flag = |f: Option<u32>| f.and_then(|f| marks.save_flags.get(&f).copied());
        match (flag(self.dead), flag(self.hostile)) {
            (Some(true), _) => Some(State::Dead),
            (_, Some(true)) => Some(State::Hostile),
            // Without a confirmed death flag we can't claim "alive".
            (Some(false), _) => Some(State::Alive),
            _ => None,
        }
    }

    /// Dead: nothing more can be bought from them.
    pub fn lost(&self, marks: &Marks) -> bool {
        self.state(marks) == Some(State::Dead)
    }

    pub fn bell_given(&self, marks: &Marks) -> bool {
        self.bell
            .as_ref()
            .is_some_and(|b| marks.save_flags.get(&b.given) == Some(&true))
    }

    /// Every flag worth asking the save about.
    pub fn flags(&self) -> impl Iterator<Item = u32> {
        let own = [self.dead, self.hostile, self.bell.as_ref().map(|b| b.given)];
        let goods = self
            .shop
            .iter()
            .flat_map(|g| g.stock_flags().chain(g.release));
        own.into_iter().flatten().chain(goods)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(set: &[u32], clear: &[u32]) -> Marks {
        let mut marks = Marks::default();
        marks.save_flags.extend(set.iter().map(|&f| (f, true)));
        marks.save_flags.extend(clear.iter().map(|&f| (f, false)));
        marks
    }

    #[test]
    fn state_comes_from_the_save_only() {
        let c = Character {
            id: "person:4720".into(),
            dead: Some(4723),
            hostile: Some(4721),
            ..Default::default()
        };
        let see = |m: &Marks| c.state(m);
        assert_eq!(see(&Marks::default()), None);
        assert_eq!(see(&marks(&[], &[4721, 4723])), Some(State::Alive));
        assert_eq!(see(&marks(&[4721], &[4723])), Some(State::Hostile));
        assert_eq!(
            see(&marks(&[4721, 4723], &[])),
            Some(State::Dead),
            "dead wins"
        );
        // Absolution clears the flag, so the next save read says "alive" again.
        assert_eq!(see(&marks(&[], &[4721, 4723])), Some(State::Alive));

        let unconfirmed = Character {
            hostile: Some(3901),
            ..Default::default()
        };
        assert_eq!(unconfirmed.state(&marks(&[], &[3901])), None);
    }

    #[test]
    fn purchases_count_from_flag_bits() {
        let goods = |quantity| Goods {
            stock: Some(100),
            quantity,
            ..Default::default()
        };
        assert_eq!(goods(1).stock_flags(), 100..101);
        assert_eq!(goods(5).stock_flags(), 100..103);
        let see = |q, set: &[u32]| {
            let clear: Vec<u32> = (100..104).filter(|f| !set.contains(f)).collect();
            goods(q).bought(&marks(set, &clear))
        };
        assert_eq!(see(1, &[100]), Some(Bought::All));
        assert_eq!(see(3, &[]), Some(Bought::No));
        assert_eq!(see(3, &[101]), Some(Bought::Part));
        assert_eq!(see(3, &[100, 101]), Some(Bought::All));
        assert_eq!(see(5, &[100, 102]), Some(Bought::All));
        assert_eq!(goods(3).bought(&Marks::default()), None);
        let mut manual = Marks::default();
        manual.choices.insert("buy:100".into(), 1);
        assert_eq!(goods(3).bought(&manual), Some(Bought::All));
    }

    #[test]
    fn place_depends_on_flags() {
        let place = Place {
            person: "p".into(),
            hidden: vec![
                vec![vec![Cond::flag(10, false)]],
                vec![vec![Cond::flag(20, true)]],
            ],
        };
        assert!(
            place.present(&Marks::default()),
            "without save data everyone is in place"
        );
        assert!(!place.present(&marks(&[20], &[10])));
        assert!(place.present(&marks(&[10, 20], &[])));
        assert!(Place::default().present(&Marks::default()));
    }
}
