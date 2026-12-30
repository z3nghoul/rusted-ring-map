//! Markers up close: the tip of each drop sits exactly on its spot and crowded ones fan their heads
//! apart. A marker with no room for a drop stays a circle, as it looks from afar. Zoom stops are
//! computed from the closest-up one outwards, so zooming in never hides what was already visible.

use crate::map::{MAX_ZOOM, UNGROUPED_ZOOM};
use std::{
    cmp::Reverse,
    collections::HashMap,
    f64::consts::PI,
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

/// Radius of a normal head, in screen points.
pub const HEAD: f64 = 15.0;
/// How much smaller drops are at the first stop they appear on; full size at 100%.
/// 1.0 means the same size at any zoom.
const SMALLEST: f64 = 22.0 / 30.0;
/// Heads bigger than this belong to drops, smaller ones to circles.
pub const NEAR: f64 = 10.75;
/// How far the tip is from the head's centre, in head radii.
pub const TAIL: f64 = 1.45;
/// With more markers than this on almost one point, a numbered drop replaces them.
pub const MOST: usize = 5;
/// The last stop has no numbers, since you can't zoom in any further: drops stand in rings around
/// the point. This is the size of the first ring and how much each next one grows.
const RING: usize = 7;
const RINGS: usize = 6;
/// Radius of a numbered head.
pub const HEAP: f64 = HEAD * 1.12;
/// Radius of a circle and of a numbered circle: the same markers seen from afar.
pub const FAR: f64 = 7.5;
pub const FAR_HEAP: f64 = FAR * 1.4;
/// A number only collects markers this close to it: their circles nearly coincide even from afar,
/// and two neighbouring ones would half cover each other.
pub const SAME: f64 = 4.0;
/// Drops this close start out as a fan.
const REACH: f64 = 21.6;
/// Shortest drop in a fan, and the widest fan.
const LENGTH: f64 = 30.0;
const SPAN: f64 = 220.0 * PI / 180.0;
/// How far a drop may stretch to make room for neighbours. A fan of five takes as much.
const STRETCH: f64 = 1.6;
/// Tails that cross closer to the tip than this don't count as crossed.
const THIN: f64 = 1.5;
/// A drop never leans further from vertical than this.
const LEAN: f64 = 130.0 * PI / 180.0;
/// Rounds of pushing heads apart. More changes almost nothing.
const ROUNDS: usize = 24;
/// Neighbours are searched again every this many rounds, this many points beyond touching.
const REFRESH: usize = 4;
const SLACK: f64 = 8.0;
/// Touching drops lean away from each other. One gives way and becomes a circle if its head is
/// still closer than this share of the two radii.
const TOUCH: f64 = 0.6;

/// How many times crowded drops get another try, shrinking one per neighbourhood of this size.
const PASSES: usize = 80;
const CALM: f64 = 60.0;
/// Drops further than this from a crowded spot no longer move.
const ROOM: f64 = 150.0;

/// A marker on the layer. The list must be sorted left to right: that's the order within a fan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub id: usize,
    pub pos: [f64; 2],
    /// Size multiplier.
    pub size: f64,
}

/// The drop or circle of one marker or number.
#[derive(Clone, Debug, PartialEq)]
pub struct Fan {
    /// Tip: the marker's position, or the middle of the heap for a number.
    pub pos: [f64; 2],
    /// The marker, or for a number all of its markers, left to right.
    pub items: Vec<usize>,
    /// Lean from vertical, radians.
    pub angle: f64,
    /// Distance from tip to head centre (0 for a circle) and head radius, in screen points.
    pub length: f64,
    pub radius: f64,
}

/// Angle between neighbouring drops of a fan, and their length.
fn shape(count: usize) -> (f64, f64) {
    let half = HEAD + 1.0;
    let widest = SPAN / (count.max(2) - 1) as f64;
    let step = (2.0 * (half / LENGTH).min(1.0).asin()).min(widest);
    (step, (half / (step.min(PI) / 2.0).sin()).max(LENGTH))
}

/// Zoom in steps: fans must not change on every frame of a zoom.
pub fn stop(zoom: f64) -> i32 {
    (zoom.log2() * 4.0).round() as i32
}

pub fn stop_zoom(stop: i32) -> f64 {
    (f64::from(stop) / 4.0).exp2()
}

