//! Markers on the map: circles and numbers from afar, fans
//! of drops up close, and a smooth transition between them.

use std::{collections::HashSet, rc::Rc, sync::Arc, time::Instant};

use gpui_kit::*;
use tracker_core::{
    fans::{self, FAR, FAR_HEAP, FastMap, HEAD, Pin, TAIL},
    map::{Camera, GROUP_LEVELS, MAX_ZOOM, MarkerIndex, UNGROUPED_ZOOM},
};

use super::{Hit, MapView, layers::Layers, near_picture};
use crate::{
    icons::{Drop, ITEM_FACE, Icons, Job, Look, LookId, Part, hsla_of},
    tracker::Tracker,
};

/// How much bigger the selected one is.
const CHOSEN: f64 = 1.35;
/// Opacity of a found marker, and of a number with everything under it found.
const FOUND: f32 = 0.38;
const FOUND_HEAP: f32 = 0.55;
/// Speed at which drops move to a new place, as a share of the remainder per second.
const EASE: f64 = 9.0;
/// With more groups than this on screen, one marker's move can't be seen and takes long to compute.
const MANY: usize = 1500;
/// This many markers are laid out in milliseconds, no need for the background.
const FEW: usize = 100;
/// Offset that tells a stop's draft apart from its layout.
const DRAFTS: i32 = 1000;
/// Layouts are prepared when drops are this many times of zoom away.
const AHEAD: f64 = 2.5;
/// Neighbours further than this, screen points, don't stop a number from splitting.
const CROWD: f64 = 150.0;
/// How many icons one background job composes.
const JOBS: usize = 32;
/// Margin beyond the window edge so the outer drops don't flicker.
const MARGIN: f64 = 90.0;

/// Markers of one map and their layout.
pub(super) struct Scene {
    pub index: MarkerIndex,
    /// Left to right: the order of drops in a fan at any zoom.
    pins: Arc<Vec<Pin>>,
    /// Close-up layouts per zoom stop, computed once while the markers are the same.
    fans: FastMap<i32, Rc<Vec<Group>>>,
    /// A stop's draft until the background is ready.
    draft: Option<(i32, Rc<Vec<Group>>)>,
    /// Layouts of the previous markers: the draft after a filter change comes from them.
    was: FastMap<i32, Rc<Vec<Group>>>,
    /// Far groups by level, already in draw order.
    far: Vec<Rc<Vec<Group>>>,
    /// Marker looks by index: building them every frame is slow.
    faces: Vec<Option<Face>>,
}

/// What makes a marker look different from others.
#[derive(Clone, Copy)]
struct Face {
    far: LookId,
    near: LookId,
    size: f64,
    found: bool,
}

impl Face {
    fn new(tracker: &Tracker, icons: &Icons, i: usize) -> Self {
        let marker = tracker.marker(i);
        let found = tracker.status(i).found();
        let category = tracker.categories.index(tracker.icon_category(i));
        let look = |zoom: f64| {
            icons.look(Look {
                category,
                picture: near_picture(tracker, i, zoom).map(String::from),
                own: Look::own(marker.look.as_ref()),
                count: None,
                found,
                missable: marker.until.is_some() && !found,
                favorite: tracker.is_favorite(i),
            })
        };
        Self {
            far: look(0.0),
            near: look(f64::MAX),
            size: f64::from(icons.scale(category)),
            found,
        }
    }
}

impl Scene {
    pub fn empty() -> Self {
        Self {
            index: MarkerIndex::new([(0, (), [0.0; 2])][..0].iter().copied()),
            pins: Arc::default(),
            fans: FastMap::default(),
            draft: None,
            was: FastMap::default(),
            far: vec![],
            faces: vec![],
        }
    }

    pub fn new(tracker: &Tracker, icons: &Icons) -> Self {
        let index = MarkerIndex::new(tracker.shown().map(|i| {
            let marker = tracker.marker(i);
            let kind = (tracker.icon_category(i), tracker.status(i).found());
            (i, kind, [marker.pos[0], marker.pos[2]])
        }));
        let mut faces = vec![None; tracker.count()];
        for i in tracker.shown() {
            faces[i] = Some(Face::new(tracker, icons, i));
        }
        let pins = tracker.shown().map(|i| {
            let pos = tracker.marker(i).pos;
            Pin {
                id: i,
                pos: [pos[0], pos[2]],
                size: faces[i].map_or(1.0, |face| face.size),
            }
        });
        let mut pins: Vec<Pin> = pins.collect();
        let id = |pin: &Pin| &tracker.marker(pin.id).id;
        pins.sort_by(|a, b| {
            let x = a.pos[0].total_cmp(&b.pos[0]);
            x.then_with(|| id(a).cmp(id(b)))
        });
        let far = (0..=GROUP_LEVELS).map(|level| Rc::new(in_order(&index, level, &faces)));
        Self {
            far: far.collect(),
            index,
            pins: Arc::new(pins),
            fans: FastMap::default(),
            draft: None,
            was: FastMap::default(),
            faces,
        }
    }

