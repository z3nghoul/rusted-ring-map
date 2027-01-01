//! Quests in the app: which steps can be named already and where to lead next.

use std::collections::BTreeSet;

use gpui_kit::SharedString;
use tracker_core::{Action, Lost, Names, Outcome, Progress, Quest, Step, Visibility, localized};

use super::{Section, Tracker, is_boss};
use crate::i18n::{self, t};

/// A quest step as the user sees it.
pub struct StepRow {
    pub id: String,
    /// The same as on the map.
    pub number: usize,
    pub progress: Progress,
    /// `None`: too early to name.
    pub text: Option<SharedString>,
    pub optional: bool,
    pub fork: bool,
    pub region: Option<SharedString>,
    pub hint: SharedString,
    pub until: Option<SharedString>,
    /// Where to get what has to be brought: marker and label.
    pub from: Option<(usize, SharedString)>,
    pub choice: String,
    pub manual: bool,
}

fn local(names: &Names) -> SharedString {
    localized(names, &i18n::current()).to_string().into()
}

impl Tracker {
    pub(super) fn refresh_quests(&mut self) {
        let quests = self.markers.quests();
        let all = quests.all.iter();
        self.progress = all
            .map(|q| quests.progress(q, &self.markers, &self.marks))
            .collect();
        let markers: BTreeSet<usize> = self
            .quests()
            .into_iter()
            .flat_map(|q| self.named(q))
            .filter(|(_, progress)| progress.open())
            .filter_map(|(step, _)| self.index_of(&step.at))
            .collect();
        self.step_markers = markers;
    }

    fn quest(&self, q: usize) -> &Quest {
        &self.markers.quests().all[q]
    }

    fn steps(&self, q: usize) -> impl Iterator<Item = (&Step, &Progress)> {
        let steps = self.markers.quests().steps_of(self.quest(q));
        steps.zip(&self.progress[q])
    }

    /// Quests that can be mentioned: the character can be met or a step is done.
    pub fn quests(&self) -> Vec<usize> {
        (0..self.progress.len())
            .filter(|&q| {
                self.progress[q].contains(&Progress::Done)
                    || self.face(&self.quest(q).person).is_some()
            })
            .collect()
    }

    /// How many quests aren't shown yet.
    pub fn quests_hidden(&self) -> usize {
        self.progress.len() - self.quests().len()
    }

    pub fn quest_person(&self, q: usize) -> Option<&tracker_core::Character> {
        self.markers.character(&self.quest(q).person)
    }

    /// Until a quest starts, the character goes by the name
    /// they introduced themselves with: Renna, not Ranni.
    pub fn quest_name(&self, q: usize) -> SharedString {
        let started = self
            .steps(q)
            .any(|(s, p)| *p == Progress::Done && !s.optional);
        let face = self.face(&self.quest(q).person);
        match (face, self.quest_person(q)) {
            (Some(face), _) if !started => self.name(face),
            (_, Some(person)) => local(&person.name),
            _ => SharedString::default(),
        }
    }

    pub fn quest_outcome(&self, q: usize) -> Outcome {
        let quests = self.markers.quests();
        quests.outcome(self.quest(q), &self.progress[q])
    }

    /// Can the step be named? Beyond the current one only on request, same for closed areas.
    fn is_named(&self, step: &Step, progress: &Progress) -> bool {
        let reached = match progress {
            Progress::Done => return true,
            Progress::Later | Progress::Closed | Progress::Lost(Lost::Before) => false,
            Progress::Current | Progress::Paused(_) | Progress::Lost(_) => {
                let at = self.index_of(&step.at);
                at.is_some_and(|i| self.visibility(i) != Visibility::Hidden)
            }
        };
        let view = self.view();
        reached || view.show_spoilers || view.revealed.contains(&step.choice())
    }

    fn named(&self, q: usize) -> impl Iterator<Item = (&Step, &Progress)> {
        self.steps(q).filter(|(s, p)| self.is_named(s, p))
    }

