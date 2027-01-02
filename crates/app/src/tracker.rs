//! App state without the interface: profile, marks, filters, selection.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

use gpui_kit::SharedString;
use tracker_core::{
    Annotation, CUSTOM_CATEGORY, Categories, Layer, Look, Marker, MarkerSet, Marks, Names,
    Playthrough, Profile, Progress, Region, Result, SearchIndex, Snapshot, Status, Store, Totals,
    ViewState, Viewpoint, Visibility, localized,
};
use tracker_save::Character;

use crate::{
    i18n::{self, t},
    updates,
};

pub const PROFILE_COLORS: [u32; 6] = [0xC9A227, 0x4C8BF5, 0x3FA66B, 0xC2503F, 0x8E5BD0, 0x7A8794];

/// The user has already bound a character or turned on "show all".
const WELCOMED: &str = "welcomed";

mod legendary;
mod people;
mod quests;
mod save;
mod screen;
mod search;

pub use people::Sale;
pub use quests::StepRow;
pub use save::{Known, SaveRead};
pub use screen::{Screen, Section, Slide};

/// Places that have a boss of their own.
pub const BOSS_PLACES: [&str; 3] = ["dungeon", "legacy_dungeon", "evergaol"];

pub fn is_boss(marker: &Marker) -> bool {
    ["boss", "great_boss", "legendary_boss"].contains(&marker.category.as_str())
}