    /// Layouts of the previous markers still fit if only marks changed.
    pub fn keep_fans(&mut self, old: &Self) -> bool {
        let same = *self.pins == *old.pins;
        if same {
            self.pins = old.pins.clone();
            self.fans = old.fans.clone();
            self.draft = old.draft.clone();
        }
        let ready = old.fans.contains_key(&fans::stop(UNGROUPED_ZOOM));
        if !same && ready {
            self.was = old.fans.clone();
        } else {
            self.was = old.was.clone();
        }
        same
    }

    /// Marker indices changed: the old layouts are about other markers.
    pub fn forget(&mut self) {
        self.was.clear();
        self.draft = None;
    }

    /// The layout of a stop, or a draft until the background computes it. The first value tells one
    /// layout from another.
    fn fans(&mut self, stop: i32) -> (i32, Rc<Vec<Group>>) {
        if let Some(fans) = self.fans.get(&stop) {
            return (stop, fans.clone());
        }
        if self.pins.len() <= FEW {
            let mut layout = fans::Layout::new(self.pins.clone());
            let stops = fans::stop(UNGROUPED_ZOOM)..=fans::stop(MAX_ZOOM);
            let groups = |stop| Rc::new(to_groups(layout.at(fans::stop_zoom(stop))));
            let groups = stops.clone().rev().map(groups);
            self.fans = stops.rev().zip(groups).collect();
            return (stop, self.fans.get(&stop).cloned().unwrap_or_default());
        }
        if self.draft.as_ref().is_none_or(|(other, _)| *other != stop) {
            let draft = match self.was.get(&stop) {
                Some(was) => redraw(was, &self.pins),
                None => to_groups(fans::draft(&self.pins, fans::stop_zoom(stop))),
            };
            self.draft = Some((stop, Rc::new(draft)));
        }
        let draft = self.draft.as_ref().map(|(_, draft)| draft.clone());
        (stop - DRAFTS, draft.unwrap_or_default())
    }

    /// Smallest zoom above the current one at which these markers are no longer one number.
    pub fn split_zoom(&self, place: [f64; 2], markers: &[usize], zoom: f64) -> Option<f64> {
        let ours: Vec<Pin> = self
            .pins
            .iter()
            .filter(|pin| markers.contains(&pin.id))
            .copied()
            .collect();
        let apart = |pin: &Pin| super::distance(pin.pos, place);
        let spread = 2.0 * ours.iter().map(apart).fold(0.0, f64::max);
        let far = (1..MarkerIndex::level(zoom)).rev().find(|&level| {
            let near = self.index.near(level, place, spread + 1.0);
            let ours = near
                .iter()
                .filter(|n| n.markers.iter().any(|i| markers.contains(i)));
            ours.count() > 1
        });
        if let Some(level) = far {
            return Some(UNGROUPED_ZOOM / f64::from(1u32 << level));
        }
        // They lie on one point: closer up there are only
        // rings, and a fan shows them from here too.
        if ours.len() > fans::MOST && spread * MAX_ZOOM <= 2.0 * fans::SAME {
            return None;
        }
        // Up close the number is already visible at the current stop.
        let first = fans::stop(zoom.max(UNGROUPED_ZOOM)) + i32::from(zoom >= UNGROUPED_ZOOM);
        let whole = |group: &Group| markers.iter().all(|i| group.items.contains(i));
        self.nearest_stop(place, spread, first, |groups| !groups.iter().any(whole))
    }

    /// Smallest close-up zoom at which the marker stands
    /// as its own drop, not a circle or in a number.
    pub fn drop_zoom(&self, i: usize) -> Option<f64> {
        let place = self.pins.iter().find(|pin| pin.id == i)?.pos;
        let own = |group: &Group| group.items[..] == [i] && group.drop.length > 0.0;
        let first = fans::stop(UNGROUPED_ZOOM);
        self.nearest_stop(place, 0.0, first, |groups| groups.iter().any(own))
    }

    /// The first stop from `first` where `good`; closer up it doesn't go away.
    fn nearest_stop(
        &self,
        place: [f64; 2],
        spread: f64,
        first: i32,
        good: impl Fn(&[Group]) -> bool,
    ) -> Option<f64> {
        let stops = first..=fans::stop(MAX_ZOOM);
        let mut found = None;
        if stops.clone().all(|stop| self.fans.contains_key(&stop)) {
            found = stops.clone().find(|stop| good(&self.fans[stop]));
        } else {
            // The background isn't ready: the nearby markers are enough.
            let reach = CROWD / fans::stop_zoom(first) + spread;
            let near = |pin: &&Pin| super::distance(pin.pos, place) < reach;
            let pins = self.pins.iter().filter(near).copied().collect();
            let mut layout = fans::Layout::new(Arc::new(pins));
            for stop in stops.rev() {
                if !good(&to_groups(layout.at(fans::stop_zoom(stop)))) {
                    break;
                }
                found = Some(stop);
            }
        }
        found.map(fans::stop_zoom)
    }
}

