//! Binding to a character and marks from their save.

use std::collections::BTreeSet;

use gpui_kit::SharedString;
use tracker_core::{Cycle, Layer, Marks, Result, SaveBinding, SaveData, Status, world::MapId};
use tracker_save::{BlockTable, Character, Flags};

use super::Tracker;
use crate::i18n::t;

/// Save data about markers: flag values and collected things without a flag.
#[derive(Default)]
pub struct Known {
    pub flags: Vec<(u32, bool)>,
    pub objects: BTreeSet<String>,
    pub cycle: Option<u32>,
    /// Where the character stood.
    pub player: Option<(Layer, [f64; 2])>,
    pub character: Option<Character>,
}

/// One character's save, as read.
pub struct SaveRead {
    pub flags: Flags,
    pub table: BlockTable,
    pub character: Option<Character>,
}

impl Tracker {
    /// Everything the save says about markers.
    pub fn known(&self, read: &SaveRead) -> Known {
        let SaveRead {
            flags,
            table,
            character,
        } = read;
        let gathered = flags.gathered().iter().map(|id| format!("gather:{id}"));
        Known {
            flags: self.known_flags(|flag| flags.get(table, flag)),
            objects: gathered
                .filter(|id| self.markers.position(id).is_some())
                .collect(),
            cycle: flags.cycle(),
            character: character.clone(),
            player: flags.place().and_then(|(map, pos)| {
                let origins = self.markers.origins();
                let (layer, [x, _, y]) = origins.place(MapId(map), pos.map(f64::from))?;
                (layer != Layer::Dlc || self.has_dlc()).then_some((layer, [x, y]))
            }),
        }
    }

    /// Flags of markers and events the save has data on.
    pub(super) fn known_flags(&self, get: impl Fn(u32) -> Option<bool>) -> Vec<(u32, bool)> {
        self.markers
            .flags()
            .into_iter()
            .filter_map(|flag| Some((flag, get(flag)?)))
            .collect()
    }

    /// How many markers the save will mark found, and how many flagged ones it has no data on.
    /// `profile`: whose manual marks to count; a new one has none yet.
    pub fn preview(&self, known: &Known, profile: Option<i64>) -> (usize, usize) {
        let own = profile.map(|id| self.marks_of(id)).unwrap_or_default();
        let marks = Marks {
            manual: own.manual,
            save_flags: known.flags.iter().copied().collect(),
            save_objects: known.objects.clone(),
            choices: own.choices,
        };
        let all = || self.markers.all().iter().map(|m| (m.flag, marks.status(m)));
        let found = all().filter(|(_, s)| *s == Status::Save(true));
        let no_data = all().filter(|(flag, s)| flag.is_some() && *s == Status::Unknown);
        (found.count(), no_data.count())
    }

    fn marks_of(&self, profile: i64) -> Marks {
        let read = || {
            let playthrough = self.store.current_playthrough(profile)?.id;
            self.store.marks(playthrough)
        };
        read().unwrap_or_default()
    }

    /// Binds a profile, not necessarily the open one, to a character and takes marks from the save.
    pub fn bind_profile(&mut self, id: i64, save: &SaveBinding, mut known: Known) {
        let data = SaveData {
            name: known.character.as_ref().map(|c| c.name.clone()),
            cycle: known.cycle,
            flags: std::mem::take(&mut known.flags),
            objects: std::mem::take(&mut known.objects),
        };
        self.attempt(|t| {
            let same = t.store.bind_save(id, save, &data)?;
            t.profiles = t.store.profiles()?;
            // The save will be read by itself when the profile is opened.
            if id != t.profile.id {
                return Ok(());
            }
            let saved = t.store.profile(id)?;
            (t.profile.save, t.profile.save_name) = (saved.save, saved.save_name);
            t.playthrough = t.store.current_playthrough(id)?;
            (t.save_error, t.stranger) = (None, None);
            t.bindings += 1;
            (known.flags, known.objects) = (data.flags, data.objects);
            if same {
                // An ordinary save read, with the cycle check.
                t.apply_save(known);
            } else {
                (t.player, t.character) = (known.player, known.character);
            }
            t.reload()
        });
    }

    /// The profile has no character again. Marks already taken from the save stay.
    pub fn unbind_profile(&mut self, id: i64) {
        self.attempt(|t| {
            t.store.unbind_save(id)?;
            t.profiles = t.store.profiles()?;
            if id == t.profile.id {
                (t.profile.save, t.profile.save_name) = (None, None);
                (t.player, t.character, t.save_error) = (None, None, None);
                t.stranger = None;
                t.bindings += 1;
                t.reload()?;
            }
            Ok(())
        });
    }