/// Drop size relative to normal, constant within a stop.
pub fn growth(zoom: f64) -> f64 {
    let first = stop(UNGROUPED_ZOOM);
    let part = f64::from(stop(zoom) - first) / f64::from(stop(1.0) - first);
    SMALLEST + (1.0 - SMALLEST) * part.clamp(0.0, 1.0)
}

/// Table with a fast hash for our own keys. The default hasher defends against crafted keys and
/// takes twice as long as the whole rest of the layout.
pub type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

#[derive(Default)]
pub struct FastHasher(u64);

impl Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(byte.into());
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// Grid for neighbour search.
struct Grid {
    cell: f64,
    cells: FastMap<(u64, u64), Vec<usize>>,
}

impl Grid {
    fn new(cell: f64) -> Self {
        Self {
            cell,
            cells: FastMap::default(),
        }
    }

    /// Offset by two billion cells so indices are never negative.
    fn key(&self, pos: [f64; 2]) -> (u64, u64) {
        let [x, y] = pos.map(|v| ((v / self.cell).floor() as i64 + (1 << 31)) as u64);
        (x, y)
    }

    fn add(&mut self, pos: [f64; 2], n: usize) {
        self.cells.entry(self.key(pos)).or_default().push(n);
    }

    fn around(&self, pos: [f64; 2]) -> impl Iterator<Item = usize> {
        let (x, y) = self.key(pos);
        (x - 1..=x + 1)
            .flat_map(move |x| (y - 1..=y + 1).map(move |y| (x, y)))
            .filter_map(|key| self.cells.get(&key))
            .flatten()
            .copied()
    }
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// A drop on screen while the layout is looking for its place.
#[derive(Clone, Copy)]
struct Drop {
    tip: [f64; 2],
    head: [f64; 2],
    radius: f64,
    /// A circle: it stays put and drops move around it.
    fixed: bool,
}

impl Drop {
    fn new(tip: [f64; 2], radius: f64) -> Self {
        let mut drop = Self {
            tip,
            head: tip,
            radius,
            fixed: false,
        };
        drop.lean(0.0, radius * TAIL);
        drop
    }

    fn lean(&mut self, angle: f64, length: f64) {
        let (sin, cos) = angle.sin_cos();
        self.head = [self.tip[0] + sin * length, self.tip[1] - cos * length];
    }

    /// Lean and length.
    fn shape(&self) -> (f64, f64) {
        let [x, y] = [0, 1].map(|i| self.head[i] - self.tip[i]);
        (x.atan2(-y), x.hypot(y))
    }

    /// Moves the head as far as the length and lean limits allow.
    fn push(&mut self, by: [f64; 2]) {
        if self.fixed {
            return;
        }
        self.head = [0, 1].map(|i| self.head[i] + by[i]);
        let (angle, length) = self.shape();
        let usual = self.radius * TAIL;
        self.lean(
            angle.clamp(-LEAN, LEAN),
            length.clamp(usual, usual * STRETCH),
        );
    }

    /// How far the two heads overlap.
    fn overlap(&self, other: &Self) -> f64 {
        self.radius + other.radius - distance(self.head, other.head)
    }

    /// Do the tails cross?
    fn crosses(&self, other: &Self) -> bool {
        let side = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
        };
        let sides = |a: &Self, b: &Self| {
            [b.tip, b.head].map(|p| side(a.tip, a.head, p) / distance(a.tip, a.head))
        };
        // Right at the tip the tail is thinner than a point, so a crossing there is invisible.
        let apart = |[tip, head]: [f64; 2]| tip * head < 0.0 && tip.abs() > THIN;
        apart(sides(self, other)) && apart(sides(other, self))
    }
}

/// Heaps of markers, each within `REACH` of its first one.
fn heaps(tips: &[[f64; 2]], items: &[usize]) -> Vec<Vec<usize>> {
    let mut grid = Grid::new(REACH);
    let mut heaps: Vec<Vec<usize>> = vec![];
    for &n in items {
        let apart = |&h: &usize| distance(tips[heaps[h][0]], tips[n]);
        let near = grid.around(tips[n]).filter(|h| apart(h) < REACH);
        match near.min_by(|a, b| apart(a).total_cmp(&apart(b))) {
            Some(h) => heaps[h].push(n),
            None => {
                grid.add(tips[n], heaps.len());
                heaps.push(vec![n]);
            }
        }
    }
    heaps
}

