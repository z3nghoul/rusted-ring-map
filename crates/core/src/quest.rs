//! Step-by-step quests: what's done, what's next, what was missed and why.
//!
//! The data is in `reference/quests.toml`, which also
//! describes the fields. Character state comes from `people`.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use crate::{MarkerSet, Marks, Names, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Talk,
    Bring,
    Take,
    Kill,
    Go,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    #[serde(rename = "do")]
    pub action: Action,
    /// Id of the marker where this is done.
    pub at: String,
    /// Item in English, as in `Marker::items`.
    #[serde(default)]
    pub item: Option<String>,
    /// Id of the marker holding what has to be brought.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub what: Names,
    #[serde(default)]
    pub done: Vec<u32>,
    #[serde(default)]
    pub done_all: Vec<u32>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub needs: Option<String>,
    #[serde(default)]
    pub hostile_ok: bool,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub ends: bool,
    #[serde(default)]
    pub fork: Option<String>,
    #[serde(default)]
    pub until: Option<String>,
    /// Flags that keep the step possible even after `until`.
    #[serde(default)]
    pub unless: Vec<u32>,
    #[serde(default)]
    pub hint: Names,
}

impl Step {
    /// Key of the manual mark.
    pub fn choice(&self) -> String {
        format!("quest:{}", self.id)
    }

    /// Done on its own evidence, without inferring from other steps.
    fn done(&self, marks: &Marks) -> bool {
        if let Some(&manual) = marks.choices.get(&self.choice()) {
            return manual == 1;
        }
        let set = |flag: &u32| marks.save_flags.get(flag) == Some(&true);
        self.done.iter().any(set) || !self.done_all.is_empty() && self.done_all.iter().all(set)
    }

    /// The event that closes the step, if it still can.
    pub fn deadline(&self, marks: &Marks) -> Option<&String> {
        let set = |flag| marks.save_flags.get(flag) == Some(&true);
        self.until.as_ref().filter(|_| !self.unless.iter().any(set))
    }

    /// All steps that must come earlier.
    fn earlier(&self) -> impl Iterator<Item = &String> {
        self.requires.iter().chain(&self.after)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Event {
    /// Happened if any of them is set.
    pub flags: Vec<u32>,
    #[serde(flatten)]
    pub text: Names,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quest {
    pub id: String,
    /// Whose quest it is: an id in `MarkerData::characters`.
    pub person: String,
    /// Part of the DLC: without it the quest is absent, and that's not an error.
    #[serde(default)]
    pub dlc: bool,
    /// Step ids; one step may belong to several quests.
    pub steps: Vec<String>,
}

/// Who can be made to forgive the player, and where.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forgive {
    pub at: String,
    pub people: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quests {
    #[serde(default)]
    pub forgive: Forgive,
    #[serde(default, rename = "event")]
    pub events: HashMap<String, Event>,
    #[serde(default, rename = "quest")]
    pub all: Vec<Quest>,
    #[serde(default, rename = "step")]
    steps: Vec<Step>,
}

/// Why a step can no longer be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lost {
    /// The `until` event happened.
    Event(String),
    /// A needed character died.
    Dead(String),
    /// An optional step, and the next one is already done.
    Skipped,
    /// One of the earlier steps was missed.
    Before,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Done,
    Current,
    /// A needed character is hostile.
    Paused(String),
    Later,
    Lost(Lost),
    /// A different path was chosen.
    Closed,
}

/// The quest as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    NotStarted,
    Running,
    /// Only hostility blocks further progress.
    Paused,
    Finished,
    /// A required step was missed: the end can't be reached.
    Broken,
}

impl Progress {
    /// An open step: it was reached and can still be done.
    pub fn open(&self) -> bool {
        matches!(self, Self::Current | Self::Paused(_))
    }
}

impl Quests {
    pub fn builtin() -> Self {
        toml::from_str(include_str!("../../../reference/quests.toml"))
            .unwrap_or_else(|e| panic!("quests.toml: {}", e.message()))
    }

    pub fn step(&self, id: &str) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    pub fn steps_of<'a>(&'a self, quest: &'a Quest) -> impl Iterator<Item = &'a Step> {
        quest.steps.iter().filter_map(|id| self.step(id))
    }

    pub fn forgivable(&self, person: &str) -> bool {
        self.forgive.people.iter().any(|p| p == person)
    }