/// Markers are numbered straight through: game markers first, then own ones.
pub struct Tracker {
    store: Store,
    pub categories: Categories,
    markers: MarkerSet,
    custom: Vec<Marker>,
    pub profiles: Vec<Profile>,
    pub profile: Profile,
    pub playthrough: Playthrough,
    /// Past playthroughs and how much was found in each.
    pub archive: Vec<(u32, usize)>,
    pub orphans: usize,
    annotations: BTreeMap<String, Annotation>,
    marks: Marks,
    snapshot: Snapshot,
    pub totals: Totals,
    search: SearchIndex,
    /// Ids of markers under the last click and the index of the one open in the card.
    pub selection: Option<String>,
    /// The item of the selected marker it was found by in search.
    pub found_item: Option<usize>,
    /// The open quest and the step clicked in it.
    quest: Option<(usize, Option<String>)>,
    /// A quest was opened from a card: the list must scroll to it.
    pub quest_asked: bool,
    /// Which markers hold the things that are paid with or unlock goods.
    holders: BTreeMap<Names, Vec<usize>>,
    legends: [(&'static str, Vec<legendary::Legend>); 4],
    /// Step states of every quest.
    progress: Vec<Vec<Progress>>,
    /// Markers of steps that can be done now: always on the map.
    step_markers: BTreeSet<usize>,
    /// Where the character stood when the game wrote the last read save.
    pub player: Option<(Layer, [f64; 2])>,
    /// Name, level and play time from the last read save.
    pub character: Option<Character>,
    /// The closed region that was clicked.
    pub closed_region: Option<String>,
    /// Place the map should fly to.
    pub travel: Option<[f64; 2]>,
    /// Flying to the character through its button.
    pub called: bool,
    /// What stretch of the map must fit in the window while doing so.
    pub fit: Option<[f64; 2]>,
    pub error: Option<SharedString>,
    /// Why marks weren't updated from the save. Goes away once the save is read.
    pub save_error: Option<SharedString>,
    /// A save of a differently named character that
    /// turned up in the bound slot. Waits for the user.
    pub stranger: Option<Known>,
    /// The map is empty without a save or "show all": say what to do. Once.
    pub welcome: bool,
    /// May the app look for new versions; `None` while it hasn't been asked.
    pub updates: Option<bool>,
    /// Something the app did by itself and is worth mentioning.
    pub notice: Option<SharedString>,
    pub screen: Screen,
    /// Grows with every binding, so the save gets reread.
    pub bindings: u64,
    /// Grows with every change of marks, markers or filters.
    pub revision: u64,
}

impl Tracker {
    pub fn open(path: &Path, markers: MarkerSet, categories: Categories) -> Result<Self> {
        let mut store = Store::open(path)?;
        let backup = store.daily_backup();
        let last = store.setting("profile")?;
        let profiles = store.profiles()?;
        let known = profiles
            .iter()
            .find(|p| Some(p.id.to_string()) == last)
            .or(profiles.first());
        let id = match known {
            Some(profile) => profile.id,
            None => create(
                &mut store,
                &categories,
                &t!("profile.default_name"),
                PROFILE_COLORS[0],
            )?,
        };
        let mut tracker = Self {
            holders: people::holders(&markers),
            legends: legendary::load(&markers),
            profile: store.profile(id)?,
            playthrough: store.current_playthrough(id)?,
            store,
            categories,
            markers,
            custom: vec![],
            profiles: vec![],
            archive: vec![],
            orphans: 0,
            annotations: BTreeMap::new(),
            marks: Marks::default(),
            snapshot: Snapshot::default(),
            totals: Totals::default(),
            search: SearchIndex::new([]),
            selection: None,
            found_item: None,
            quest: None,
            quest_asked: false,
            progress: vec![],
            step_markers: BTreeSet::new(),
            player: None,
            character: None,
            closed_region: None,
            travel: None,
            called: false,
            fit: None,
            error: backup
                .err()
                .map(|e| t!("error.backup", detail = i18n::error(&e))),
            save_error: None,
            stranger: None,
            welcome: false,
            updates: None,
            notice: None,
            screen: Screen::default(),
            bindings: 0,
            revision: 0,
        };
        tracker.welcome = tracker.setting(WELCOMED).is_none();
        let updates = tracker.setting(updates::SETTING);
        tracker.updates = updates.map(|answer| answer == "on");
        tracker.load(id)?;
        tracker.load_screen();
        Ok(tracker)
    }

    /// Runs an action and shows the error to the user.
    pub fn attempt(&mut self, action: impl FnOnce(&mut Self) -> Result<()>) {
        if let Err(e) = action(self) {
            self.error = Some(i18n::error(&e));
        }
    }

    fn load(&mut self, profile: i64) -> Result<()> {
        self.player = None;
        self.character = None;
        self.save_error = None;
        self.stranger = None;
        self.notice = None;
        self.profile = self.store.profile(profile)?;
        self.leave_missing_dlc();
        self.profiles = self.store.profiles()?;
        let mut playthroughs = self.store.playthroughs(profile)?;
        if let Some(current) = playthroughs.pop() {
            self.playthrough = current;
        }
        self.archive.clear();
        for old in playthroughs {
            let marks = self.store.marks(old.id)?;
            let found = self
                .markers
                .all()
                .iter()
                .filter(|m| marks.status(m).found())
                .count();
            self.archive.push((old.shown(), found));
        }
        self.select(None);
        self.reload()
    }

    /// Rereads from the database everything actions and undo change.
    fn reload(&mut self) -> Result<()> {
        // "Undo" in an earlier toast would undo something other than what it's about.
        self.screen.toast = None;
        let id = self.profile.id;
        self.marks = self.store.marks(self.playthrough.id)?;
        self.annotations = self.store.shown_annotations(id, &self.markers)?;
        self.orphans = self.store.orphans(id, &self.markers)?.len();
        let custom = self.store.custom_markers(id)?;
        if self.revision == 0 || custom != self.custom {
            self.custom = custom;
            self.index_names();
        }
        self.refresh();
        Ok(())
    }

    fn index_names(&mut self) {
        let all = self.markers.all().iter().chain(&self.custom);
        let all: Vec<_> = all.map(|m| self.searchable(m, |_| true)).collect();
        self.search = SearchIndex::new(all.iter().map(AsRef::as_ref));
    }

    pub fn change_language(&mut self, code: &str) {
        let data = crate::folders::data();
        if crate::folders::has_map(&data) {
            match crate::load_markers(&data, false, &self.categories) {
                Ok(set) => {
                    self.legends = legendary::load(&set);
                    self.markers = set;
                    self.index_names();
                    self.refresh();
                }
                Err(e) => {
                    self.error = Some(i18n::error(&e));
                    return;
                }
            }
        }
        self.set_setting("language", code);
    }

    fn refresh(&mut self) {
        if self.welcome && (self.profile.save.is_some() || self.view().show_spoilers) {
            self.welcome = false;
            self.set_setting(WELCOMED, "1");
        }
        let view = &self.profile.view;
        self.snapshot = Snapshot::new(&self.markers, &self.custom, &self.marks, view);
        self.totals = self.snapshot.totals(&self.markers, &self.custom, view.dlc);
        self.refresh_quests();
        if let Some(closed) = &self.closed_region
            && self
                .snapshot
                .regions
                .iter()
                .any(|r| r.name == *closed && r.open)
        {
            self.closed_region = None;
        }
        let gone = self.selection.as_deref();
        if gone.is_some_and(|id| self.index_of(id).is_none()) {
            self.selection = None;
        }
        self.revision += 1;
    }

    // Reading

    pub fn view(&self) -> &ViewState {
        &self.profile.view
    }

    pub fn marker(&self, i: usize) -> &Marker {
        let game = self.markers.all();
        game.get(i).unwrap_or_else(|| &self.custom[i - game.len()])
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        let own = || self.custom.iter().position(|m| m.id == id);
        self.markers
            .position(id)
            .or_else(|| Some(self.markers.all().len() + own()?))
    }

    pub fn status(&self, i: usize) -> Status {
        self.snapshot.status[i]
    }

    pub fn visibility(&self, i: usize) -> Visibility {
        self.snapshot.visibility[i]
    }

    /// Found pieces of the layer pictures.
    pub fn pieces(&self) -> &HashMap<Layer, u32> {
        &self.snapshot.pieces
    }

    /// Grows back, so it can't be marked found.
    pub fn is_renewable(&self, i: usize) -> bool {
        self.marker(i).renewable()
    }

    /// The event has passed: the marker is no longer on the map.
    pub fn is_gone(&self, i: usize) -> bool {
        self.snapshot.gone[i]
    }

    /// Disappeared before it was found.
    pub fn is_missed(&self, i: usize) -> bool {
        // A summoning sign disappears with its boss, but that's no loss.
        if self.marker(i).category == "summoning_sigil" {
            return false;
        }
        match self.person(i) {
            // A merchant gone without the bell bearing:
            // their goods can't be bought. Once per person.
            Some(person) => {
                let lost_goods = self.snapshot.lost_goods.contains(&person.id)
                    && self.places(&person.id).first() == Some(&i);
                // Left for good: nowhere to follow them. With the bearing their goods stay.
                let until = self.marker(i).until.as_ref();
                let left = until.is_some_and(|u| !u.moves) && self.is_gone(i);
                lost_goods || left && person.bell.is_none()
            }
            None => self.is_gone(i) && !self.status(i).found(),
        }
    }

    /// Missed things on this map that can be mentioned already.
    pub fn missed(&self) -> Vec<usize> {
        let dlc = self.view().dlc;
        (0..self.snapshot.status.len())
            .filter(|&i| {
                self.is_missed(i)
                    && (self.marker(i).layer == Layer::Dlc) == dlc
                    && self.visibility(i) != Visibility::Hidden
            })
            .collect()
    }

    pub fn is_custom(&self, i: usize) -> bool {
        i >= self.markers.all().len()
    }

    pub fn annotation(&self, id: &str) -> Annotation {
        self.annotations.get(id).cloned().unwrap_or_default()
    }

    /// First of the marker's categories the user hasn't switched off.
    fn switched_on<'a>(&self, marker: &'a Marker) -> Option<&'a str> {
        let hidden = &self.view().hidden_categories;
        marker.categories().find(|c| !hidden.contains(*c))
    }