/// One marker or a number.
struct Group {
    pos: [f64; 2],
    items: Arc<[usize]>,
    /// The drop up close; far circles take their size from their marker.
    drop: Drop,
}

impl From<fans::Fan> for Group {
    fn from(fan: fans::Fan) -> Self {
        Self {
            pos: fan.pos,
            items: fan.items.into(),
            drop: Drop {
                angle: fan.angle as f32,
                length: fan.length as f32,
                radius: fan.radius as f32,
            },
        }
    }
}

fn to_groups(fans: Vec<fans::Fan>) -> Vec<Group> {
    fans.into_iter().map(Group::from).collect()
}

/// The old layout without markers that are gone. New ones show at once, as circles.
fn redraw(was: &[Group], pins: &[Pin]) -> Vec<Group> {
    let mut fresh: FastMap<usize, &Pin> = pins.iter().map(|pin| (pin.id, pin)).collect();
    let mut groups = vec![];
    for group in was {
        let left = group.items.iter().copied();
        let left: Vec<usize> = left.filter(|i| fresh.contains_key(i)).collect();
        // The last one of a number becomes a circle at its own place.
        if left.is_empty() || left.len() == 1 && group.heap() {
            continue;
        }
        for i in &left {
            fresh.remove(i);
        }
        groups.push(Group {
            pos: group.pos,
            items: left.into(),
            drop: group.drop,
        });
    }
    let mut fresh: Vec<&Pin> = fresh.into_values().collect();
    fresh.sort_unstable_by_key(|pin| pin.id);
    groups.extend(fresh.into_iter().map(|pin| Group {
        pos: pin.pos,
        items: [pin.id].into(),
        drop: Drop {
            radius: (FAR * pin.size) as f32,
            ..Drop::default()
        },
    }));
    groups
}

/// Groups of a level: lower ones last, numbers over singles.
fn in_order(index: &MarkerIndex, level: usize, faces: &[Option<Face>]) -> Vec<Group> {
    let everywhere = [[f64::MIN; 2], [f64::MAX; 2]];
    let mut groups: Vec<_> = index.visible(level, everywhere).collect();
    groups.sort_by_cached_key(|(pos, items)| {
        let first = items[0];
        let face = faces[first];
        (
            items.len() > 1,
            face.map(|face| (face.size * 100.0) as u32),
            face.map(|face| !face.found),
            (pos[1] * 100.0) as i64,
            first,
        )
    });
    let group = |(pos, items): ([f64; 2], &[usize])| Group {
        pos,
        items: items.into(),
        drop: Drop::default(),
    };
    groups.into_iter().map(group).collect()
}

/// Groups on screen: their indices among all.
#[derive(Default)]
struct Visible {
    all: Rc<Vec<Group>>,
    shown: Vec<usize>,
}

impl Visible {
    fn new(all: Rc<Vec<Group>>, [min, max]: [[f64; 2]; 2]) -> Self {
        let inside = |pos: [f64; 2]| (0..2).all(|i| (min[i]..=max[i]).contains(&pos[i]));
        let shown = all
            .iter()
            .enumerate()
            .filter(|(_, group)| inside(group.pos));
        Self {
            shown: shown.map(|(n, _)| n).collect(),
            all,
        }
    }

    fn iter(&self) -> impl Iterator<Item = &Group> {
        self.shown.iter().map(|&n| &self.all[n])
    }
}

impl Group {
    /// Shown as a number.
    fn heap(&self) -> bool {
        self.items.len() > 1
    }

    fn key(&self) -> Key {
        Key::Heap(self.items.iter().copied().min().unwrap_or_default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Marker(usize),
    /// A number, named by the first of its markers.
    Heap(usize),
}

/// Where and how a drop is drawn. Position on the map, sizes in screen points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    pos: [f64; 2],
    drop: Drop,
    alpha: f32,
}

impl Spot {
    /// Rectangle on the map that the image and its badges stay within.
    fn bounds(&self, camera: &Camera) -> [[f32; 2]; 2] {
        let tip = camera.to_screen(self.pos).map(|v| v as f32);
        let head = self.drop.head();
        let around = self.drop.radius * 1.2 + 3.0;
        let min = [0, 1].map(|i| tip[i] + (head[i] - around).min(-3.0));
        let max = [0, 1].map(|i| tip[i] + (head[i] + around).max(3.0));
        [min, max]
    }
}

/// What is drawn where now, and where it's heading.
#[derive(Default)]
pub(super) struct Motion {
    /// Position and the frame number it was last seen in.
    spots: FastMap<Key, (Spot, u64)>,
    /// Those no longer on the map: they fade while moving into their number.
    leaving: FastMap<Key, (Spot, Arc<[usize]>)>,
    /// Last frame's groups, and the zoom and markers they came from.
    before: Visible,
    state: Option<(bool, i32, u64)>,
    frame: u64,
    last: Option<Instant>,
    share: f64,
    moving: bool,
    /// Too many markers: they jump into place.
    off: bool,
    /// The selected marker's place in its fan.
    chosen: Option<Spot>,
}

impl Motion {
    pub fn begin_frame(&mut self) {
        let passed = self.last.map_or(0.0, |last| last.elapsed().as_secs_f64());
        self.last = Some(Instant::now());
        self.share = 1.0 - (-EASE * passed.min(0.05)).exp();
        self.frame += 1;
        self.moving = false;
        if self.spots.len() > 4000 {
            let frame = self.frame;
            self.spots.retain(|_, (_, seen)| frame - *seen < 60);
        }
    }