    /// Every flag worth asking the save about.
    pub(crate) fn flags(&self) -> impl Iterator<Item = u32> {
        let steps = self.all.iter().flat_map(|q| self.steps_of(q));
        steps.flat_map(|s| {
            let until = s.until.as_ref().and_then(|e| self.events.get(e));
            let until = until.into_iter().flat_map(|e| &e.flags);
            let own = s.done.iter().chain(&s.done_all).chain(&s.unless);
            own.chain(until).copied()
        })
    }

    /// State of the quest's steps, in `Quest::steps` order.
    pub fn progress(&self, quest: &Quest, markers: &MarkerSet, marks: &Marks) -> Vec<Progress> {
        let steps: Vec<&Step> = self.steps_of(quest).collect();
        let place = |id: &String| steps.iter().position(|s| s.id == *id);
        let mut done: Vec<bool> = steps.iter().map(|s| s.done(marks)).collect();
        // Steps are in order, so one backwards pass is enough.
        for i in (0..steps.len()).rev() {
            if !done[i] {
                continue;
            }
            for before in steps[i].requires.iter().filter_map(place) {
                // A manual "not done" beats the inference.
                done[before] |= !marks.choices.contains_key(&steps[before].choice());
            }
        }
        let ended = steps.iter().zip(&done).any(|(s, d)| s.ends && *d);
        let chosen: HashSet<&String> = steps
            .iter()
            .zip(&done)
            .filter(|(_, d)| **d)
            .filter_map(|(s, _)| s.fork.as_ref())
            .collect();
        let state = |person: &String| markers.character(person)?.state(marks);

        let mut result: Vec<Progress> = Vec::with_capacity(steps.len());
        for (i, step) in steps.iter().enumerate() {
            let of = |id: &String| place(id).map(|p| (&result[p], steps[p].optional));
            let happened = step.deadline(marks).filter(|event| {
                let flags = self.events.get(*event).map(|e| &e.flags);
                let set = |flag| marks.save_flags.get(flag) == Some(&true);
                flags.into_iter().flatten().any(set)
            });
            let needed = || step.needs.clone().unwrap_or_default();
            let state = step.needs.as_ref().and_then(state);
            let lost = |id: &String| matches!(of(id), Some((Progress::Lost(_), false)));
            let closed = |id: &String| matches!(of(id), Some((Progress::Closed, _)));
            // A step can't be done without its `requires`, even if that one was optional.
            let gone = |id: &String| matches!(of(id), Some((Progress::Lost(_), _)));
            let passed = |id: &String| {
                of(id).is_none_or(|(p, _)| {
                    matches!(p, Progress::Done | Progress::Lost(_) | Progress::Closed)
                })
            };
            // A skippable step holds nobody up: both show at once.
            let skippable = |id: &String| matches!(of(id), Some((_, true)));
            let ready = step.requires.iter().all(passed)
                && step.after.iter().all(|id| skippable(id) || passed(id));
            let overtaken = || {
                let later = steps.iter().zip(&done).skip(i + 1);
                later
                    .filter(|(_, d)| **d)
                    .any(|(s, _)| s.after.contains(&step.id))
            };
            result.push(if done[i] {
                Progress::Done
            } else if ended
                || step.fork.as_ref().is_some_and(|f| chosen.contains(f))
                || step.requires.iter().any(closed)
            {
                Progress::Closed
            } else if step.requires.iter().any(gone) || step.after.iter().any(lost) {
                Progress::Lost(Lost::Before)
            } else if let Some(event) = happened {
                Progress::Lost(Lost::Event(event.clone()))
            } else if state == Some(State::Dead) {
                Progress::Lost(Lost::Dead(needed()))
            } else if step.optional && overtaken() {
                Progress::Lost(Lost::Skipped)
            } else if !ready {
                Progress::Later
            } else if state == Some(State::Hostile) && !step.hostile_ok {
                Progress::Paused(needed())
            } else {
                Progress::Current
            });
        }
        result
    }

    pub fn outcome(&self, quest: &Quest, progress: &[Progress]) -> Outcome {
        let needed = || {
            let steps = self.steps_of(quest).zip(progress);
            steps.filter(|(s, _)| !s.optional).map(|(_, p)| p)
        };
        let mut open = needed().filter(|p| p.open()).peekable();
        if needed().any(|p| matches!(p, Progress::Lost(_))) {
            Outcome::Broken
        } else if open.peek().is_none() {
            Outcome::Finished
        } else if open.all(|p| matches!(p, Progress::Paused(_))) {
            Outcome::Paused
        } else if !progress.contains(&Progress::Done) {
            Outcome::NotStarted
        } else {
            Outcome::Running
        }
    }