    /// Result of reading the bound save. On error the previous marks stay.
    pub fn update_from_save(&mut self, read: std::result::Result<SaveRead, SharedString>) {
        match read {
            Ok(read) => {
                self.save_error = None;
                let known = self.known(&read);
                self.apply_save(known);
            }
            Err(e) => self.save_error = Some(t!("save.not_updated", detail = e)),
        }
    }

    pub(super) fn apply_save(&mut self, known: Known) {
        if let Some(character) = &known.character {
            let name = character.name.clone();
            match &self.profile.save_name {
                Some(old) if *old != name => {
                    // Someone else's marks must not go in here,
                    // and the user decides whose they are.
                    (self.player, self.character) = (None, None);
                    self.stranger = Some(known);
                    return;
                }
                Some(_) => {}
                None => self.attempt(|t| {
                    t.store.set_save_name(t.profile.id, &name)?;
                    t.profile.save_name = Some(name);
                    Ok(())
                }),
            }
        }
        self.stranger = None;
        self.player = known.player;
        self.character = known.character;
        let ready = match (known.cycle, self.playthrough.cycle) {
            (Some(cycle), _) => self.check_cycle(cycle),
            (None, None) => true,
            // There was a number and now it's gone: we don't know whose marks these are, so keep
            // the old ones.
            (None, Some(_)) => {
                self.save_error = Some(t!("save.cycle_unknown"));
                false
            }
        };
        if ready {
            self.set_save_flags(known.flags);
            self.set_save_objects(&known.objects);
        }
    }

    pub fn stranger_text(&self) -> Option<SharedString> {
        let new = &self.stranger.as_ref()?.character.as_ref()?.name;
        let old = self.profile.save_name.as_ref()?;
        Some(t!("save.stranger", new = new, old = old))
    }

    /// Same character in the slot, just renamed.
    pub fn accept_stranger(&mut self) {
        let Some(known) = self.stranger.take() else {
            return;
        };
        self.profile.save_name = None;
        self.apply_save(known);
    }

    /// A new character in the slot: they get their own
    /// profile, the old one keeps its marks without a save.
    pub fn move_stranger_out(&mut self) {
        let (Some(save), Some(known)) = (self.profile.save.clone(), self.stranger.take()) else {
            return;
        };
        let old = self.profile.id;
        let name = known.character.as_ref().map(|c| c.name.clone());
        self.create_profile(&name.unwrap_or_default(), self.next_color());
        if self.profile.id != old {
            self.unbind_profile(old);
            self.bind_profile(self.profile.id, &save, known);
        }
    }

    /// `true`: the save's marks belong to the current playthrough.
    fn check_cycle(&mut self, cycle: u32) -> bool {
        if self.playthrough.cycle == Some(cycle) {
            return true;
        }
        let mut ready = false;
        self.attempt(|t| {
            if t.playthrough.cycle.is_some_and(|old| cycle > old) {
                t.advance(cycle)?;
            } else if t.store.see_cycle(t.profile.id, cycle)? == Cycle::Older {
                t.save_error = Some(t!("save.older_cycle", number = cycle.saturating_add(1)));
                return Ok(());
            } else {
                t.playthrough = t.store.current_playthrough(t.profile.id)?;
                t.revision += 1;
            }
            ready = true;
            Ok(())
        });
        ready
    }

    /// The old playthrough goes to the archive with everything found, and the next one starts.
    fn advance(&mut self, cycle: u32) -> Result<()> {
        let id = self.profile.id;
        let old = self.playthrough.shown();
        if self.store.see_cycle(id, cycle)? == Cycle::Advanced {
            self.store.set_view(id, &self.profile.view)?;
            self.load(id)?;
            self.notice = Some(t!(
                "save.new_cycle",
                number = self.playthrough.shown(),
                old = old
            ));
        }
        Ok(())
    }

    pub(super) fn set_save_flags(&mut self, mut flags: Vec<(u32, bool)>) {
        self.marks.keep_found(&self.markers, &mut flags);
        // The game saves often and little changes.
        flags.retain(|(flag, set)| self.marks.save_flags.get(flag) != Some(set));
        if !flags.is_empty() {
            self.attempt(|t| {
                t.store.update_save_flags(t.profile.id, &flags)?;
                t.reload()
            });
        }
    }

    fn set_save_objects(&mut self, objects: &BTreeSet<String>) {
        if !objects.is_subset(&self.marks.save_objects) {
            self.attempt(|t| {
                t.store.update_save_objects(t.profile.id, objects)?;
                t.reload()
            });
        }
    }
}