    /// Whose icon to draw: the main category's or, if
    /// it's off, the one that keeps the marker visible.
    pub fn icon_category(&self, i: usize) -> &str {
        let marker = self.marker(i);
        self.switched_on(marker).unwrap_or(&marker.category)
    }

    /// A sign that is drawn as another sign of the same arena.
    fn secondary_sign(&self, i: usize) -> bool {
        self.markers.shown_place(i) != i
    }

    /// How many signs a helper has at an arena, when the map shows one marker for them.
    pub fn arena_count(&self, i: usize) -> Option<usize> {
        self.markers.arena_signs(i).map(<[usize]>::len)
    }

    /// Markers of the current layer that should be drawn.
    pub fn shown(&self) -> impl Iterator<Item = usize> {
        let view = self.view();
        let layer = view.layer();
        (0..self.snapshot.status.len()).filter(move |&i| {
            let marker = self.marker(i);
            marker.layer == layer
                && self.visibility(i) != Visibility::Hidden
                && !self.snapshot.covered[i]
                && !self.secondary_sign(i)
                && !self.is_gone(i)
                && (!self.is_away(i) || self.step_markers.contains(&i))
                && (!view.only_missable || marker.until.is_some())
                && if marker.renewable() {
                    view.show_renewables
                } else {
                    self.switched_on(marker).is_some()
                }
                && !(view.hide_found && self.status(i).found())
                && (!view.only_favorites
                    || self.annotations.get(&marker.id).is_some_and(|a| a.favorite))
        })
    }