    /// Steps right after this one that are still worth going to; at a fork, every branch.
    /// Missed steps and steps at the same place are passed through.
    pub fn next<'a>(&'a self, quest: &'a Quest, progress: &[Progress], id: &str) -> Vec<&'a Step> {
        let steps: Vec<&Step> = self.steps_of(quest).collect();
        let Some(from) = steps.iter().position(|s| s.id == id) else {
            return vec![];
        };
        // Everything that comes after: earlier steps are always earlier in the list.
        let mut later = HashSet::from([id]);
        let mut direct = vec![];
        for (i, step) in steps.iter().enumerate().skip(from + 1) {
            let before = || step.earlier().filter(|b| later.contains(b.as_str()));
            if before().next().is_some() {
                if before().all(|b| b == id) {
                    direct.push(i);
                }
                later.insert(&step.id);
            }
        }
        let mut next: Vec<&Step> = vec![];
        for i in direct {
            let found = match &progress[i] {
                Progress::Closed => vec![],
                Progress::Lost(_) => self.next(quest, progress, &steps[i].id),
                _ if steps[i].at == steps[from].at => self.next(quest, progress, &steps[i].id),
                _ => vec![steps[i]],
            };
            for step in found {
                if step.at != steps[from].at && !next.iter().any(|s| s.id == step.id) {
                    next.push(step);
                }
            }
        }
        next
    }

    /// Errors in the data itself: dead ends, cycles, dangling links.
    fn check(&self) -> Vec<String> {
        let mut problems = vec![];
        let mut ids = HashSet::new();
        for step in &self.steps {
            let mut bad = |what: &str| problems.push(format!("{}: {what}", step.id));
            if !ids.insert(&step.id) {
                bad("duplicate id");
            }
            let has = |lang: &str| step.what.contains_key(lang);
            if step.action == Action::Go && !(has("ru") && has("en")) {
                bad("needs `what`");
            }
            if matches!(step.action, Action::Take | Action::Bring) != step.item.is_some()
                || (step.action == Action::Bring) != step.from.is_some()
            {
                bad("item and from don't fit the action");
            }
            if (step.done.iter().chain(&step.done_all).chain(&step.unless)).any(|f| *f == 0) {
                bad("flag 0");
            }
            let event = |e: &String| !self.events.contains_key(e);
            if step.until.as_ref().is_some_and(event) {
                bad("unknown event");
            }
            if !self.all.iter().any(|q| q.steps.contains(&step.id)) {
                bad("not part of any quest");
            }
        }
        for quest in &self.all {
            let mut seen: HashSet<&String> = HashSet::new();
            for (n, id) in quest.steps.iter().enumerate() {
                let mut bad = |what: String| problems.push(format!("{}, {id}: {what}", quest.id));
                let Some(step) = self.step(id) else {
                    bad("unknown step".into());
                    continue;
                };
                // Earlier steps come first in the list, so
                // there's no cycle and every step is reachable.
                for before in &step.requires {
                    if !seen.contains(before) {
                        bad(format!("{before} isn't earlier than this step"));
                    }
                }
                // The step is shared: an ordering from another quest may not apply here.
                let late = |b: &&String| quest.steps.contains(b) && !seen.contains(*b);
                if let Some(before) = step.after.iter().find(late) {
                    bad(format!("{before} isn't earlier than this step"));
                }
                let next = |s: &Step| s.earlier().any(|b| b == id);
                let last = n + 1 == quest.steps.len();
                if !last && !step.optional && !step.ends && !self.steps_of(quest).any(next) {
                    bad("nothing comes after it".into());
                }
                if !seen.insert(id) {
                    bad("duplicate step".into());
                }
            }
        }
        problems
    }