    #[cfg(test)]
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    fn on_screen(&self, key: Key) -> Option<Spot> {
        let (spot, seen) = self.spots.get(&key)?;
        (self.frame - seen <= 2).then_some(*spot)
    }

    /// Moves a marker towards `to`. The second value: it's already there.
    fn ease(&mut self, key: Key, to: Spot, zoom: f64) -> (Spot, bool) {
        if self.off {
            return (to, true);
        }
        let Some(from) = self.on_screen(key) else {
            self.spots.insert(key, (to, self.frame));
            return (to, true);
        };
        let mut still = true;
        let mut step = |from: f64, to: f64, near: f64| {
            if (to - from).abs() <= near {
                return to;
            }
            still = false;
            from + (to - from) * self.share
        };
        let pos = [0, 1].map(|i| step(from.pos[i], to.pos[i], 0.3 / zoom));
        let mut size =
            |from: f32, to: f32, near: f64| step(f64::from(from), f64::from(to), near) as f32;
        let spot = Spot {
            pos,
            drop: Drop {
                angle: size(from.drop.angle, to.drop.angle, 0.01),
                length: size(from.drop.length, to.drop.length, 0.2),
                radius: size(from.drop.radius, to.drop.radius, 0.2),
            },
            alpha: size(from.alpha, to.alpha, 0.02),
        };
        self.moving |= !still;
        self.spots.insert(key, (spot, self.frame));
        (spot, still)
    }