    pub fn category_name(&self, i: usize) -> SharedString {
        t!(format!("category.{}", self.marker(i).category))
    }

    /// All categories of a marker: the enemy and what it drops.
    pub fn category_names(&self, i: usize) -> SharedString {
        let names = self.marker(i).categories();
        let names: Vec<_> = names.map(|c| t!(format!("category.{c}"))).collect();
        names.join(", ").into()
    }

    /// Name, respecting spoiler settings.
    pub fn name(&self, i: usize) -> SharedString {
        if self.visibility(i) == Visibility::Full {
            localized(&self.marker(i).name, &i18n::current())
                .to_string()
                .into()
        } else {
            t!("marker.not_found_yet", category = self.category_name(i))
        }
    }

    /// Card title: a set named after one item shows how many others are in it.
    pub fn title(&self, i: usize) -> SharedString {
        let (marker, name) = (self.marker(i), self.name(i));
        let items: BTreeSet<_> = marker.items.iter().map(|item| &item.name).collect();
        let full = self.visibility(i) == Visibility::Full;
        if !full || items.len() < 2 || !items.contains(&marker.name) {
            return name;
        }
        format!("{name} +{}", items.len() - 1).into()
    }

    pub fn is_edition(&self, i: usize) -> bool {
        self.markers.is_edition(&self.marker(i).id)
    }

    /// The boss whose defeat removes a summoning sign; not named if hidden by spoiler settings.
    pub fn sign_boss(&self, i: usize) -> Option<usize> {
        let marker = self.marker(i);
        let flag = marker.until.as_ref()?.flag;
        let boss = |&j: &usize| {
            let other = self.marker(j);
            other.flag == Some(flag) && is_boss(other) && self.visibility(j) == Visibility::Full
        };
        (marker.category == "summoning_sigil")
            .then(|| (0..self.markers.all().len()).find(boss))
            .flatten()
    }

    pub fn region_name(&self, region: &str) -> SharedString {
        self.markers
            .region_name(region, &i18n::current())
            .to_string()
            .into()
    }

    /// Regions of the current map.
    pub fn regions(&self) -> impl Iterator<Item = &Region> {
        let dlc = self.view().dlc;
        self.snapshot
            .regions
            .iter()
            .filter(move |r| (r.layer == Layer::Dlc) == dlc)
    }

    pub fn layer_known(&self, layer: Layer) -> bool {
        let revealed = &self.view().revealed;
        // A shown quest step may lead where nothing is open yet.
        let shown = |id: &String| self.markers.get(id).is_some_and(|m| m.layer == layer);
        self.snapshot.layer_known(layer, self.view())
            || revealed.iter().any(shown)
            || self.player.is_some_and(|p| p.0 == layer)
    }

    pub fn active_marker(&self) -> Option<usize> {
        self.index_of(self.selection.as_deref()?)
    }

    // Selection