    /// Keeps the quests whose markers all exist. Returns what was missing.
    pub(crate) fn bind(&mut self, markers: &MarkerSet) -> Vec<String> {
        let mut problems = self.check();
        let steps = std::mem::take(&mut self.steps);
        self.all.retain(|quest| {
            if quest.dlc && !markers.has_dlc() {
                return false;
            }
            let own = |id: &String| steps.iter().find(|s| s.id == *id);
            let own: Vec<&Step> = quest.steps.iter().filter_map(own).collect();
            let links = own.iter().flat_map(|s| s.from.iter().chain([&s.at]));
            let mut missing: Vec<&String> = links
                .clone()
                .filter(|id| markers.get(id).is_none())
                .collect();
            // Not one marker: data built without the DLC, or test data, not an error.
            if missing.len() == links.count() {
                return false;
            }
            let people = own.iter().filter_map(|s| s.needs.as_ref());
            let people = people.chain([&quest.person]);
            missing.extend(people.filter(|id| markers.character(id).is_none()));
            let items = own
                .iter()
                .filter_map(|s| s.item.as_ref().map(|item| (s, item)));
            for (step, item) in items {
                let at = markers.get(step.from.as_ref().unwrap_or(&step.at));
                let is = |i: &crate::Item| i.name.get("en") == Some(item);
                if at.is_some_and(|m| !m.items.iter().any(is)) {
                    missing.push(item);
                }
            }
            problems.extend(missing.iter().map(|id| format!("{}: {id}", quest.id)));
            missing.is_empty()
        });
        self.steps = steps;
        if !self.all.is_empty() && markers.get(&self.forgive.at).is_none() {
            problems.push(self.forgive.at.clone());
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Character, Item, Layer, Marker, MarkerData, marker::test_marker};

    const RANNI: &str = "person:n110600";
    const BLAIDD: &str = "person:3600";
    const MILLICENT: &str = "person:4180";
    const ANSBACH: &str = "person:4400";

    /// Markers and characters named in the quest file.
    fn world() -> MarkerSet {
        let quests = Quests::builtin();
        let mut data = MarkerData::default();
        for step in &quests.steps {
            for id in step.from.iter().chain([&step.at]) {
                let at = data.markers.iter().position(|m| m.id == *id);
                let at = at.unwrap_or_else(|| {
                    data.markers.push(test_marker(id, id, id, None));
                    data.markers.len() - 1
                });
                if step.from.as_ref().unwrap_or(&step.at) == id
                    && let Some(item) = &step.item
                {
                    data.markers[at].items.push(Item {
                        name: [("en".into(), item.clone())].into(),
                        ..Default::default()
                    });
                }
            }
        }
        let at = &quests.forgive.at;
        data.markers.push(test_marker(at, at, at, None));
        // The DLC is present: at least one marker is on its map.
        data.markers.push(Marker {
            layer: Layer::Dlc,
            ..test_marker("dlc", "", "", None)
        });
        let needs = quests.steps.iter().filter_map(|s| s.needs.clone());
        let mut people: Vec<String> = needs
            .chain(quests.all.iter().map(|q| q.person.clone()))
            .collect();
        people.sort();
        people.dedup();
        data.characters = people
            .into_iter()
            .map(|id| {
                let block = id.trim_start_matches("person:").parse().unwrap_or(3740);
                Character {
                    dead: Some(block + 3),
                    hostile: Some(block + 1),
                    id,
                    ..Default::default()
                }
            })
            .collect();
        MarkerSet::from_data(data).unwrap()
    }

    /// A save that was read: the listed flags are set, the rest are clear.
    fn save(set: &MarkerSet, raised: &[u32]) -> Marks {
        let mut marks = Marks::default();
        marks
            .save_flags
            .extend(set.flags().into_iter().map(|f| (f, false)));
        marks.save_flags.extend(raised.iter().map(|&f| (f, true)));
        marks
    }

    fn see(set: &MarkerSet, quest: &str, marks: &Marks) -> HashMap<String, Progress> {
        let quests = set.quests();
        let quest = quests.all.iter().find(|q| q.id == quest).unwrap();
        let progress = quests.progress(quest, set, marks);
        quest.steps.iter().cloned().zip(progress).collect()
    }

    fn open(progress: &HashMap<String, Progress>) -> Vec<&str> {
        let mut open: Vec<&str> = progress
            .iter()
            .filter(|(_, p)| p.open())
            .map(|(id, _)| id.as_str())
            .collect();
        open.sort();
        open
    }

    fn flag(set: &MarkerSet, step: &str) -> Vec<u32> {
        let step = set.quests().step(step).unwrap();
        step.done
            .first()
            .map_or(step.done_all.clone(), |&f| vec![f])
    }

    #[test]
    fn builtin_file_is_sound() {
        let set = world();
        assert_eq!(set.quest_problems(), [] as [String; 0]);
        assert_eq!(set.quests().all.len(), Quests::builtin().all.len());
        for step in &set.quests().steps {
            for lang in ["ru", "en"] {
                let empty = step.hint.get(lang).is_some_and(|h| h.is_empty());
                assert!(!empty && step.hint.len() != 1, "{}: {lang}", step.id);
            }
            let auto = !step.done.is_empty() || !step.done_all.is_empty();
            assert!(auto, "{}: no flag", step.id);
        }
        for event in set.quests().events.values() {
            assert!(event.text.contains_key("ru") && event.text.contains_key("en"));
        }
    }

    /// Links against real markers. Those aren't in git, so without `data` there's nothing to check.
    #[test]
    fn links_lead_to_real_markers() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/markers.json");
        let path = std::path::Path::new(path);
        if !path.is_file() {
            return;
        }
        let data = crate::MarkerData::read(path.parent().unwrap(), "ru").unwrap();
        let set = MarkerSet::from_data(data).unwrap();
        assert_eq!(set.quest_problems(), [] as [String; 0]);
        for marker in set.all() {
            for link in &marker.links {
                assert!(set.get(link).is_some(), "{} -> {link}", marker.id);
            }
            let hinted = ["puzzle", "gesture"].contains(&marker.category.as_str());
            let both = ["ru", "en"].iter().all(|l| marker.note.contains_key(*l));
            assert!(!hinted || both, "{}: no hint", marker.id);
        }
    }