/// Starting fan of a heap, just wide enough to separate the heads. Markers on one point get the
/// full fan, ones already apart stand upright.
fn spread(heap: &[(usize, f64)], drops: &mut [Drop]) {
    let (step, long) = shape(heap.len());
    for part in [0.0, 0.25, 0.5, 0.75, 1.0] {
        for (n, &(i, size)) in heap.iter().enumerate() {
            let radius = HEAD * if part == 0.0 { size } else { 1.0 };
            let usual = radius * TAIL;
            drops[i].radius = radius;
            let turn = (n as f64 - (heap.len() as f64 - 1.0) / 2.0) * step;
            drops[i].lean(turn * part, usual + (long - usual) * part);
        }
        let clear = |(n, &(a, _)): (usize, &(usize, f64))| {
            let mut rest = heap[n + 1..].iter().map(|&(b, _)| (&drops[a], &drops[b]));
            rest.all(|(a, b)| a.overlap(b) <= 0.0 && !a.crosses(b))
        };
        if heap.iter().enumerate().all(clear) {
            break;
        }
    }
}

/// Pushes overlapping heads apart and returns the pairs that didn't get enough room.
fn settle(drops: &mut [Drop], rounds: usize) -> Vec<(usize, usize)> {
    let largest = drops.iter().map(|d| d.radius).fold(HEAD, f64::max);
    let reach = 2.0 * largest * TAIL * STRETCH;
    let mut pairs = vec![];
    for round in 0..rounds {
        if round % REFRESH == 0 {
            if round % (3 * REFRESH) == 0 {
                uncross(drops, reach);
            }
            pairs = near(drops, 2.0 * largest + SLACK);
        }
        let mut still = true;
        for &(a, b) in &pairs {
            let over = drops[a].overlap(&drops[b]);
            if over <= 0.01 {
                continue;
            }
            still = false;
            let apart = distance(drops[a].head, drops[b].head);
            let along = if apart > 0.01 {
                [0, 1].map(|i| (drops[b].head[i] - drops[a].head[i]) / apart)
            } else {
                [1.0, 0.0]
            };
            // A circle doesn't move, so the drop backs off for both.
            let alone = drops[a].fixed || drops[b].fixed;
            let share = if alone { over } else { over / 2.0 };
            drops[a].push(along.map(|v| -v * share));
            drops[b].push(along.map(|v| v * share));
        }
        if still {
            break;
        }
    }
    let tight = |&(a, b): &(usize, usize)| {
        let (a, b) = (&drops[a], &drops[b]);
        distance(a.head, b.head) < (a.radius + b.radius) * TOUCH
    };
    let mut bad: Vec<_> = near(drops, 2.0 * largest)
        .into_iter()
        .filter(tight)
        .collect();
    let crossed = near(drops, reach).into_iter();
    bad.extend(crossed.filter(|&(a, b)| drops[a].crosses(&drops[b])));
    // A drop would rather not cover a circle, but it may.
    bad.retain(|&(a, b)| !drops[a].fixed && !drops[b].fixed);
    bad
}

/// One marker or a number.
struct Unit {
    items: Vec<usize>,
    /// Circle instead of a drop.
    small: bool,
    /// Place in the rings: lean and length.
    ring: Option<(f64, f64)>,
}

/// Rings for this many markers on one point, farthest first so nearer heads cover their tails.
fn rings(count: usize) -> Vec<(f64, f64)> {
    let mut sizes = vec![RING];
    while sizes.iter().sum::<usize>() < count {
        sizes.push(sizes[sizes.len() - 1] + RINGS);
    }
    let room: usize = sizes.iter().sum();
    let mut places = vec![];
    let (mut left, mut above) = (count, room);
    for (ring, size) in sizes.iter().enumerate().rev() {
        // Spread so every ring is equally crowded.
        let here = (left * size).div_ceil(above).min(left);
        (left, above) = (left - here, above - size);
        let length = HEAD * TAIL * STRETCH + ring as f64 * (2.0 * HEAD + 1.0);
        let shift = if ring % 2 == 0 { 0.0 } else { 0.5 };
        let angle = |n: usize| 2.0 * PI * (n as f64 + shift) / here as f64;
        places.extend((0..here).map(|n| (angle(n), length)));
    }
    places
}