    /// Groups changed: drops come out of the old number, the gone ones fade.
    fn regroup(&mut self, now: &Visible) {
        let mut from: FastMap<usize, Spot> = FastMap::default();
        let mut heaps: FastMap<Key, Arc<[usize]>> = FastMap::default();
        for group in self.before.iter().filter(|g| g.heap()) {
            if let Some(spot) = self.on_screen(group.key()) {
                from.extend(group.items.iter().map(|&i| (i, spot)));
            }
            heaps.insert(group.key(), group.items.clone());
        }
        let small = |spot: Spot, pos: [f64; 2]| Spot {
            pos,
            drop: Drop {
                angle: 0.0,
                length: spot.drop.length,
                radius: spot.drop.radius * 0.6,
            },
            alpha: 0.5,
        };
        let mut keys: FastMap<Key, ()> = FastMap::default();
        let mut into: FastMap<Key, [f64; 2]> = FastMap::default();
        let mut appear = vec![];
        for group in now.iter() {
            if group.heap() {
                keys.insert(group.key(), ());
                into.extend(group.items.iter().map(|&i| (Key::Marker(i), group.pos)));
                let seen = |i: &usize| {
                    let marker = || self.on_screen(Key::Marker(*i));
                    from.get(i).copied().or_else(marker)
                };
                if let Some(spot) = group.items.iter().find_map(seen) {
                    appear.push((group.key(), small(spot, group.pos)));
                }
            } else {
                for i in &*group.items {
                    keys.insert(Key::Marker(*i), ());
                    if let Some(&spot) = from.get(i) {
                        appear.push((Key::Marker(*i), small(spot, spot.pos)));
                    }
                }
            }
        }
        for (key, spot) in appear {
            if self.on_screen(key).is_none() {
                self.spots.insert(key, (spot, self.frame - 1));
            }
        }
        for (&key, &(spot, seen)) in &self.spots {
            if keys.contains_key(&key) || self.frame - seen > 2 {
                continue;
            }
            let mut to = into.get(&key).map_or(spot, |&pos| small(spot, pos));
            to.alpha = 0.0;
            let items = match key {
                Key::Marker(i) => [i].into(),
                Key::Heap(_) => heaps.get(&key).cloned().unwrap_or_default(),
            };
            if !items.is_empty() {
                self.leaving.entry(key).or_insert((to, items));
            }
        }
        self.leaving.retain(|key, _| !keys.contains_key(key));
    }
}

/// A marker ready to draw.
struct Mark {
    spot: Spot,
    /// Standing still: drawn as one ready image.
    still: bool,
    look: LookId,
    count: Option<usize>,
    ring: bool,
}

impl MapView {
    /// Lays out markers in the background for every zoom stop, closest first: each
    /// depends on the one before. Starts early, while drops are still far off.
    fn prepare_fans(&mut self, cx: &mut Context<Self>) {
        if self.fans_task.is_some()
            || self.ungrouped
            || self.scene.pins.len() <= FEW
            || self.camera.zoom * AHEAD < UNGROUPED_ZOOM
            || self.scene.fans.contains_key(&fans::stop(UNGROUPED_ZOOM))
        {
            return;
        }
        let ours = self.scene.pins.clone();
        self.fans_task = Some(cx.spawn(async move |this, cx| {
            let mut layout = fans::Layout::new(ours.clone());
            for stop in (fans::stop(UNGROUPED_ZOOM)..=fans::stop(MAX_ZOOM)).rev() {
                let work = cx.background_executor().spawn(async move {
                    let groups = to_groups(layout.at(fans::stop_zoom(stop)));
                    (layout, groups)
                });
                let groups;
                (layout, groups) = work.await;
                let kept = this.update(cx, |this, cx| {
                    let same = Arc::ptr_eq(&this.scene.pins, &ours);
                    if same {
                        this.scene.fans.insert(stop, Rc::new(groups));
                        if this.is_near() && fans::stop(this.camera.zoom) == stop {
                            cx.notify();
                        }
                    }
                    same
                });
                if !kept.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    pub(super) fn is_near(&self) -> bool {
        self.camera.zoom >= UNGROUPED_ZOOM && !self.ungrouped
    }

    /// Head radius of a normal marker at the current zoom.
    pub(super) fn head(&self) -> f64 {
        if self.is_near() {
            HEAD * fans::growth(self.camera.zoom)
        } else {
            FAR
        }
    }

    /// Visible groups: lower ones last, far numbers over singles.
    /// The second value tells one layout from another.
    fn groups(&mut self) -> (Visible, i32) {
        let camera = self.camera;
        if self.is_near() {
            let (stop, fans) = self.scene.fans(fans::stop(camera.zoom));
            let [width, height] = camera.viewport;
            // The head is above the tip, so there's more margin below.
            let corner = [width + MARGIN, height + 2.0 * MARGIN];
            let area = [[-MARGIN; 2], corner].map(|p| camera.to_world(p));
            return (Visible::new(fans, area), stop);
        }
        let level = if self.ungrouped {
            0
        } else {
            MarkerIndex::level(camera.zoom).max(1)
        };
        let far = self.scene.far.get(level).cloned().unwrap_or_default();
        let shown = Visible::new(far, camera.visible(2.0 * FAR_HEAP));
        (shown, level as i32)
    }

    /// Place of a marker or number.
    fn place(&self, tracker: &Tracker, group: &Group) -> Spot {
        let radius = if group.heap() {
            FAR_HEAP
        } else {
            FAR * self.face(tracker, group.items[0]).size
        };
        let drop = if self.is_near() {
            group.drop
        } else {
            Drop {
                radius: radius as f32,
                ..Drop::default()
            }
        };
        Spot {
            pos: group.pos,
            drop,
            alpha: 1.0,
        }
    }

    /// A marker on its own, with its tip on its point.
    fn upright(&self, tracker: &Tracker, i: usize) -> Spot {
        let near = self.is_near();
        let radius = if near {
            self.head() * self.face(tracker, i).size
        } else {
            FAR * 1.2
        };
        let pos = tracker.marker(i).pos;
        Spot {
            pos: [pos[0], pos[2]],
            drop: Drop {
                angle: 0.0,
                length: if near { (radius * TAIL) as f32 } else { 0.0 },
                radius: radius as f32,
            },
            alpha: 1.0,
        }
    }

    fn chosen(&self, tracker: &Tracker, i: usize, mut spot: Spot) -> Spot {
        if tracker.active_marker() == Some(i) {
            spot.drop.length *= CHOSEN as f32;
            spot.drop.radius *= CHOSEN as f32;
        }
        spot
    }

    /// Filtered-out markers aren't in the layout, but
    /// the selected one or a quest step shows anyway.
    fn face(&self, tracker: &Tracker, i: usize) -> Face {
        let face = self.scene.faces.get(i).copied().flatten();
        face.unwrap_or_else(|| Face::new(tracker, &self.icons, i))
    }

    fn mark(&self, tracker: &Tracker, i: usize, spot: Spot, still: bool, ring: bool) -> Mark {
        let far = spot.drop.length < spot.drop.radius * 0.7;
        let face = self.face(tracker, i);
        let look = if far { face.far } else { face.near };
        let faded = if face.found && !ring { FOUND } else { 1.0 };
        Mark {
            spot: Spot {
                alpha: spot.alpha * faded,
                ..spot
            },
            still,
            look,
            count: None,
            ring,
        }
    }

    fn heap_mark(&self, tracker: &Tracker, items: &[usize], spot: Spot, still: bool) -> Mark {
        let category = |i: usize| tracker.icon_category(i);
        let mixed = items.iter().any(|&i| category(i) != category(items[0]));
        let found = items.iter().all(|&i| self.face(tracker, i).found);
        let look = self.icons.look(Look {
            category: tracker
                .categories
                .index(category(items[0]))
                .filter(|_| !mixed),
            count: Some(mixed),
            ..Look::default()
        });
        Mark {
            spot: Spot {
                alpha: spot.alpha * if found { FOUND_HEAP } else { 1.0 },
                ..spot
            },
            still,
            look,
            count: Some(items.len()),
            ring: false,
        }
    }

    /// Markers drawn separately over the rest: line ends and quest steps.
    fn apart(&self, tracker: &Tracker) -> HashSet<usize> {
        let mut apart = HashSet::new();
        if let Some((from, to)) = self.links(tracker) {
            apart.insert(from);
            apart.extend(to);
        }
        apart.extend(self.step_marks(tracker).into_iter().map(|(_, i, _)| i));
        apart
    }

    /// `old`: the previous map during a switch, it just fades.
    pub(super) fn paint_markers(&mut self, old: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.icons.trim();
        if !old {
            self.prepare_fans(cx);
        }
        let entity = self.tracker.clone();
        let tracker = entity.read(cx);
        let (groups, level) = self.groups();
        let near = self.is_near();
        let zoom = self.camera.zoom;
        // The ungrouped benchmark draws thousands of markers, smoothness doesn't matter there.
        let plain = old || self.ungrouped;
        let mut marks = vec![];
        if plain {
            for group in groups.iter() {
                if group.heap() && !self.ungrouped {
                    let spot = self.place(tracker, group);
                    marks.push(self.heap_mark(tracker, &group.items, spot, true));
                    continue;
                }
                let spot = self.place(tracker, group);
                marks.push(self.mark(tracker, group.items[0], spot, true, false));
            }
            self.paint_marks(&marks, window, cx);
            self.compose_icons(cx);
            self.keep_moving(window);
            return;
        }

        let state = (near, level, self.revision);
        if self.motion.state != Some(state) {
            let mut motion = std::mem::take(&mut self.motion);
            let off = groups.shown.len() > MANY;
            if off {
                motion.spots.clear();
                motion.leaving.clear();
            } else if motion.state.is_some() && !motion.off {
                motion.regroup(&groups);
            }
            motion.off = off;
            motion.state = Some(state);
            self.motion = motion;
        }

        self.drawn.clear();
        self.motion.chosen = None;
        let selected = tracker.active_marker();
        let mut apart = self.apart(tracker);
        // The opened heap is drawn separately.
        if let Some(fan) = &self.fan {
            apart.extend(fan.members.iter().filter_map(|id| tracker.index_of(id)));
        }
        let leaving: Vec<_> = self.motion.leaving.drain().collect();
        for (key, (to, items)) in leaving {
            let hidden = |i: &usize| apart.contains(i) || Some(*i) == selected;
            if items.iter().any(hidden) {
                continue;
            }
            let (spot, still) = self.motion.ease(key, to, zoom);
            if spot.alpha < 0.04 {
                self.motion.spots.remove(&key);
                continue;
            }
            marks.push(match key {
                Key::Marker(i) => self.mark(tracker, i, spot, still, false),
                Key::Heap(_) => self.heap_mark(tracker, &items, spot, still),
            });
            self.motion.leaving.insert(key, (to, items));
        }
        for group in groups.iter() {
            if group.heap() {
                if self.fan.is_some() && group.items.iter().all(|i| apart.contains(i)) {
                    continue;
                }
                let to = self.place(tracker, group);
                let (spot, still) = self.motion.ease(group.key(), to, zoom);
                self.note(spot, Hit::Group(group.pos, group.items.clone()));
                marks.push(self.heap_mark(tracker, &group.items, spot, still));
                continue;
            }
            let i = group.items[0];
            if apart.contains(&i) {
                continue;
            }
            let to = self.place(tracker, group);
            if selected == Some(i) {
                self.motion.chosen = Some(to);
                continue;
            }
            let (spot, still) = self.motion.ease(Key::Marker(i), to, zoom);
            self.note(spot, Hit::Marker(i));
            marks.push(self.mark(tracker, i, spot, still, false));
        }
        self.paint_marks(&marks, window, cx);
        self.motion.before = groups;
        self.compose_icons(cx);
        self.keep_moving(window);
    }

    /// Composes in the background the icons the frame had no time
    /// for. Their markers ask for the next frame themselves.
    fn compose_icons(&self, cx: &mut Context<Self>) {
        let mut jobs = self.icons.take_jobs();
        while !jobs.is_empty() {
            let part = jobs.split_off(jobs.len().saturating_sub(JOBS));
            let work = async move { part.into_iter().map(Job::run).collect() };
            let work = cx.background_spawn(work);
            let icons = self.icons.clone();
            cx.spawn(async move |_, _| icons.finish(work.await))
                .detach();
        }
    }

    fn keep_moving(&self, window: &Window) {
        if self.motion.moving {
            window.request_animation_frame();
        }
    }

    /// Remembers a drawn head: a click hits what is visible.
    fn note(&mut self, spot: Spot, hit: Hit) {
        let [x, y] = self.camera.to_screen(spot.pos);
        let head = spot.drop.head().map(f64::from);
        self.drawn
            .push(([x + head[0], y + head[1]], f64::from(spot.drop.radius), hit));
    }

    /// Draws markers apart from the groups, each at its place. Returns head centres and radii.
    pub(super) fn paint_apart(
        &mut self,
        markers: &[usize],
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<([f64; 2], f64)> {
        let entity = self.tracker.clone();
        let mut heads = vec![];
        for &i in markers {
            let tracker = entity.read(cx);
            let to = self.chosen(tracker, i, self.upright(tracker, i));
            heads.push(self.paint_eased(i, to, window, cx));
        }
        self.keep_moving(window);
        heads
    }

    /// The selected one, line ends and quest steps show fully, even if found.
    fn paint_eased(
        &mut self,
        i: usize,
        to: Spot,
        window: &mut Window,
        cx: &mut App,
    ) -> ([f64; 2], f64) {
        let zoom = self.camera.zoom;
        let (spot, still) = self.motion.ease(Key::Marker(i), to, zoom);
        self.note(spot, Hit::Marker(i));
        let tracker = self.tracker.read(cx);
        let ring = tracker.active_marker() == Some(i);
        let mut mark = self.mark(tracker, i, spot, still, ring);
        mark.spot = spot;
        self.motion.moving |= !self.paint_mark(&mark, window, cx);
        let drawn = self.drawn.last();
        drawn.map_or(([0.0; 2], 0.0), |drawn| (drawn.0, drawn.1))
    }

    /// The selected one is always on top, even if hidden by a filter or inside a number.
    pub(super) fn paint_chosen(&mut self, window: &mut Window, cx: &mut App) {
        let entity = self.tracker.clone();
        let tracker = entity.read(cx);
        let Some(i) = tracker.active_marker() else {
            return;
        };
        let marker = tracker.marker(i);
        let mut fan = self.fan.iter().chain(&self.closing);
        if marker.layer != self.layer
            || fan.any(|fan| fan.members.contains(&marker.id))
            || self.apart(tracker).contains(&i)
        {
            return;
        }
        let place = self.motion.chosen;
        let place = place.unwrap_or_else(|| self.upright(tracker, i));
        let to = self.chosen(tracker, i, place);
        self.paint_eased(i, to, window, cx);
        self.keep_moving(window);
    }

    /// A round marker of the opened heap; found ones show better here than on the map.
    pub(super) fn paint_disc(
        &self,
        i: usize,
        center: [f64; 2],
        radius: f64,
        window: &mut Window,
        cx: &mut App,
    ) {
        let tracker = self.tracker.read(cx);
        let face = self.face(tracker, i);
        let ring = tracker.active_marker() == Some(i);
        let mark = Mark {
            spot: Spot {
                pos: self.camera.to_world(center),
                drop: Drop {
                    angle: 0.0,
                    length: 0.0,
                    radius: radius as f32,
                },
                alpha: if face.found && !ring { FOUND_HEAP } else { 1.0 },
            },
            still: true,
            look: face.near,
            count: None,
            ring,
        };
        if !self.paint_mark(&mark, window, cx) {
            window.request_animation_frame();
        }
    }

    /// Draws markers bottom to top, spread over layers. Groups are picked with a margin beyond the
    /// window edge: movement needs it, but there's nothing to draw there.
    fn paint_marks(&mut self, marks: &[Mark], window: &mut Window, cx: &mut App) {
        let mut layers = Layers::new(self.camera.viewport);
        // Marker indices per layer; a number's image and digits are separate.
        let mut order: Vec<Vec<(usize, bool)>> = vec![];
        let mut add = |layer: usize, item| {
            if order.len() <= layer {
                order.resize_with(layer + 1, Vec::new);
            }
            order[layer].push(item);
        };
        for (n, mark) in marks.iter().enumerate() {
            let bounds = mark.spot.bounds(&self.camera);
            let Some(layer) = layers.put(bounds) else {
                continue;
            };
            add(layer, (n, false));
            if mark.count.is_some()
                && let Some(layer) = layers.put(bounds)
            {
                add(layer, (n, true));
            }
        }
        let mut late = vec![];
        for layer in order {
            window.paint_layer(|window| {
                paint_late(&mut late, window);
                for (n, text) in layer {
                    if text {
                        self.paint_count(&marks[n], window, cx);
                    } else {
                        self.motion.moving |= !self.paint_body(&marks[n], &mut late, window, cx);
                    }
                }
            });
        }
        paint_late(&mut late, window);
    }

    /// One marker over what's already drawn. `false`:
    /// the image isn't ready, another frame is needed.
    fn paint_mark(&self, mark: &Mark, window: &mut Window, cx: &mut App) -> bool {
        let mut late = vec![];
        let ring = !mark.ring || {
            let (tip, _) = self.stand(mark, window);
            self.paint_icon(mark, Part::Ring, mark.spot.drop, 1.0, (tip, 1.0), window)
        };
        let ready = window.paint_layer(|window| self.paint_body(mark, &mut late, window, cx));
        paint_late(&mut late, window);
        self.paint_count(mark, window, cx);
        ring && ready
    }

    /// Tip and head centre in the window.
    fn stand(&self, mark: &Mark, window: &Window) -> (Point<Pixels>, Point<Pixels>) {
        let scale = window.scale_factor();
        let tip = self.to_window(self.camera.to_screen(mark.spot.pos));
        // On a whole pixel the image doesn't blur.
        let tip = tip.map(|v| px((f32::from(v) * scale).round() / scale));
        let [x, y] = mark.spot.drop.head();
        (tip, tip + point(px(x), px(y)))
    }

    /// The ready image scaled by `k`. `false`: there is none yet.
    fn paint_icon(
        &self,
        mark: &Mark,
        part: Part,
        drop: Drop,
        alpha: f32,
        (at, k): (Point<Pixels>, f32),
        window: &mut Window,
    ) -> bool {
        let scale = window.scale_factor();
        let pin = self.icons.pin(mark.look, part, drop, alpha, scale);
        let Some((image, [x, y, width, height])) = pin else {
            return false;
        };
        let corner = at + point(px(x * k), px(y * k));
        let bounds = Bounds::new(corner, size(px(width * k), px(height * k)));
        let painted = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
        debug_assert!(painted.is_ok(), "{painted:?}");
        true
    }

    /// A marker without digits, inside a layer: there order is only
    /// kept between shapes of one kind, so a face with no image waits
    /// for the next layer in `late`. `false`: another frame is needed.
    fn paint_body(
        &self,
        mark: &Mark,
        late: &mut Vec<(Point<Pixels>, f32, Hsla)>,
        window: &mut Window,
        cx: &App,
    ) -> bool {
        let Spot { drop, alpha, .. } = mark.spot;
        let (tip, head) = self.stand(mark, window);
        if mark.still && self.paint_icon(mark, Part::Whole, drop, alpha, (tip, 1.0), window) {
            return true;
        }
        let mut ready = !mark.still;
        // The normal-size image is simply stretched and opacity changes
        // in steps, so the ready images cover the whole motion.
        let usual = if drop.radius > fans::NEAR as f32 {
            HEAD
        } else {
            FAR
        } as f32;
        let face = Drop {
            angle: 0.0,
            length: 0.0,
            radius: usual,
        };
        let at = (head, drop.radius / usual);
        let rough = (alpha * 8.0).round() / 8.0;
        let color = self.icons.color(mark.look).opacity(alpha);
        let plain = hsla_of(ITEM_FACE).opacity(alpha);
        // A circle has a ready image of itself, a drop only of its face: lean and length vary.
        if drop.length <= drop.radius {
            if !self.paint_icon(mark, Part::Whole, face, rough, at, window) {
                // There can be thousands of these at once, hence one rectangle each.
                ready = false;
                let side = px(2.0 * drop.radius);
                window.paint_quad(quad(
                    Bounds::centered_at(head, size(side, side)),
                    side / 2.,
                    plain,
                    px(drop.radius * 0.24),
                    color,
                    BorderStyle::Solid,
                ));
            }
        } else {
            let faint = self.faint || alpha < 0.99;
            self.bodies.paint(head, drop, color, faint, window, cx);
            if !self.paint_icon(mark, Part::Face, face, rough, at, window) {
                ready = false;
                late.push((head, drop.radius * 0.8, plain));
            }
        }
        ready
    }

    fn paint_count(&self, mark: &Mark, window: &mut Window, cx: &mut App) {
        let Some(count) = mark.count else {
            return;
        };
        let Spot { drop, alpha, .. } = mark.spot;
        let (_, head) = self.stand(mark, window);
        let text = SharedString::from(count.to_string());
        let part = if count > 99 { 0.75 } else { 0.95 };
        let mut style = window.text_style();
        style.color = white().opacity(alpha);
        style.font_weight = FontWeight::SEMIBOLD;
        let run = style.to_run(text.len());
        let font = px((drop.radius * part).round());
        let line = window.text_system().shape_line(text, font, &[run], None);
        // Digits are about 0.7 of the font size tall, and the middle is set from that.
        let origin = head + point(-line.width() / 2., font * 0.35 - line.ascent);
        let height = line.ascent + line.descent;
        let painted = line.paint(origin, height, TextAlign::Left, None, window, cx);
        debug_assert!(painted.is_ok(), "{painted:?}");
    }
}

fn paint_late(late: &mut Vec<(Point<Pixels>, f32, Hsla)>, window: &mut Window) {
    for (head, radius, color) in late.drain(..) {
        paint_circle(head, radius, color, window);
    }
}

fn paint_circle(center: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    paint_ring(center, radius, radius, color, window);
}

/// A ring inward from `radius`; with width equal to the radius it's a disc.
pub(super) fn paint_ring(
    center: Point<Pixels>,
    radius: f32,
    width: f32,
    color: Hsla,
    window: &mut Window,
) {
    let side = px(2.0 * radius);
    let bounds = Bounds::centered_at(center, size(side, side));
    window.paint_quad(if width < radius {
        let line = BorderStyle::Solid;
        quad(
            bounds,
            side / 2.,
            transparent_black(),
            px(width),
            color,
            line,
        )
    } else {
        fill(bounds, color).corner_radii(side / 2.)
    });
}