    #[test]
    fn broken_data_is_reported() {
        let parse = |text: &str| toml::from_str::<Quests>(text).unwrap().check();
        let quest = |steps: &str| format!("[[quest]]\nid='q'\nperson='p'\nsteps={steps}\n");
        let step =
            |id: &str, more: &str| format!("[[step]]\nid='{id}'\ndo='talk'\nat='m'\n{more}\n");
        let good = quest("['a','b']") + &step("a", "") + &step("b", "requires=['a']");
        assert_eq!(parse(&good), [] as [String; 0]);
        let bad = [
            // cycle
            quest("['a','b']") + &step("a", "requires=['b']") + &step("b", "requires=['a']"),
            // dead end
            quest("['a','b']") + &step("a", "") + &step("b", ""),
            // missing step, missing event, orphan step, duplicate
            quest("['a','b']") + &step("a", ""),
            quest("['a']") + &step("a", "until='x'"),
            quest("['a']") + &step("a", "") + &step("b", ""),
            quest("['a']") + &step("a", "") + &step("a", ""),
            // bring without an item
            quest("['a']") + &step("a", "").replace("talk", "bring"),
        ];
        for text in bad {
            assert!(!parse(&text).is_empty(), "{text}");
        }
    }

    #[test]
    fn missing_markers_hide_the_quest_only() {
        let none = MarkerSet::default().with_quests(Quests::builtin());
        assert!(none.quests().all.is_empty());
        assert!(
            none.quest_problems().is_empty(),
            "data without markers isn't an error"
        );

        let markers: Vec<_> = world().all().to_vec();
        let characters = world().characters().to_vec();
        let markers = markers.into_iter().filter(|m| m.id != "boss:1042550800");
        let data = MarkerData {
            markers: markers.collect(),
            characters,
            ..Default::default()
        };
        let set = MarkerSet::from_data(data).unwrap();
        assert_eq!(set.quests().all.len(), Quests::builtin().all.len() - 1);
        assert_eq!(set.quest_problems(), ["millicent: boss:1042550800"]);
    }

    #[test]
    fn without_the_expansion_its_quests_are_left_out_silently() {
        // Leda's quest starts in the base game: this marker exists without the DLC too.
        const LEDA: &str = "npc:m12_05_00_00:c0000_9011";
        let quests = Quests::builtin();
        let base = quests.all.iter().filter(|q| !q.dlc).count();
        let steps = quests.all.iter().filter(|q| !q.dlc);
        let steps = steps.flat_map(|q| quests.steps_of(q));
        let mut kept: HashSet<&String> = steps.flat_map(|s| s.from.iter().chain([&s.at])).collect();
        kept.insert(&quests.forgive.at);
        let world = world();
        let markers = world.all().iter();
        let markers = markers.filter(|m| m.id == LEDA || kept.contains(&m.id));
        let data = MarkerData {
            markers: markers.cloned().collect(),
            characters: world.characters().to_vec(),
            ..Default::default()
        };
        assert!(data.markers.iter().any(|m| m.id == LEDA));
        let set = MarkerSet::from_data(data).unwrap();
        assert_eq!(set.quest_problems(), [] as [String; 0]);
        assert_eq!(set.quests().all.len(), base);
    }