/// Lays markers out stop by stop. Zoom must decrease from call to call.
pub struct Layout {
    pins: Arc<Vec<Pin>>,
    /// Numbers from the previous, closer stop. Zooming out never splits them.
    numbers: Vec<Vec<usize>>,
    /// Markers that had no room for a drop even closer up.
    small: Vec<bool>,
    /// The layout is computed as if drops were normal size and the screen this many times smaller.
    growth: f64,
}

impl Layout {
    pub fn new(pins: Arc<Vec<Pin>>) -> Self {
        Self {
            numbers: vec![],
            small: vec![false; pins.len()],
            growth: 1.0,
            pins,
        }
    }

    /// Single markers and numbers. Up to five nearly coincident markers stay separate as
    /// long as a fan can hold them apart; the second list records that they are neighbours.
    fn units(&self, tips: &[[f64; 2]], last: bool) -> (Vec<Unit>, Vec<Vec<usize>>) {
        let mut heaps: Vec<Vec<usize>> = vec![];
        let same = SAME / self.growth;
        let mut grid = Grid::new(2.0 * same);
        let mut numbered = vec![false; tips.len()];
        for number in &self.numbers {
            for &i in number {
                numbered[i] = true;
            }
        }
        let alone = (0..tips.len()).filter(|&i| !numbered[i]).map(|i| vec![i]);
        for items in self.numbers.iter().cloned().chain(alone) {
            let place = middle(tips, &items);
            let join = grid.around(place).filter_map(|h| {
                let all = [&heaps[h][..], &items[..]].concat();
                let apart = distance(middle(tips, &heaps[h]), place);
                compact(tips, &all, same).then_some((apart, h, all))
            });
            match join.min_by(|a, b| a.0.total_cmp(&b.0)) {
                // The grid entry stays at the first centre: the new one is at most a cell away.
                Some((_, h, all)) => heaps[h] = all,
                None => {
                    grid.add(place, heaps.len());
                    heaps.push(items);
                }
            }
        }
        let (mut units, mut close) = (vec![], vec![]);
        for heap in heaps {
            let small = heap.iter().any(|&i| self.small[i]);
            if last && !small && heap.len() > MOST {
                let places = rings(heap.len());
                units.extend(heap.into_iter().zip(places).map(|(i, place)| Unit {
                    items: vec![i],
                    small: false,
                    ring: Some(place),
                }));
                continue;
            }
            // Circles on the same spot would cover each other.
            let number = heap.len() > MOST || small || heap.iter().any(|&i| numbered[i]);
            if heap.len() == 1 || number {
                units.push(Unit {
                    items: heap,
                    small,
                    ring: None,
                });
            } else {
                units.extend(heap.iter().map(|&i| Unit {
                    items: vec![i],
                    small: false,
                    ring: None,
                }));
                close.push(heap);
            }
        }
        (units, close)
    }