    /// Shows a step along with its marker, even in a closed area.
    pub fn reveal_step(&mut self, id: &str) {
        let Some(step) = self.markers.quests().step(id) else {
            return;
        };
        let keys = [step.choice(), step.at.clone()];
        self.change_view(|view| view.revealed.extend(keys));
    }

    /// First of the steps not yet in the card.
    pub fn unnamed_step(&self, q: usize) -> Option<String> {
        let mut steps = self.steps(q);
        let hidden = steps.find(|(s, p)| !p.open() && !self.is_named(s, p));
        hidden.map(|(s, _)| s.id.clone())
    }

    /// "Bring: item → character" and other templates.
    fn step_text(&self, step: &Step) -> SharedString {
        if !step.what.is_empty() {
            let what = t!(format!("step.{}.what", step.id));
            return match step.action {
                Action::Kill => t!("quest.kill", name = what),
                _ => what,
            };
        }
        let marker = |id: &String| self.markers.get(id);
        let name = marker(&step.at).map_or_else(SharedString::default, |m| local(&m.name));
        let holder = marker(step.from.as_ref().unwrap_or(&step.at));
        let item = holder.and_then(|m| {
            let mut items = m.items.iter();
            items.find(|i| i.name.get("en") == step.item.as_ref())
        });
        let item = item.map_or_else(SharedString::default, |i| local(&i.name));
        match step.action {
            Action::Talk | Action::Go => t!("quest.talk", name = name),
            Action::Kill => t!("quest.kill", name = name),
            Action::Take => t!("quest.take", item = item),
            Action::Bring => t!("quest.bring", item = item, name = name),
        }
    }

    /// Card rows: named steps and current ones, even if it's too early to name them.
    pub fn quest_steps(&self, q: usize) -> Vec<StepRow> {
        let events = &self.markers.quests().events;
        let event = |id: &String| events.get(id).map(|_| t!(format!("event.{id}")));
        self.steps(q)
            .enumerate()
            .filter(|(_, (s, p))| p.open() || self.is_named(s, p))
            .filter_map(|(n, (step, progress))| {
                let at = self.index_of(&step.at)?;
                let named = self.is_named(step, progress);
                let source = match step.action {
                    // What drops from an enemy is taken from that enemy.
                    Action::Take => Some(at).filter(|&i| is_boss(self.marker(i))),
                    _ => step.from.as_ref().and_then(|id| self.index_of(id)),
                };
                let source = source.filter(|_| named && *progress != Progress::Done);
                let source = source.filter(|&i| self.visibility(i) != Visibility::Hidden);
                let from = source.map(|i| {
                    let marker = self.marker(i);
                    let text = if is_boss(marker) {
                        t!("quest.item_drops", name = self.name(i))
                    } else {
                        let region = marker.region.as_deref().map(|r| self.region_name(r));
                        let place = region.unwrap_or_else(|| self.name(i));
                        t!("quest.item_here", place = place)
                    };
                    (i, text)
                });
                let region = self.marker(at).region.as_deref();
                let until = step.deadline(&self.marks).filter(|_| progress.open());
                let choice = step.choice();
                Some(StepRow {
                    id: step.id.clone(),
                    number: n + 1,
                    progress: progress.clone(),
                    text: named.then(|| self.step_text(step)),
                    optional: step.optional,
                    fork: step.fork.is_some(),
                    region: region.map(|r| self.region_name(r)),
                    hint: if step.hint.is_empty() {
                        SharedString::default()
                    } else {
                        t!(format!("step.{}.hint", step.id))
                    },
                    until: until.and_then(event).map(|e| t!("quest.until", event = e)),
                    from,
                    manual: self.marks.choices.contains_key(&choice),
                    choice,
                })
            })
            .collect()
    }

    /// What to do next in a quest, in one line.
    pub fn next_step(&self, q: usize) -> Option<SharedString> {
        let (step, _) = self.named(q).find(|(_, p)| p.open())?;
        Some(self.step_text(step))
    }

    pub fn mark_step(&mut self, choice: &str, value: u8) {
        self.choose(choice, Some(value));
        if value == 1 {
            self.say(t!("toast.done"), true);
        }
    }