    /// Walk each quest, always doing the first open step: every path reaches the end.
    #[test]
    fn every_quest_can_be_walked_to_the_end() {
        let set = world();
        for quest in &set.quests().all {
            for prefer_last in [false, true] {
                let mut raised = vec![];
                loop {
                    let marks = save(&set, &raised);
                    let progress = set.quests().progress(quest, &set, &marks);
                    let mut open = (0..progress.len()).filter(|&i| progress[i].open());
                    let next = if prefer_last {
                        open.next_back()
                    } else {
                        open.next()
                    };
                    let Some(i) = next else {
                        let stuck = progress.iter().filter(|p| **p == Progress::Later).count();
                        assert_eq!(stuck, 0, "{}: {progress:?}", quest.id);
                        break;
                    };
                    raised.extend(flag(&set, &quest.steps[i]));
                    assert!(raised.len() < 100, "{}: goes in circles", quest.id);
                }
            }
        }
    }

    #[test]
    fn a_later_step_proves_the_earlier_ones() {
        let set = world();
        let p = see(&set, "ranni", &save(&set, &[12019280]));
        for id in [
            "ranni.serve",
            "ranni.iji",
            "ranni.radahn",
            "ranni.offer",
            "ranni.secret",
        ] {
            assert_eq!(p[id], Progress::Done, "{id}");
        }
        assert_eq!(open(&p), ["ranni.astel", "ranni.ring"]);
        // Radahn killed earlier says nothing about the conversations.
        let p = see(&set, "ranni", &save(&set, &[9130]));
        assert_eq!(p["ranni.radahn"], Progress::Done);
        assert_eq!(open(&p), ["ranni.blade", "ranni.renna", "ranni.serve"]);
    }

    #[test]
    fn a_fork_closes_the_other_way() {
        let set = world();
        let before = [15009206, 15000398];
        let p = see(&set, "millicent", &save(&set, &before));
        assert_eq!(open(&p), ["millicent.attack", "millicent.help"]);
        let p = see(&set, "millicent", &save(&set, &[15009206, 15000398, 7610]));
        assert_eq!(p["millicent.attack"], Progress::Closed);
        assert_eq!(open(&p), ["millicent.farewell"]);
        let p = see(&set, "millicent", &save(&set, &[15009206, 15000398, 7611]));
        for id in ["help", "farewell", "gift", "malenia", "flower"] {
            assert_eq!(p[&format!("millicent.{id}")], Progress::Closed, "{id}");
        }

        // Ansbach's signs can be skipped, the red one ends the quest.
        let p = see(
            &set,
            "ansbach",
            &save(&set, &[21019305, 21019310, 21019314]),
        );
        assert_eq!(p["ansbach.red"], Progress::Current);
        let p = see(&set, "ansbach", &save(&set, &[21019314, 7625, 4928]));
        assert_eq!(
            p["ansbach.gold"],
            Progress::Lost(Lost::Event("battle".into()))
        );
        assert!(p["ansbach.consort"].open());
        let p = see(&set, "ansbach", &save(&set, &[21019314, 7621]));
        assert_eq!(p["ansbach.battle"], Progress::Closed);
    }

    #[test]
    fn death_loses_steps_unless_it_is_the_quest() {
        let set = world();
        let dead = |person: &str| Progress::Lost(Lost::Dead(person.into()));
        let p = see(&set, "millicent", &save(&set, &[1050389255, 4183]));
        assert_eq!(
            p["millicent.cure"],
            Progress::Done,
            "what's done stays done"
        );
        assert_eq!(p["millicent.church"], dead(MILLICENT));
        assert_eq!(p["millicent.shack"], Progress::Lost(Lost::Before));
        assert!(
            open(&p).iter().all(|id| *id == "millicent.prosthesis"),
            "{p:?}"
        );

        // Ranni's quest can be finished without Blaidd.
        let p = see(&set, "ranni", &save(&set, &[1034509410, 3603]));
        assert_eq!(p["ranni.blaidd"], dead(BLAIDD));
        assert!(p["ranni.iji"].open());
        let p = see(&set, "ranni", &save(&set, &[1034509358, 1034509306, 3603]));
        assert!(p["ranni.return"].open());
        let p = see(&set, "blaidd", &save(&set, &[1034509410, 3603]));
        assert_eq!(p["blaidd.end"], Progress::Lost(Lost::Dead(BLAIDD.into())));

        // And at the end Blaidd's death is the step.
        let ready = [114, 9108, 3617, 3601];
        assert!(see(&set, "blaidd", &save(&set, &ready))["blaidd.end"].open());
        let p = see(&set, "blaidd", &save(&set, &[114, 9108, 3617, 3603]));
        assert_eq!(p["blaidd.end"], Progress::Done);
        let p = see(&set, "ansbach", &save(&set, &[4403]));
        assert_eq!(p["ansbach.cross"], dead(ANSBACH));
    }