    pub fn at(&mut self, zoom: f64) -> Vec<Fan> {
        self.growth = growth(zoom);
        let zoom = zoom / self.growth;
        let last = stop(zoom) >= stop(MAX_ZOOM);
        let tips: Vec<[f64; 2]> = self
            .pins
            .iter()
            .map(|pin| pin.pos.map(|v| v * zoom))
            .collect();
        let (mut units, close) = self.units(&tips, last);
        let mut friends: FastMap<usize, usize> = FastMap::default();
        for (n, heap) in close.iter().enumerate() {
            friends.extend(heap.iter().map(|&i| (i, n)));
        }
        let mut drops: Vec<Drop> = units.iter().map(|unit| self.drop(unit, &tips)).collect();
        self.spread_all(&units, &tips, &mut drops);
        // First the whole map, then only the crowded places,
        // and at the end the whole map is checked again.
        let mut active: Option<Vec<usize>> = None;
        let mut rounds = ROUNDS;
        for _ in 0..PASSES {
            let bad = match &active {
                None => settle(&mut drops, rounds),
                Some(active) => {
                    let mut some: Vec<Drop> = active.iter().map(|&n| drops[n]).collect();
                    let bad = settle(&mut some, rounds);
                    for (&n, drop) in active.iter().zip(some) {
                        drops[n] = drop;
                    }
                    let bad = bad.into_iter().map(|(a, b)| (active[a], active[b]));
                    bad.collect()
                }
            };
            if bad.is_empty() {
                if active.is_none() {
                    break;
                }
                (active, rounds) = (None, 0);
                continue;
            }
            rounds = REFRESH;
            let mut troubled = Grid::new(ROOM);
            for &(a, b) in &bad {
                troubled.add(drops[a].tip, a);
                troubled.add(drops[b].tip, b);
            }
            let trouble: Vec<[f64; 2]> = drops.iter().map(|drop| drop.tip).collect();
            let mut tight = vec![0; units.len()];
            for (a, b) in bad {
                tight[a] += 1;
                tight[b] += 1;
            }
            let mut order: Vec<usize> = (0..units.len()).filter(|&n| tight[n] > 0).collect();
            // The most cramped give way first, large icons last.
            let size = |n: usize| (drops[n].radius * 100.0) as i64;
            order.sort_by_key(|&n| (Reverse(tight[n]), size(n), units[n].items[0]));
            // One per neighbourhood: that often makes enough room for the rest.
            let mut touched = Grid::new(CALM);
            let mut gone = vec![];
            for n in order {
                let tip = drops[n].tip;
                if touched
                    .around(tip)
                    .any(|o| distance(drops[o].tip, tip) < CALM)
                {
                    continue;
                }
                touched.add(tip, n);
                match friends.get(&units[n].items[0]) {
                    // The last stop has no numbers: use rings instead
                    // of a fan and the neighbours move aside.
                    Some(&heap) if last => {
                        for (&i, place) in close[heap].iter().zip(rings(close[heap].len())) {
                            if let Some(o) = units.iter().position(|unit| unit.items == [i]) {
                                units[o].ring = Some(place);
                                drops[o] = self.drop(&units[o], &tips);
                            }
                        }
                        continue;
                    }
                    // The fan didn't fit: nearly coincident markers become a number.
                    Some(&heap) if units[n].items.len() == 1 => {
                        let heap = &close[heap];
                        let same = |o: &usize| heap.contains(&units[*o].items[0]);
                        gone.extend((0..units.len()).filter(|o| *o != n && same(o)));
                        units[n].items.clone_from(heap);
                    }
                    _ => units[n].small = true,
                }
                drops[n] = self.drop(&units[n], &tips);
            }
            gone.sort_unstable();
            for n in gone.into_iter().rev() {
                units.remove(n);
                drops.remove(n);
            }
            let close_by = |tip: [f64; 2]| {
                let mut near = troubled.around(tip);
                near.any(|o| distance(trouble[o], tip) < ROOM)
            };
            let near = (0..units.len()).filter(|&n| close_by(drops[n].tip));
            active = Some(near.collect());
        }
        self.remember(&units);
        self.fans(units, &drops, zoom)
    }

    /// An upright drop or a circle.
    fn drop(&self, unit: &Unit, tips: &[[f64; 2]]) -> Drop {
        let tip = middle(tips, &unit.items);
        let one = unit.items.len() == 1;
        let size = self.pins[unit.items[0]].size;
        if let Some((angle, length)) = unit.ring {
            let mut drop = Drop::new(tip, HEAD);
            drop.lean(angle, length);
            drop.fixed = true;
            return drop;
        }
        match (unit.small, one) {
            (false, true) => Drop::new(tip, HEAD * size),
            (false, false) => Drop::new(tip, HEAP),
            (true, _) => Drop {
                tip,
                head: tip,
                radius: if one { FAR * size } else { FAR_HEAP } / self.growth,
                fixed: true,
            },
        }
    }

    /// Close drops start out as fans.
    fn spread_all(&self, units: &[Unit], tips: &[[f64; 2]], drops: &mut [Drop]) {
        let single = |unit: &Unit| !unit.small && unit.items.len() == 1 && unit.ring.is_none();
        let mut place: FastMap<usize, usize> = FastMap::default();
        for (n, unit) in units.iter().enumerate().filter(|(_, unit)| single(unit)) {
            place.insert(unit.items[0], n);
        }
        let mut items: Vec<usize> = place.keys().copied().collect();
        items.sort_unstable();
        for heap in heaps(tips, &items) {
            if heap.len() <= MOST {
                let heap: Vec<(usize, f64)> = heap
                    .iter()
                    .map(|i| (place[i], self.pins[*i].size))
                    .collect();
                spread(&heap, drops);
            }
        }
    }

    fn remember(&mut self, units: &[Unit]) {
        self.numbers.clear();
        for unit in units {
            if unit.items.len() > 1 {
                self.numbers.push(unit.items.clone());
            }
            for &i in &unit.items {
                self.small[i] |= unit.small;
            }
        }
    }