    /// Why a step can't be done.
    pub fn step_trouble(&self, progress: &Progress) -> Option<SharedString> {
        let person = |id: &String| {
            let person = self.markers.character(id);
            person.map_or_else(SharedString::default, |c| local(&c.name))
        };
        Some(match progress {
            Progress::Done | Progress::Current | Progress::Later => return None,
            Progress::Closed => t!("quest.other_way"),
            Progress::Paused(id) => t!("quest.hostile", name = person(id)),
            Progress::Lost(Lost::Dead(id)) => t!("quest.lost_dead", name = person(id)),
            Progress::Lost(Lost::Skipped) => t!("quest.lost_skipped"),
            Progress::Lost(Lost::Before) => t!("quest.lost_before"),
            Progress::Lost(Lost::Event(id)) => {
                let event = self.markers.quests().events.get(id);
                let event = event.map_or_else(SharedString::default, |_| t!(format!("event.{id}")));
                t!("quest.lost_event", event = event)
            }
        })
    }

    /// Where to make up with a hostile one: `None` if you can't. The marker only if it's open.
    pub fn peace(&self, progress: &Progress) -> Option<Option<usize>> {
        let Progress::Paused(person) = progress else {
            return None;
        };
        let quests = self.markers.quests();
        quests.forgivable(person).then(|| {
            let church = self.index_of(&quests.forgive.at);
            church.filter(|&i| self.visibility(i) != Visibility::Hidden)
        })
    }

    pub fn open_quest(&self) -> Option<usize> {
        Some(self.quest.as_ref()?.0)
    }

    /// The step clicked in the quest card.
    pub fn open_step(&self) -> Option<&str> {
        self.quest.as_ref()?.1.as_deref()
    }

    /// A click on a quest in the list: expands or collapses it.
    pub fn toggle_quest(&mut self, q: usize) {
        self.quest = (self.open_quest() != Some(q)).then_some((q, None));
    }

    /// A link from a card: the "Quests" section with this quest, the map flies to the nearest step.
    pub fn show_quest(&mut self, q: usize) {
        self.open_section(Section::Quests);
        self.select(None);
        self.quest = Some((q, None));
        self.quest_asked = true;
        let mut open = self.named(q).filter(|(_, p)| p.open());
        if let Some(i) = open.find_map(|(s, _)| self.index_of(&s.at)) {
            drop(open);
            self.travel_to(i);
            self.select(None);
        }
    }

    /// The quest whose steps show on the map: only while the "Quests" section is open.
    pub fn quest_on_map(&self) -> Option<usize> {
        let shown = self.panel_visible() && self.screen.section == Section::Quests;
        self.open_quest().filter(|_| shown)
    }

    /// Markers of the open quest's named steps and the step numbers on them; current ones last.
    pub fn quest_marks(&self) -> Vec<(usize, Vec<usize>)> {
        let Some(q) = self.quest_on_map() else {
            return vec![];
        };
        let mut marks: Vec<(usize, Vec<usize>, bool)> = vec![];
        for (n, (step, progress)) in self.steps(q).enumerate() {
            let Some(i) = self.index_of(&step.at) else {
                continue;
            };
            if !self.is_named(step, progress) {
                continue;
            }
            match marks.iter_mut().find(|m| m.0 == i) {
                Some(mark) => {
                    mark.1.push(n + 1);
                    mark.2 |= progress.open();
                }
                None => marks.push((i, vec![n + 1], progress.open())),
            }
        }
        marks.sort_by_key(|m| m.2);
        marks.into_iter().map(|(i, steps, _)| (i, steps)).collect()
    }

    /// A step marker was clicked on the map: the quest
    /// card stays, the last relevant step is selected.
    pub fn pick_step(&mut self, i: usize) {
        let Some(q) = self.open_quest() else { return };
        let id = &self.marker(i).id;
        let here: Vec<_> = self.named(q).filter(|(s, _)| s.at == *id).collect();
        let open = here.iter().find(|(_, p)| p.open());
        let Some((step, progress)) = open.or(here.last()) else {
            return;
        };
        let (step, done) = (step.id.clone(), **progress == Progress::Done);
        if done {
            self.show_step(q, &step);
        } else {
            self.select(Some(i));
            self.quest = Some((q, Some(step)));
        }
    }