    pub fn is_favorite(&self, i: usize) -> bool {
        let annotation = self.annotations.get(&self.marker(i).id);
        annotation.is_some_and(|a| a.favorite)
    }

    /// Total number of markers, own ones included.
    pub fn count(&self) -> usize {
        self.markers.all().len() + self.custom.len()
    }

    pub fn select(&mut self, marker: Option<usize>) {
        self.selection = marker.map(|i| self.marker(self.markers.shown_place(i)).id.clone());
        self.found_item = None;
        // The open quest stays in its section, only the selected step is forgotten.
        if let Some((_, step)) = &mut self.quest {
            *step = None;
        }
        self.closed_region = None;
    }

    /// A click off the markers: if it's in a closed region, offer to open it.
    pub fn click_empty(&mut self, [x, y]: [f64; 2]) {
        self.select(None);
        if self.view().show_spoilers {
            return;
        }
        let layer = self.view().layer();
        let distance = |m: &Marker| (m.pos[0] - x).hypot(m.pos[2] - y);
        let nearest = self
            .markers
            .all()
            .iter()
            .filter(|m| m.layer == layer && m.region.is_some())
            .min_by(|a, b| distance(a).total_cmp(&distance(b)));
        let region = nearest.and_then(|m| m.region.as_deref());
        let closed = |name: &str| {
            self.snapshot
                .regions
                .iter()
                .any(|r| r.name == name && r.layer == layer && !r.open)
        };
        self.closed_region = region.filter(|r| closed(r)).map(str::to_string);
    }

    /// Goes to a marker, its layer included: the camera flies instead of jumping.
    pub fn travel_to(&mut self, i: usize) {
        let i = self.markers.shown_place(i);
        let marker = self.marker(i);
        let (layer, place) = (marker.layer, [marker.pos[0], marker.pos[2]]);
        self.change_view(|view| view.set_layer(layer));
        self.select(Some(i));
        self.travel = Some(place);
        self.fit = None;
    }

    /// Linked to the marker: a dungeon's or evergaol's bosses, a boss's
    /// location, what a puzzle, gesture or painting needs and gives,
    /// and back. Ones fully hidden by spoiler settings aren't included.
    pub fn linked(&self, i: usize) -> Vec<usize> {
        let marker = self.marker(i);
        let mut linked: Vec<usize> = if BOSS_PLACES.contains(&marker.category.as_str()) {
            (0..self.markers.all().len())
                .filter(|&j| {
                    let boss = self.marker(j);
                    boss.parent.as_ref() == Some(&marker.id) && is_boss(boss)
                })
                .collect()
        } else if is_boss(marker) {
            let place = marker.parent.as_deref().and_then(|id| self.index_of(id));
            place
                .filter(|&j| BOSS_PLACES.contains(&self.marker(j).category.as_str()))
                .into_iter()
                .collect()
        } else {
            vec![]
        };
        let own = marker.links.iter().filter_map(|id| self.index_of(id));
        let back =
            (0..self.markers.all().len()).filter(|&j| self.marker(j).links.contains(&marker.id));
        for j in own.chain(back) {
            if !linked.contains(&j) {
                linked.push(j);
            }
        }
        linked
            .into_iter()
            .filter(|&j| self.visibility(j) != Visibility::Hidden)
            .collect()
    }

    /// Other places of the same find: they share a flag and it can only be taken
    /// once. "Boss and place" pairs share a flag too, but they're different things.
    pub fn siblings(&self, i: usize) -> Vec<usize> {
        let marker = self.marker(i);
        if self.visibility(i) != Visibility::Full {
            return vec![];
        }
        if marker.category == "summoning_sigil" {
            return self
                .markers
                .sign_places(i)
                .unwrap_or_default()
                .iter()
                .copied()
                .filter(|&j| j != i && self.visibility(j) == Visibility::Full)
                .collect();
        }
        let kind = |m: &Marker| {
            let kind = m.id.split(':').next().unwrap_or_default();
            ["lot", "gesture", "invasion"]
                .iter()
                .position(|k| *k == kind)
        };
        let (Some(flag), Some(own)) = (marker.flag, kind(marker)) else {
            return vec![];
        };
        (0..self.markers.all().len())
            .filter(|&j| {
                let other = self.marker(j);
                j != i && other.flag == Some(flag) && other.name == marker.name
            })
            .filter(|&j| kind(self.marker(j)) == Some(own))
            .filter(|&j| self.visibility(j) == Visibility::Full)
            .collect()
    }