    fn fans(&self, units: Vec<Unit>, drops: &[Drop], zoom: f64) -> Vec<Fan> {
        let fan = |(unit, drop): (Unit, &Drop)| {
            let (angle, length) = drop.shape();
            let mut items = unit.items;
            items.sort_unstable();
            let pos = match items[..] {
                [i] => self.pins[i].pos,
                _ => drop.tip.map(|v| v / zoom),
            };
            let items = items.into_iter().map(|i| self.pins[i].id).collect();
            Fan {
                pos,
                items,
                angle: if unit.small { 0.0 } else { angle },
                length: length * self.growth,
                radius: drop.radius * self.growth,
            }
        };
        let mut fans: Vec<Fan> = units.into_iter().zip(drops).map(fan).collect();
        // Lower ones are drawn over upper ones and circles
        // over drops, or a head could hide a circle.
        fans.sort_by(|a, b| {
            let small = |fan: &Fan| fan.length == 0.0;
            small(a).cmp(&small(b)).then(a.pos[1].total_cmp(&b.pos[1]))
        });
        fans
    }
}

/// Quick stand-in until the background layout is ready:
/// circles in place, numbers for coincident markers.
pub fn draft(pins: &[Pin], zoom: f64) -> Vec<Fan> {
    let mut layout = Layout::new(Arc::new(pins.to_vec()));
    layout.small.fill(true);
    layout.at(zoom)
}

fn middle(tips: &[[f64; 2]], items: &[usize]) -> [f64; 2] {
    let sum = |axis: usize| items.iter().map(|&n| tips[n][axis]).sum::<f64>();
    [0, 1].map(|axis| sum(axis) / items.len() as f64)
}

/// Are all markers of the heap close to its middle?
fn compact(tips: &[[f64; 2]], items: &[usize], same: f64) -> bool {
    let place = middle(tips, items);
    items.iter().all(|&n| distance(tips[n], place) <= same)
}

/// Pairs with heads closer than `reach`.
fn near(drops: &[Drop], reach: f64) -> Vec<(usize, usize)> {
    let mut grid = Grid::new(reach);
    let mut pairs = vec![];
    for (i, drop) in drops.iter().enumerate() {
        let near = grid.around(drop.head);
        let near = near.filter(|&o| distance(drops[o].head, drop.head) < reach);
        pairs.extend(near.map(|o| (o, i)));
        grid.add(drop.head, i);
    }
    pairs
}