    /// The map flies to the step, and the quest card stays.
    pub fn show_step(&mut self, q: usize, id: &str) {
        let step = self.markers.quests().step(id);
        if let Some(i) = step.and_then(|s| self.index_of(&s.at)) {
            self.travel_to(i);
            self.quest = Some((q, Some(id.into())));
            // The line must be visible whole.
            let place = |i: usize| [self.marker(i).pos[0], self.marker(i).pos[2]];
            let mut ends = vec![place(i)];
            let lines = self.lines(i).into_iter();
            ends.extend(
                lines
                    .filter(|&j| self.marker(j).layer == self.marker(i).layer)
                    .map(place),
            );
            if ends.len() > 1 {
                let edge = |axis: usize, pick: fn(f64, f64) -> f64| {
                    let values = ends.iter().map(|p| p[axis]);
                    values.reduce(pick).unwrap_or_default()
                };
                let (min, max) = (
                    [0, 1].map(|a| edge(a, f64::min)),
                    [0, 1].map(|a| edge(a, f64::max)),
                );
                self.travel = Some([0, 1].map(|a| (min[a] + max[a]) / 2.0));
                self.fit = Some([0, 1].map(|a| max[a] - min[a]));
            }
        }
    }

    /// Quests of a marker: quest, step (`None`: too early to name) and where to go after it.
    pub fn quests_at(&self, i: usize) -> Vec<(usize, Option<SharedString>, Vec<usize>)> {
        let id = &self.marker(i).id;
        let mut rows = vec![];
        for q in self.quests() {
            let here = |s: &Step| s.at == *id || s.from.as_ref() == Some(id);
            let named: Vec<_> = self.named(q).filter(|(s, _)| here(s)).collect();
            let open = named.iter().filter(|(_, p)| p.open());
            // Nothing to do now: show the last thing that happened here.
            let last = named
                .last()
                .filter(|_| !named.iter().any(|(_, p)| p.open()));
            let shown: Vec<_> = open.chain(last).collect();
            let later = |(s, p): (&Step, &Progress)| here(s) && *p == Progress::Later;
            if shown.is_empty()
                && self.visibility(i) == Visibility::Full
                && self.steps(q).any(later)
            {
                rows.push((q, None, vec![]));
            }
            for (step, progress) in shown {
                let done = **progress == Progress::Done && step.at == *id;
                let next = if done {
                    self.after(q, &step.id)
                } else {
                    vec![]
                };
                rows.push((q, Some(self.step_text(step)), next));
            }
        }
        rows
    }

    /// Markers of the next steps that can be named already.
    pub fn after(&self, q: usize, id: &str) -> Vec<usize> {
        let quest = self.quest(q);
        let next = self.markers.quests().next(quest, &self.progress[q], id);
        next.into_iter()
            .filter(|step| self.named(q).any(|(s, _)| s.id == step.id))
            .filter_map(|step| self.index_of(&step.at))
            .collect()
    }