    /// Link rows for the card with the number of markers in each. Identical
    /// puzzle points make one row that leads to the first one not found.
    pub fn link_rows(&self, i: usize) -> Vec<(usize, usize)> {
        let points = format!("{}:", self.marker(i).id);
        let mut rows: Vec<(usize, usize)> = vec![];
        for j in self.linked(i) {
            let point = self.marker(j);
            let same = |row: &&mut (usize, usize)| {
                let other = self.marker(row.0);
                other.id.starts_with(&points) && other.name == point.name
            };
            let is_point = point.category == "puzzle" && point.id.starts_with(&points);
            match rows.iter_mut().find(same).filter(|_| is_point) {
                Some(row) => {
                    row.1 += 1;
                    if self.status(row.0).found() && !self.status(j).found() {
                        row.0 = j;
                    }
                }
                None => rows.push((j, 1)),
            }
        }
        rows
    }

    // View

    /// Changes filters, spoiler settings or layer, and saves.
    pub fn change_view(&mut self, change: impl FnOnce(&mut ViewState)) {
        change(&mut self.profile.view);
        self.leave_missing_dlc();
        let layer = self.view().layer();
        self.refresh();
        if !self.layer_known(layer) && layer == Layer::Underground {
            self.profile.view.underground = false;
            self.refresh();
        }
        self.save_view();
    }

    pub fn has_dlc(&self) -> bool {
        self.markers.has_dlc()
    }

    /// No DLC map without the DLC: the profile may have been left on it last time.
    fn leave_missing_dlc(&mut self) {
        self.profile.view.dlc &= self.has_dlc();
    }

    /// Shows on the map where the character stood.
    pub fn go_to_player(&mut self) {
        let Some((layer, place)) = self.player else {
            return;
        };
        self.change_view(|view| {
            view.set_layer(layer);
            view.hide_player = false;
        });
        self.fit = None;
        self.travel = Some(place);
        self.called = true;
    }

    pub fn set_layer(&mut self, layer: Layer) {
        if match layer {
            Layer::Dlc => self.has_dlc(),
            _ => self.layer_known(layer),
        } {
            self.select(None);
            self.change_view(|view| view.set_layer(layer));
        }
    }

    pub fn open_region(&mut self, region: &str, open: bool) {
        self.change_view(|view| {
            if open {
                view.opened_regions.insert(region.into());
            } else {
                view.opened_regions.remove(region);
            }
        });
        self.closed_region = None;
    }

    /// Remembers the map position; `save_view` writes it to disk.
    pub fn set_viewpoint(&mut self, viewpoint: Viewpoint) {
        *self.profile.view.viewpoint() = viewpoint;
    }

    pub fn save_view(&mut self) {
        self.attempt(|t| t.store.set_view(t.profile.id, &t.profile.view));
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.store.setting(key).ok().flatten()
    }

    pub fn set_setting(&mut self, key: &str, value: &str) {
        self.attempt(|t| t.store.set_setting(key, value));
    }

    // Marks and notes

    /// Manual mark of the open marker; `None` goes back to the save data.
    pub fn mark(&mut self, found: Option<bool>) {
        let Some(id) = self.selection.clone() else {
            return;
        };
        self.attempt(|t| {
            t.store.set_found(t.profile.id, &t.markers, &id, found)?;
            t.reload()
        });
    }

    pub fn toggle_found(&mut self) {
        if let Some(i) = self.active_marker()
            && !self.is_renewable(i)
        {
            let found = !self.status(i).found();
            self.mark(Some(found));
            if self.status(i).found() == found {
                let text = if found {
                    t!("toast.found", name = self.name(i))
                } else {
                    t!("toast.unfound", name = self.name(i))
                };
                self.say(text, true);
            }
        }
    }