    #[test]
    fn hostility_pauses_and_forgiveness_resumes() {
        let set = world();
        let p = see(&set, "ranni", &save(&set, &[3741]));
        assert_eq!(p["ranni.serve"], Progress::Paused(RANNI.into()));
        assert!(p["ranni.renna"].open());
        assert!(set.quests().forgivable(RANNI));
        assert_eq!(
            see(&set, "ranni", &save(&set, &[]))["ranni.serve"],
            Progress::Current
        );
    }

    #[test]
    fn deadlines_lose_steps() {
        let set = world();
        let lost = |event: &str| Progress::Lost(Lost::Event(event.into()));
        let p = see(&set, "blaidd", &save(&set, &[9130, 9412]));
        assert_eq!(p["blaidd.mistwood"], lost("served"));
        assert_eq!(p["blaidd.reward"], Progress::Lost(Lost::Before));
        assert_eq!(p["blaidd.redmane"], lost("radahn"));
        assert!(p["ranni.serve"].open(), "this doesn't end the quest");
        // Fighting in Enir-Ilim before the talks in the Storehouse ruins everything that's left.
        let p = see(&set, "ansbach", &save(&set, &[4928]));
        assert_eq!(p["ansbach.keep"], lost("battle"));
        assert_eq!(p["ansbach.battle"], Progress::Lost(Lost::Before));
        // The letter is missed but the main path is open.
        let p = see(&set, "ansbach", &save(&set, &[21019310, 21019320]));
        assert_eq!(p["ansbach.freyja"], lost("gratitude"));
        assert_eq!(p["ansbach.letter"], Progress::Lost(Lost::Before));
        assert!(p["ansbach.thanks"].open());
    }

    /// Checked in the game: Moore gives the syrup after the charm breaks too.
    #[test]
    fn the_broken_charm_does_not_lose_the_syrup() {
        let set = world();
        let lost = |event: &str| Progress::Lost(Lost::Event(event.into()));
        // Moore has his answer, Thiollier told about his doubts: both still stand there.
        let charm = [4927, 2045429264, 2048439225, 2049399728];
        let p = see(&set, "florissax", &save(&set, &charm));
        assert!(p["moore.syrup"].open());
        for id in ["thiollier.syrup", "florissax.potion"] {
            assert_eq!(p[id], Progress::Later, "{id}");
        }
        let p = see(&set, "moore", &save(&set, &charm));
        assert!(p["moore.syrup"].open() && p["moore.book"].open());
        // Once either of them leaves it's over.
        for gone in [4901, 2048439205] {
            let p = see(&set, "florissax", &save(&set, &[4927, gone]));
            assert_eq!(p["moore.syrup"], lost("syrup"));
            assert_eq!(p["florissax.potion"], Progress::Lost(Lost::Before));
        }
    }

    #[test]
    fn a_contract_in_hand_outlives_its_deadline() {
        let set = world();
        let over = [16009208, 9122, 16009246];
        let p = see(&set, "manor", &save(&set, &over));
        assert_eq!(
            p["manor.istvan"],
            Progress::Lost(Lost::Event("farewell".into()))
        );
        let p = see(&set, "manor", &save(&set, &[&over[..], &[400073]].concat()));
        assert!(p["manor.istvan"].open());
        let step = set.quests().step("manor.istvan").unwrap();
        assert!(step.deadline(&save(&set, &[])).is_some());
        assert!(step.deadline(&save(&set, &[400073])).is_none());
    }

    #[test]
    fn rykard_closes_the_way_to_bernahls_hunt_but_not_his_duel() {
        let set = world();
        let p = see(&set, "bernahl", &save(&set, &[16009208, 9122]));
        assert_eq!(
            p["bernahl.manor"],
            Progress::Lost(Lost::Event("rykard".into()))
        );
        assert!(p["bernahl.after"].open() && p["bernahl.duel"].open());
    }