    /// Where to draw lines from the selected marker: a boss
    /// and its place, or from a done step to the next ones.
    pub fn lines(&self, i: usize) -> Vec<usize> {
        let mut lines = self.linked(i);
        let id = &self.marker(i).id;
        let next: Vec<usize> = match &self.quest {
            Some((q, Some(step))) => {
                let done = |(s, p): (&Step, &Progress)| s.id == *step && *p == Progress::Done;
                let done = self.steps(*q).any(done);
                if done { self.after(*q, step) } else { vec![] }
            }
            _ => {
                let quests = self.quests().into_iter();
                let last = quests.filter_map(|q| {
                    let here = |(s, p): &(&Step, &Progress)| s.at == *id && **p == Progress::Done;
                    Some((q, self.steps(q).filter(here).last()?.0))
                });
                last.flat_map(|(q, step)| self.after(q, &step.id)).collect()
            }
        };
        for j in next {
            if !lines.contains(&j) {
                lines.push(j);
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use tracker_core::{Character, Item, Marker, MarkerData, Outcome, Place, Progress, Quests};

    use super::{Section, Tracker};

    const GOWRY: &str = "npc:m60_50_38_00:c0000_9002";
    const ONEIL: &str = "boss:1049380800";

    /// All quest markers; each has its own area, named like the marker `id`.
    fn world() -> MarkerData {
        let quests = Quests::builtin();
        let sample = crate::demo::markers(1, &tracker_core::Categories::builtin());
        let sample = sample.markers[0].clone();
        let mut data = MarkerData::default();
        let marker = |id: &str| Marker {
            id: id.into(),
            category: "boss".into(),
            name: [("ru".into(), id.into())].into(),
            region: Some(id.into()),
            layer: tracker_core::Layer::Surface,
            flag: None,
            items: vec![],
            ..sample.clone()
        };
        data.markers.push(marker(&quests.forgive.at));
        // Without DLC markers there are no DLC quests.
        data.markers.push(Marker {
            layer: tracker_core::Layer::Dlc,
            ..marker("dlc")
        });
        for step in quests.all.iter().flat_map(|q| quests.steps_of(q)) {
            for id in step.from.iter().chain([&step.at]) {
                if !data.markers.iter().any(|m| m.id == *id) {
                    data.markers.push(marker(id));
                }
            }
            let holder = step.from.as_ref().unwrap_or(&step.at);
            let holder = data.markers.iter_mut().find(|m| m.id == *holder).unwrap();
            holder.items.extend(step.item.iter().map(|item| Item {
                name: [("en".into(), item.clone())].into(),
                count: 1,
                ..Default::default()
            }));
            if let Some(person) = &step.needs {
                let at = data.markers.iter_mut().find(|m| m.id == step.at).unwrap();
                at.place = Some(Place {
                    person: person.clone(),
                    hidden: vec![],
                });
            }
        }
        let steps = quests.all.iter().flat_map(|q| quests.steps_of(q));
        let needs = steps.filter_map(|s| s.needs.as_ref());
        let people: std::collections::BTreeSet<&String> =
            needs.chain(quests.all.iter().map(|q| &q.person)).collect();
        data.characters = people
            .into_iter()
            .map(|id| Character {
                id: id.clone(),
                name: [("ru".into(), id.clone())].into(),
                hostile: (id == "person:4160").then_some(4161),
                ..Default::default()
            })
            .collect();
        data
    }

    fn tracker(open: &[&str]) -> Tracker {
        let mut t = Tracker::for_test(world());
        t.change_view(|v| {
            v.show_spoilers = false;
            v.opened_regions = open.iter().map(|r| r.to_string()).collect();
        });
        t
    }

    fn named(t: &Tracker) -> Vec<String> {
        let steps = t.quest_steps(0).into_iter();
        let steps = steps.filter(|s| s.text.is_some());
        steps.map(|s| s.id.replace("millicent.", "")).collect()
    }

    #[test]
    fn nothing_is_told_about_closed_areas() {
        let t = tracker(&[]);
        assert!(t.quests().is_empty());
        assert_eq!(t.quests_hidden(), Quests::builtin().all.len());
        for i in 0..t.markers.all().len() {
            assert!(t.quests_at(i).is_empty());
            assert!(t.lines(i).is_empty());
        }
    }

    #[test]
    fn only_the_current_step_is_named_until_asked() {
        // Millicent has been met, Gowry not yet.
        let mut t = tracker(&["npc:m60_50_38_00:c0000_9001"]);
        assert_eq!(t.quests(), [0]);
        assert_eq!(named(&t), [""; 0]);
        assert_eq!(
            t.quest_steps(0).len(),
            1,
            "the current step is there but unnamed"
        );
        t.open_region(GOWRY, true);
        assert_eq!(named(&t), ["gowry"]);
        let oneil = t.index_of(ONEIL).unwrap();
        assert!(t.search(ONEIL).is_empty());
        assert_eq!(t.unnamed_step(0).unwrap(), "millicent.oneil");
        t.reveal_step("millicent.oneil");
        assert_eq!(named(&t), ["gowry", "oneil"]);
        assert!(t.shown().any(|i| i == oneil), "a shown step is on the map");
        assert_eq!(t.unnamed_step(0).unwrap(), "millicent.needle");
    }

    #[test]
    fn a_done_step_leads_to_the_next_one() {
        let mut t = tracker(&[GOWRY]);
        let (gowry, oneil) = (t.index_of(GOWRY).unwrap(), t.index_of(ONEIL).unwrap());
        t.show_step(0, "millicent.gowry");
        assert!(t.lines(gowry).is_empty(), "the step is not done");
        t.choose("quest:millicent.gowry", Some(1));
        assert_eq!(t.quest_outcome(0), Outcome::Running);
        assert!(
            t.lines(gowry).is_empty(),
            "the next one is in a closed area"
        );
        t.open_region(ONEIL, true);
        assert_eq!(t.lines(gowry), [oneil]);
        assert_eq!(t.open_step(), Some("millicent.gowry"), "the card stayed");
        // The same when clicking the marker itself, with no step selected.
        t.select(Some(gowry));
        assert_eq!((t.open_quest(), t.open_step()), (Some(0), None));
        t.toggle_quest(0);
        assert_eq!(t.open_quest(), None);
        assert_eq!(t.lines(gowry), [oneil]);
        assert_eq!(t.quests_at(oneil).len(), 1);
        t.undo(false);
        assert_eq!(t.quest_outcome(0), Outcome::NotStarted);
    }

    /// An open quest puts only named steps on the map, and filters don't hide them.
    #[test]
    fn an_open_quest_shows_its_steps_on_the_map() {
        let mut t = tracker(&[GOWRY, ONEIL]);
        t.show_all(false);
        assert!(t.quest_marks().is_empty(), "the quest is closed");
        t.choose("quest:millicent.gowry", Some(1));
        t.show_quest(0);
        let (gowry, oneil) = (t.index_of(GOWRY).unwrap(), t.index_of(ONEIL).unwrap());
        assert_eq!(t.quest_marks(), [(gowry, vec![1]), (oneil, vec![2])]);
        t.pick_step(gowry);
        assert_eq!(t.open_step(), Some("millicent.gowry"));
        assert!(t.fit.is_some(), "the whole line is visible");
        t.pick_step(oneil);
        assert_eq!(
            (t.open_quest(), t.open_step()),
            (Some(0), Some("millicent.oneil"))
        );
        // The card is closed but the quest is open in the
        // section: its steps show while the section does.
        t.select(None);
        assert_eq!(t.quest_marks().len(), 2);
        t.open_section(Section::Map);
        assert!(t.quest_marks().is_empty());
        t.open_section(Section::Quests);
        t.press_section(Section::Quests);
        assert!(t.quest_marks().is_empty(), "the panel is hidden");
        t.open_section(Section::Quests);
        t.toggle_quest(0);
        assert!(t.quest_marks().is_empty());
    }

    #[test]
    fn a_hostile_character_pauses_the_quest() {
        let mut t = tracker(&[GOWRY]);
        t.set_save_flags(vec![(4161, true)]);
        assert_eq!(t.quest_outcome(0), Outcome::Paused);
        let step = &t.quest_steps(0)[0];
        assert!(matches!(step.progress, Progress::Paused(_)));
        assert!(t.step_trouble(&step.progress).is_some());
        assert_eq!(
            t.peace(&step.progress),
            Some(None),
            "the church is not open yet"
        );
        t.set_save_flags(vec![(4161, false)]);
        assert_eq!(t.quest_outcome(0), Outcome::NotStarted);
    }

    /// Every template assembles completely, under any spoiler settings.
    #[test]
    fn every_step_has_a_text() {
        let mut t = tracker(&[]);
        t.change_view(|v| v.show_spoilers = true);
        assert_eq!(t.quests().len(), Quests::builtin().all.len());
        for q in t.quests() {
            for step in t.quest_steps(q) {
                let text = step.text.unwrap();
                assert!(
                    !text.is_empty() && !text.contains('{'),
                    "{}: {text}",
                    step.id
                );
            }
        }
    }
}