    /// The profile is explicit: a note may be saved after switching to another one.
    pub fn annotate(&mut self, profile: i64, id: &str, change: impl FnOnce(&mut Annotation)) {
        self.attempt(|t| {
            let mut all = t.store.shown_annotations(profile, &t.markers)?;
            let mut value = all.remove(id).unwrap_or_default();
            change(&mut value);
            t.store
                .set_shown_annotation(profile, &t.markers, id, value)?;
            t.reload()
        });
    }

    pub fn undo(&mut self, redo: bool) {
        self.attempt(|t| {
            let id = t.profile.id;
            if if redo {
                t.store.redo(id)?
            } else {
                t.store.undo(id)?
            } {
                t.reload()
            } else {
                Ok(())
            }
        });
    }

    /// The saved note and, for an own marker, its name. `None`: the own marker was deleted.
    pub fn stored_texts(&self, profile: i64, id: &str) -> Option<(String, Option<String>)> {
        let note = self
            .store
            .shown_annotations(profile, &self.markers)
            .ok()?
            .remove(id)
            .unwrap_or_default()
            .note;
        if self.markers.position(id).is_some() {
            return Some((note, None));
        }
        let own = self
            .store
            .custom_markers(profile)
            .ok()?
            .into_iter()
            .find(|m| m.id == id)?;
        Some((
            note,
            Some(localized(&own.name, &i18n::current()).to_string()),
        ))
    }

    // Own markers

    pub fn add_custom(&mut self, [x, y]: [f64; 2]) {
        let marker = Marker {
            id: String::new(),
            category: CUSTOM_CATEGORY.into(),
            name: own_name(&t!("marker.new_name")),
            layer: self.view().layer(),
            pos: [x, 0.0, y],
            map: String::new(),
            flag: None,
            items: vec![],
            region: None,
            parent: None,
            note: Names::new(),
            links: vec![],
            until: None,
            also: vec![],
            picture: None,
            look: None,
            place: None,
            fog: vec![],
        };
        self.attempt(|t| {
            let id = t.store.save_custom_marker(t.profile.id, marker)?;
            t.reload()?;
            t.select(t.index_of(&id));
            Ok(())
        });
    }

    pub fn rename_custom(&mut self, profile: i64, id: &str, name: &str) {
        self.attempt(|t| {
            let own = t
                .store
                .custom_markers(profile)?
                .into_iter()
                .find(|m| m.id == id);
            if let Some(mut marker) = own {
                marker.name = own_name(name);
                t.store.save_custom_marker(profile, marker)?;
            }
            t.reload()
        });
    }

    /// Icon and color of the own marker selected in the card.
    pub fn set_look(&mut self, id: &str, change: impl FnOnce(&mut Look)) {
        self.attempt(|t| {
            let own = t
                .store
                .custom_markers(t.profile.id)?
                .into_iter()
                .find(|m| m.id == id);
            if let Some(mut marker) = own {
                let mut look = marker.look.take().unwrap_or_default();
                change(&mut look);
                marker.look = (look != Look::default()).then_some(look);
                t.store.save_custom_marker(t.profile.id, marker)?;
            }
            t.reload()
        });
    }

    /// "Show all" and "Hide all": categories together with own markers.
    /// Renewables, spoilers and "hide found" are separate toggles.
    pub fn show_all(&mut self, shown: bool) {
        let all: BTreeSet<String> = if shown {
            BTreeSet::new()
        } else {
            self.categories.all.iter().map(|c| c.id.clone()).collect()
        };
        self.change_view(|view| view.hidden_categories = all);
    }

    pub fn delete_custom(&mut self) {
        let Some(id) = self.selection.clone() else {
            return;
        };
        self.attempt(|t| {
            t.store.delete_custom_marker(t.profile.id, &id)?;
            t.reload()?;
            t.say(t!("toast.deleted"), true);
            Ok(())
        });
    }

    /// The map isn't prepared yet, or its markers didn't load.
    pub fn has_no_map(&self) -> bool {
        self.markers.all().is_empty()
    }

    // Profiles