    /// After the Erdtree burns Roderika is a spirit tuner anyway.
    #[test]
    fn the_burning_erdtree_settles_roderika() {
        let set = world();
        let p = see(&set, "roderika", &save(&set, &[110, 3709]));
        for id in ["hold", "hewg", "tell", "watch"] {
            assert_eq!(p[&format!("roderika.{id}")], Progress::Done, "{id}");
        }
        assert_eq!(
            p["roderika.tuner"],
            Progress::Lost(Lost::Event("forge".into()))
        );
        assert!(p["roderika.burned"].open());
    }

    #[test]
    fn a_manual_mark_beats_the_save() {
        let set = world();
        let mut marks = save(&set, &[1050389205]);
        marks.choices.insert("quest:millicent.gowry".into(), 0);
        assert!(see(&set, "millicent", &marks)["millicent.gowry"].open());
        marks.choices.insert("quest:millicent.needle".into(), 1);
        let p = see(&set, "millicent", &marks);
        assert_eq!(
            p["millicent.oneil"],
            Progress::Done,
            "proven by the next step"
        );
        assert!(
            p["millicent.gowry"].open(),
            "unmarked by hand stays unmarked"
        );
        assert!(p["millicent.repaired"].open());
    }

    #[test]
    fn a_new_journey_starts_over() {
        let set = world();
        let done = save(&set, &[400393, 400324, 400624, 400158, 3603]);
        assert_eq!(see(&set, "ranni", &done)["ranni.sword"], Progress::Done);
        // NG+: the game clears the flags, manual marks stay with the previous playthrough.
        for (quest, first) in [
            ("ranni", "ranni.serve"),
            ("millicent", "millicent.gowry"),
            ("blaidd", "blaidd.mistwood"),
            ("ansbach", "ansbach.cross"),
        ] {
            let p = see(&set, quest, &save(&set, &[]));
            assert!(p.values().all(|p| *p != Progress::Done), "{quest}");
            let first = &p[first];
            assert!(first.open(), "{quest}: {first:?}");
        }
    }

    #[test]
    fn the_next_step_is_the_nearest_one() {
        let set = world();
        let next = |quest: &str, raised: &[u32], id: &str| -> Vec<String> {
            let quests = set.quests();
            let quest = quests.all.iter().find(|q| q.id == quest).unwrap();
            let progress = quests.progress(quest, &set, &save(&set, raised));
            let next = quests.next(quest, &progress, id);
            next.iter().map(|s| s.id.clone()).collect()
        };
        assert_eq!(
            next("ranni", &[1034509410], "ranni.serve"),
            ["ranni.blaidd", "ranni.iji", "ranni.seluvis"]
        );
        assert_eq!(
            next("blaidd", &[1034509416], "ranni.return"),
            ["blaidd.siofra", "ranni.radahn"]
        );
        // A fork: before choosing, lines go to both paths, afterwards only to yours.
        assert_eq!(
            next("millicent", &[15000398, 15009206], "millicent.spirit"),
            ["millicent.help", "millicent.attack"]
        );
        assert_eq!(
            next("millicent", &[15000398, 15009206, 7610], "millicent.spirit"),
            ["millicent.help"]
        );
        // A conversation at the same spot isn't a destination: lead further.
        assert_eq!(
            next("millicent", &[1050389257], "millicent.cure"),
            ["millicent.shack"]
        );
        assert!(next("ranni", &[400393], "ranni.sword").is_empty());
    }

    #[test]
    fn outcome_sums_the_quest_up() {
        let set = world();
        let outcome = |quest: &str, raised: &[u32]| {
            let quests = set.quests();
            let quest = quests.all.iter().find(|q| q.id == quest).unwrap();
            quests.outcome(quest, &quests.progress(quest, &set, &save(&set, raised)))
        };
        assert_eq!(outcome("ranni", &[]), Outcome::NotStarted);
        assert_eq!(outcome("ranni", &[1034509410]), Outcome::Running);
        assert_eq!(outcome("ranni", &[3741]), Outcome::Paused);
        assert_eq!(outcome("ranni", &[400393]), Outcome::Finished);
        assert_eq!(outcome("blaidd", &[1034509410, 3603]), Outcome::Broken);
        assert_eq!(
            outcome("blaidd", &[114, 9108, 3603, 3617]),
            Outcome::Finished
        );
        assert_eq!(
            outcome("millicent", &[15009206, 15000398, 7611]),
            Outcome::Finished
        );
        assert_eq!(outcome("ansbach", &[4928]), Outcome::Broken);
    }
}