/// Crossed drops swap heads: same places, shorter tails.
fn uncross(drops: &mut [Drop], reach: f64) {
    for (a, b) in near(drops, reach) {
        if !drops[a].fixed && !drops[b].fixed && drops[a].crosses(&drops[b]) {
            let heads = [drops[a].head, drops[b].head];
            (drops[a].head, drops[b].head) = (heads[1], heads[0]);
            drops[a].push([0.0; 2]);
            drops[b].push([0.0; 2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins(places: &[[f64; 2]]) -> Vec<Pin> {
        let mut pins: Vec<Pin> = places
            .iter()
            .enumerate()
            .map(|(id, &pos)| Pin { id, pos, size: 1.0 })
            .collect();
        pins.sort_by(|a, b| a.pos[0].total_cmp(&b.pos[0]).then(a.id.cmp(&b.id)));
        pins
    }

    fn fans(pins: &[Pin], zoom: f64) -> Vec<Fan> {
        Layout::new(Arc::new(pins.to_vec())).at(zoom)
    }

    fn head(fan: &Fan, zoom: f64) -> [f64; 2] {
        let (sin, cos) = fan.angle.sin_cos();
        [
            fan.pos[0] * zoom + sin * fan.length,
            fan.pos[1] * zoom - cos * fan.length,
        ]
    }

    #[test]
    fn heads_of_one_fan_do_not_touch() {
        for count in 2..=MOST {
            let fans = fans(&pins(&vec![[100.0; 2]; count]), 1.0);
            assert_eq!(fans.len(), count);
            for (n, a) in fans.iter().enumerate() {
                for b in &fans[..n] {
                    let apart = distance(head(a, 1.0), head(b, 1.0));
                    assert!(apart >= 2.0 * HEAD, "{count}: {apart}");
                }
            }
            // A full fan: ordered left to right with even angles, as `shape` defines.
            let (step, length) = shape(count);
            for (n, fan) in fans.iter().enumerate() {
                assert_eq!(fan.items, [n]);
                let angle = (n as f64 - (count as f64 - 1.0) / 2.0) * step;
                assert!((fan.angle - angle).abs() < 1e-9 && (fan.length - length).abs() < 1e-9);
            }
        }
        // A sixth one doesn't fit: number.
        let six = fans(&pins(&[[100.0; 2]; 6]), 1.0);
        assert_eq!((six.len(), six[0].items.len()), (1, 6));
        assert_eq!(six[0].angle, 0.0);
    }

    /// Neighbours don't merge: each drop stays on its spot and the heads move apart.
    #[test]
    fn touching_neighbours_step_aside() {
        let near = |a: usize, b: usize| {
            let mut places = vec![[100.0, 100.0]; a];
            places.extend(vec![[116.0, 100.0]; b]);
            fans(&pins(&places), 1.0)
        };
        for (a, b) in [(1, 1), (2, 1), (2, 2)] {
            let fans = near(a, b);
            assert_eq!(fans.len(), a + b);
            for (n, one) in fans.iter().enumerate() {
                for two in &fans[..n] {
                    let apart = distance(head(one, 1.0), head(two, 1.0));
                    assert!(apart > 2.0 * HEAD - 1.0, "{a} and {b}: {apart}");
                }
            }
        }
        // Far apart they stand upright, zoomed out they lean away from each other.
        let far = [[0.0; 2], [60.0, 0.0]];
        assert!(fans(&pins(&far), 1.0).iter().all(|f| f.angle == 0.0));
        let lean: Vec<f64> = fans(&pins(&far), 0.3).iter().map(|f| f.angle).collect();
        assert!(lean[0] < 0.0 && lean[1] > 0.0, "{lean:?}");
    }

    /// Not all fit: the extra ones stay circles on their spots instead of becoming a number.
    #[test]
    fn crowded_marks_stay_as_circles() {
        let places: Vec<[f64; 2]> = (0..36)
            .map(|n| [f64::from(n % 6) * 9.0, f64::from(n / 6) * 9.0])
            .collect();
        let fans = fans(&pins(&places), 1.0);
        assert_eq!(fans.len(), 36, "9 points apart: no numbers needed");
        let small: Vec<&Fan> = fans.iter().filter(|f| f.length == 0.0).collect();
        assert!((10..36).contains(&small.len()), "{}", small.len());
        assert!(small.iter().all(|f| f.radius == FAR && f.angle == 0.0));
        // Circles are drawn after drops.
        assert!(fans.is_sorted_by_key(|f| f.length == 0.0));
    }

    fn scattered(count: u64, side: u64, spots: u64) -> Vec<[f64; 2]> {
        let mut seed = 77u64;
        let mut random = |to: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % (to * 16)) as f64 / 16.0
        };
        let middles: Vec<_> = (0..spots).map(|_| [random(side), random(side)]).collect();
        (0..count)
            .map(|n| {
                let [x, y] = middles[(n % spots) as usize];
                [x + random(40), y + random(40)]
            })
            .collect()
    }

    /// Random and dense layouts at every stop: positions are exact, heads don't overlap,
    /// and whatever became a drop or left a number isn't hidden again when zooming in.
    #[test]
    fn zooming_in_never_hides_a_mark() {
        for (count, side, spots) in [(300, 3000, 300), (600, 1500, 60), (500, 400, 500)] {
            let places = scattered(count, side, spots);
            let mut layout = Layout::new(Arc::new(pins(&places)));
            // Closer up: 0 number, 1 circle, 2 drop.
            let mut closer = vec![2; count as usize];
            for stop in (-4..=8).rev() {
                let zoom = stop_zoom(stop);
                let fans = layout.at(zoom);
                let mut now = vec![None; count as usize];
                for fan in &fans {
                    let off = |i: usize| distance(fan.pos, places[i]) * zoom;
                    let state = match (fan.items.len(), fan.length) {
                        (1, 0.0) => 1,
                        (1, _) => 2,
                        _ => 0,
                    };
                    for &i in &fan.items {
                        assert!(off(i) <= if state == 0 { 7.5 } else { 1e-6 });
                        assert_eq!(now[i].replace(state), None, "twice");
                    }
                    let longest = HEAD * TAIL * STRETCH * 1.12 + 1e-6;
                    let shape = fan.length <= longest && fan.angle.abs() <= LEAN + 1e-6;
                    assert!(shape || stop == 8, "needles only appear in rings");
                }
                let now: Vec<i32> = now.into_iter().map(|state| state.unwrap()).collect();
                for (far, near) in now.iter().zip(&closer) {
                    assert!(far <= near, "{side}, {stop}: hidden");
                }
                closer = now;
                let drops: Vec<&Fan> = fans.iter().filter(|f| f.length > 0.0).collect();
                for (n, a) in drops.iter().enumerate() {
                    for b in &drops[..n] {
                        let apart = distance(head(a, zoom), head(b, zoom));
                        let touch = (a.radius + b.radius) * TOUCH - 1e-6;
                        assert!(apart >= touch, "{side}, {stop}: {apart}");
                    }
                }
            }
        }
    }

    #[test]
    fn drops_grow_up_to_the_usual_size() {
        let alone = |zoom| fans(&pins(&[[100.0; 2]]), zoom)[0].clone();
        let sizes: Vec<f64> = (-4..=8).map(|stop| alone(stop_zoom(stop)).radius).collect();
        assert!((sizes[0] - HEAD * SMALLEST).abs() < 1e-9 && sizes[0] > NEAR);
        assert!(sizes.is_sorted() && sizes[4..].iter().all(|&radius| radius == HEAD));
        // No jumps: neighbouring stops differ by a point or so.
        assert!(sizes.windows(2).all(|pair| pair[1] - pair[0] < 1.5));
        let small = alone(UNGROUPED_ZOOM);
        assert!((small.length / small.radius - TAIL).abs() < 1e-9);
    }

    /// The closest zoom has no numbers: even markers on one point are all visible.
    #[test]
    fn last_stop_has_no_numbers() {
        for count in [6, 7, 13, 30] {
            let mut places = vec![[100.0; 2]; count];
            places.extend([[108.0, 100.0]; 3]);
            let mut layout = Layout::new(Arc::new(pins(&places)));
            let fans = layout.at(MAX_ZOOM);
            assert_eq!(fans.len(), count + 3);
            let ring: Vec<&Fan> = fans.iter().filter(|f| f.pos == [100.0; 2]).collect();
            for (n, a) in ring.iter().enumerate() {
                for b in &ring[..n] {
                    let apart = distance(head(a, MAX_ZOOM), head(b, MAX_ZOOM));
                    assert!(apart >= 2.0 * HEAD - 0.1, "{count}: {apart}");
                }
            }
            // One stop out they are a number again.
            let fans = layout.at(stop_zoom(stop(MAX_ZOOM) - 1));
            assert!(fans.iter().any(|f| f.items.len() == count));
        }
        let mut crowded = Layout::new(Arc::new(pins(&scattered(500, 60, 100))));
        assert!(crowded.at(MAX_ZOOM).iter().all(|f| f.items.len() == 1));
    }

    #[test]
    fn numbers_do_not_reach_far() {
        // Seven together and a chain to the side: the number only takes the nearly coincident ones.
        let mut places = vec![[0.0; 2]; 7];
        places.extend([[3.0, 0.0], [18.0, 0.0], [40.0, 0.0]]);
        let fans = fans(&pins(&places), 1.0);
        let number: Vec<&Fan> = fans.iter().filter(|f| f.items.len() > 1).collect();
        assert_eq!(number.len(), 1);
        assert_eq!(number[0].items, [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(fans.len(), 3);
    }

    /// Zooming keeps the marker order and loses none.
    #[test]
    fn order_is_the_same_at_every_stop() {
        let places: Vec<[f64; 2]> = (0..400u32)
            .map(|n| [(n * 7919) % 601, (n * 104_729) % 599].map(f64::from))
            .collect();
        let pins = pins(&places);
        let rank: HashMap<usize, usize> = pins.iter().enumerate().map(|(n, p)| (p.id, n)).collect();
        for stop in -4..=8 {
            let zoom = stop_zoom(stop);
            for fans in [fans(&pins, zoom), draft(&pins, zoom)] {
                let mut all: Vec<usize> = fans.iter().flat_map(|f| f.items.clone()).collect();
                all.sort_unstable();
                assert_eq!(all, (0..400).collect::<Vec<_>>());
                for fan in fans {
                    assert!(fan.items.is_sorted_by_key(|id| rank[id]));
                }
            }
        }
        assert_eq!(stop(stop_zoom(-3)), -3);
    }
}