    pub fn switch_profile(&mut self, id: i64) {
        self.save_view();
        self.attempt(|t| {
            t.store.set_setting("profile", &id.to_string())?;
            t.load(id)
        });
    }

    /// Color offered to a new profile.
    pub fn next_color(&self) -> u32 {
        PROFILE_COLORS[self.profiles.len() % PROFILE_COLORS.len()]
    }

    pub fn create_profile(&mut self, name: &str, color: u32) {
        self.attempt(|t| {
            let id = create(&mut t.store, &t.categories, name, color)?;
            t.switch_profile(id);
            Ok(())
        });
    }

    pub fn update_profile(&mut self, id: i64, name: &str, color: u32) {
        self.attempt(|t| {
            t.store.update_profile(id, name, color)?;
            t.profiles = t.store.profiles()?;
            let saved = t.store.profile(t.profile.id)?;
            (t.profile.name, t.profile.color) = (saved.name, saved.color);
            Ok(())
        });
    }

    pub fn copy_profile(&mut self, id: i64, name: &str) {
        self.save_view();
        self.attempt(|t| {
            let id = t.store.copy_profile(id, name)?;
            t.switch_profile(id);
            Ok(())
        });
    }

    pub fn delete_profile(&mut self, id: i64) {
        self.attempt(|t| {
            t.store.delete_profile(id)?;
            if id != t.profile.id {
                t.profiles = t.store.profiles()?;
                return Ok(());
            }
            let next = match t.store.profiles()?.first() {
                Some(profile) => profile.id,
                None => create(
                    &mut t.store,
                    &t.categories,
                    &t!("profile.default_name"),
                    PROFILE_COLORS[0],
                )?,
            };
            t.store.set_setting("profile", &next.to_string())?;
            t.load(next)
        });
    }

    /// Erases the profile's marks, notes and own markers. The selected marker stays:
    /// its card rereads the empty note instead of saving the old one over it.
    pub fn clear_profile(&mut self, id: i64) {
        self.attempt(|t| {
            t.save_view();
            t.store.clear_profile(id)?;
            if id != t.profile.id {
                return Ok(());
            }
            t.profile.view = t.store.profile(id)?.view;
            t.screen.toast = None;
            t.reload()
        });
    }

    pub fn export_profile(&mut self, id: i64, path: &Path) {
        self.save_view();
        self.attempt(|t| Ok(std::fs::write(path, t.store.export_profile(id)?)?));
    }

    pub fn import_profile(&mut self, path: &Path) {
        self.attempt(|t| {
            let id = t.store.import_profile(&std::fs::read_to_string(path)?)?;
            t.switch_profile(id);
            Ok(())
        });
    }
}

/// An own marker has one name in all languages.
fn own_name(name: &str) -> Names {
    [("*".to_string(), name.to_string())].into()
}

fn create(store: &mut Store, categories: &Categories, name: &str, color: u32) -> Result<i64> {
    let id = store.create_profile(name, color)?;
    store.set_view(id, &categories.default_view())?;
    Ok(id)
}

#[cfg(test)]
impl Tracker {
    /// A database in a temporary folder, one per test. Spoilers are on.
    pub fn for_test(data: tracker_core::MarkerData) -> Self {
        let dir = Self::test_folder();
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let markers = MarkerSet::from_data(data).unwrap();
        let mut tracker =
            Self::open(&dir.join("profiles.db"), markers, Categories::builtin()).unwrap();
        tracker.change_view(|view| {
            view.show_spoilers = true;
            view.hidden_categories.clear();
        });
        tracker
    }

    fn test_folder() -> std::path::PathBuf {
        let test = std::thread::current()
            .name()
            .unwrap_or("test")
            .replace("::", "-");
        std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/test-data"
        ))
        .join(test)
    }

    /// Closes the database and opens it again, like a restart.
    pub fn reopen(self, data: tracker_core::MarkerData) -> Self {
        drop(self);
        Self::open(
            &Self::test_folder().join("profiles.db"),
            MarkerSet::from_data(data).unwrap(),
            Categories::builtin(),
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests;
