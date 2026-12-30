//! Characters and merchants with their locations and shops,
//! imp statues, Martyr Effigies and summoning signs.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use tracker_core::{
    After, Bell, Character, Cond, EDITION_FLAG, Goods, Item, Marker, MarkerData, Names, Place,
    Until,
    world::{MapId, layer},
};

use super::{
    FRIENDS, INVADER_EVENT, LEYNDELL, Run, Scene, Spot, Table, capital_burnt, names_of, near,
};
use crate::{bosses::marker, formats::ENEMY};

/// The capital after the burning.
const ASHEN: &str = "m11_05_00_00";

/// Shops from dialogue (`ESD`, the OpenRegularShop command): talk
/// script, `ShopLineupParam` rows, and the bell bearing flag with which
/// the same rows open at the Twin Maiden Husks (from their menu).
#[rustfmt::skip]
const SHOPS: [(u32, u32, u32, u32); 45] = [
    (302001000, 100000, 100024, 11109718),
    (316006000, 100050, 100074, 11109713),
    (326006000, 100075, 100099, 11109716),
    (309006000, 100100, 100124, 11109712),
    (319006000, 100125, 100149, 11109715),
    (331006000, 100150, 100174, 11109742),
    (349006000, 100175, 100199, 11109744),
    (325001000, 100200, 100224, 11109741),
    (224006000, 100225, 100249, 11109740),
    (333006000, 100250, 100274, 11109719),
    (307006000, 100275, 100299, 11109711),
    (307006000, 100300, 100319, 0),
    (307106000, 100325, 100349, 11109710),
    (351006000, 100350, 100399, 11109743),
    (330006000, 100400, 100474, 11109717),
    (800006000, 100500, 100524, 11109720),
    (801116000, 100525, 100549, 11109721),
    (801126000, 100550, 100574, 11109722),
    (801136000, 100575, 100599, 11109723),
    (801146000, 100600, 100624, 11109724),
    (801156000, 100625, 100649, 11109725),
    (801166000, 100650, 100674, 11109726),
    (801176000, 100675, 100699, 11109727),
    (801186000, 100700, 100724, 11109728),
    (801196000, 100725, 100749, 11109729),
    (801206000, 100750, 100774, 11109730),
    (801216000, 100775, 100799, 11109731),
    (801226000, 100800, 100824, 11109732),
    (801236000, 100825, 100849, 11109733),
    (801256000, 100875, 100899, 11109735),
    (801266000, 100900, 100924, 11109736),
    (801271202, 100925, 100949, 11109737),
    (801281201, 100950, 100974, 11109738),
    (801291205, 100975, 100999, 11109739),
    (600001110, 101800, 101897, 0),
    (102001110, 101500, 101574, 0),
    (102001110, 101898, 101949, 0),
    (601016000, 101950, 101974, 0),
    (601006000, 101975, 101999, 0),
    (415006100, 102250, 102269, 11109790),
    (419006100, 102270, 102289, 0),
    (420006100, 102300, 102309, 11109791),
    (420006100, 102310, 102310, 0),
    (102001110, 102355, 102355, 0),
    (630006100, 102350, 102354, 0),
];
/// Bell bearings are handed to this one.
const TWINS: u32 = 600001110;
/// Characters who later become a boss have no common death event: they die with the victory flag.
const BOSS_DEATHS: [(&str, u32); 1] = [("person:n132400", 11050850)];
/// Irreversible events after which a character may leave a spot, in story
/// order. An event has several flags: scripts wait for one or another.
#[rustfmt::skip]
const EVENTS: [(&[u32], &str, &str); 11] = [
    (&[9101, 10000800], "победа над Годриком", "Godrick is defeated"),
    (&[9118, 14000800], "победа над Ренналой", "Rennala is defeated"),
    (&[9130, 1252380800], "победа над Раданом", "Radahn is defeated"),
    (&[9122, 16000800], "победа над Рикардом", "Rykard is defeated"),
    (&[11000800], "победа над Морготтом", "Morgott is defeated"),
    (&[1052520800], "победа над Огненным великаном", "the Fire Giant is defeated"),
    (&[110], "сожжение Древа Эрд", "the Erdtree burns"),
    (&[300, 118, 9116], "победа над Маликетом, столица станет пепельной", "Maliketh is defeated and the capital turns to ash"),
    (&[9112], "победа над Могом", "Mohg is defeated"),
    (&[9146], "победа над Мессмером", "Messmer is defeated"),
    (&[20010800], "победа над консортом Раданом", "the consort Radahn is defeated"),
];
/// The ailing Millicent in Gowry's shack: a team of her own, and you can talk to her.
const AILING: u8 = 28;
/// They talk but aren't characters: the mirror, the smithing
/// table, the chalice of atonement, Bernahl's sword.
const THINGS: [u32; 4] = [608001110, 602006000, 330016000, 326101600];

/// Common events: a character's death and quarrel;
/// the second pair is for those whose script differs.
const DEATH: u32 = 90005702;
const QUARREL: u32 = 90005703;
const DEATH_OTHER: u32 = 90005707;
const DEATH_DLC: u32 = 90005767;
/// Imp statue: the opened flag and the entity.
const IMP_EVENT: u32 = 90005620;
/// The statue model that takes two keys; the usual
/// `AEG027_079` takes one. Checked against the wiki.
const IMP_TWO_KEYS: u32 = 27_078;
/// One person under different `NpcName` rows (maid, mentor, double): who -> to whom. Ranni with
/// Renna and both forms of Ymir stay apart: a shared card would give away the plot.
const SAME: [(&str, &str); 7] = [
    ("person:n131011", "person:3380"),
    ("person:n132002", "person:n132001"),
    ("person:n132601", "person:3880"),
    ("person:n140301", "person:4260"),
    ("person:n141603", "person:4400"),
    ("person:n131300", "person:3420"),
    ("person:n132000", "person:n132001"),
];
/// A character's summoning sign before a boss: boss flag, two regions, phantom.
const SIGN_EVENT: u32 = 90005780;

/// A character's state takes a block of 20 flags, 5 for roadside merchants.
fn block_of(flag: u32, at: u32) -> Option<u32> {
    let base = flag.checked_sub(at)?;
    let size = if (4700..4820).contains(&base) { 5 } else { 20 };
    ((3100..=5000).contains(&base) && base % size == 0).then_some(base)
}

/// Blocks known from how scripts are built, but with no confirmed death: by talk script.
const BLOCKS: [(u32, u32); 4] = [
    (325001000, 3900),
    (102001110, 3480),
    (419006100, 4460),
    (420006100, 4500),
];

/// What the scripts say about an entity: its state block and whether death is confirmed.
fn states<'a>(runs: impl Iterator<Item = &'a Run>) -> HashMap<u32, (u32, bool)> {
    let mut states: HashMap<u32, (u32, bool)> = HashMap::new();
    for run in runs {
        // In the DLC death event the entity comes fourth.
        let at = if run.event == DEATH_DLC { 3 } else { 0 };
        let Some(&entity) = run.args.get(at) else {
            continue;
        };
        let found = match (run.event, run.args.as_slice()) {
            (DEATH, &[_, dead, ..]) => block_of(dead, 3).map(|b| (b, true)),
            (DEATH_OTHER, &[_, _, _, _, dead, ..]) => block_of(dead, 3).map(|b| (b, true)),
            (DEATH_DLC, &[_, _, dead, ..]) => block_of(dead, 3).map(|b| (b, true)),
            (QUARREL, &[_, hostile, ..]) => block_of(hostile, 1).map(|b| (b, false)),
            _ => None,
        };
        if let Some((block, dead)) = found {
            let state = states.entry(entity).or_insert((block, false));
            state.1 |= dead;
        }
    }
    states
}

// Presence: which flags disable a character's object.

/// Walks one event: follows the commands and, on anything unknown, tries both answers.
struct Walk<'a> {
    code: &'a [((u32, u32), Vec<u32>)],
    entity: u32,
    /// Condition sets on paths that leave the object disabled, and enabled.
    off: Vec<Vec<Cond>>,
    on: Vec<Vec<Cond>>,
    paths: usize,
    /// How many paths to walk.
    limit: usize,
    /// Track what the event writes to flags, and collect path ends in `ends`.
    track: bool,
    ends: BTreeSet<BTreeMap<u32, bool>>,
}

#[derive(Clone, Default)]
struct At {
    next: usize,
    known: Vec<Cond>,
    /// Script condition groups; `None` inside: the condition isn't about flags.
    groups: BTreeMap<i8, Vec<Option<bool>>>,
    /// What the event did to the object; `None`: didn't touch it.
    on: Option<bool>,
    /// What the event wrote to flags.
    set: BTreeMap<u32, bool>,
    steps: usize,
}

/// More branches than this in one event means the walk got lost.
const PATHS: usize = 512;
/// Same for this many condition sets in one disable.
const SETS: usize = 64;

fn byte(args: &[u32], at: usize) -> u8 {
    args.get(at / 4).map_or(0, |w| w.to_le_bytes()[at % 4])
}

fn word(args: &[u32], at: usize) -> u32 {
    args.get(at / 4).copied().unwrap_or_default()
}

/// Value of a group: "and" for numbers from zero, "or" below. `None`: depends on something unknown.
fn group(groups: &BTreeMap<i8, Vec<Option<bool>>>, n: i8) -> Option<bool> {
    let all = groups.get(&n)?;
    let decides = n < 0;
    if all.contains(&Some(decides)) {
        Some(decides)
    } else {
        all.iter().all(Option::is_some).then_some(!decides)
    }
}

impl Walk<'_> {
    fn end(&mut self, at: &At) {
        self.paths += 1;
        match at.on {
            Some(true) => self.on.push(at.known.clone()),
            Some(false) => self.off.push(at.known.clone()),
            None => {}
        }
        if self.track {
            let known = at.known.iter().filter(|c| c.from == c.to);
            let mut end: BTreeMap<u32, bool> = known.map(|c| (c.from, c.want)).collect();
            end.extend(&at.set);
            self.ends.insert(end);
        }
    }

    /// Right after the `label` further down the code.
    fn label(&self, from: usize, label: u8) -> usize {
        let code = (1014, u32::from(label));
        let found = self.code[from..].iter().position(|c| c.0 == code);
        found.map_or(self.code.len(), |i| from + i + 1)
    }

    /// Both answers to a flag condition, unless this path already knows it.
    fn ask(at: &At, cond: Cond) -> Vec<(At, bool)> {
        if let Some(&written) = at.set.get(&cond.from).filter(|_| cond.from == cond.to) {
            return vec![(at.clone(), written)];
        }
        let same = |k: &&Cond| (k.from, k.to, k.all) == (cond.from, cond.to, cond.all);
        if let Some(known) = at.known.iter().find(same) {
            return vec![(at.clone(), known.want)];
        }
        let answer = |want| {
            let mut next = at.clone();
            next.known.push(Cond { want, ..cond });
            (next, want)
        };
        vec![answer(true), answer(false)]
    }

    /// A wait on the main group: go on only if the condition holds.
    fn wait(&mut self, at: At, value: Option<bool>) {
        if value != Some(true) {
            self.end(&at);
        }
        if value != Some(false) {
            self.run(at);
        }
    }

    /// Branch by the instruction `id`: skip lines, end the event or jump to a label.
    fn jump(&mut self, at: At, id: u32, arg: u8, taken: Option<bool>) {
        if taken != Some(false) {
            let mut next = at.clone();
            match id {
                1 | 3 | 7 => next.next += usize::from(arg),
                2 | 4 | 8 => next.next = self.code.len(),
                _ => next.next = self.label(next.next, arg),
            }
            self.run(next);
        }
        if taken != Some(true) {
            self.run(at);
        }
    }

    fn run(&mut self, mut at: At) {
        while at.next < self.code.len() && at.steps < 400 && self.paths < self.limit {
            at.steps += 1;
            let code = self.code;
            let ((bank, id), args) = &code[at.next];
            let (bank, id, a) = (*bank, *id, args.as_slice());
            at.next += 1;
            let single = bank == 1003 && matches!(id, 1 | 2 | 101) || (bank, id) == (3, 0);
            let batch = bank == 1003 && matches!(id, 3 | 4 | 103);
            if single || batch {
                let state = byte(a, 1);
                // "Flag changed" can't be predicted.
                let cond = (batch || state <= 1).then(|| {
                    let (from, to, all) = if single {
                        (word(a, 4), word(a, 4), true)
                    } else {
                        (word(a, 4), word(a, 8), matches!(state, 1 | 3))
                    };
                    let want = true;
                    Cond {
                        from,
                        to,
                        all,
                        want,
                    }
                });
                // "Off" and "not all" are negations.
                let negated = if single {
                    state == 0
                } else {
                    matches!(state, 0 | 3)
                };
                let answers: Vec<(At, Option<bool>)> = match cond {
                    Some(cond) => Self::ask(&at, cond)
                        .into_iter()
                        .map(|(next, value)| (next, Some(value != negated)))
                        .collect(),
                    None => vec![(at, None)],
                };
                for (mut next, hit) in answers {
                    if bank == 1003 {
                        self.jump(next, id, byte(a, 0), hit);
                        continue;
                    }
                    match byte(a, 0).cast_signed() {
                        0 => self.wait(next, hit),
                        g => {
                            next.groups.entry(g).or_default().push(hit);
                            self.run(next);
                        }
                    }
                }
                return;
            }
            match (bank, id) {
                (3 | 1 | 4 | 5 | 11 | 35, _) => match byte(a, 0).cast_signed() {
                    0 => return self.wait(at, None),
                    g => at.groups.entry(g).or_default().push(None),
                },
                (0, 0) => {
                    let (result, want) = (byte(a, 0).cast_signed(), byte(a, 1) != 0);
                    let input = group(&at.groups, byte(a, 2).cast_signed());
                    let value = input.map(|v| v == want);
                    if result == 0 {
                        return self.wait(at, value);
                    }
                    at.groups.entry(result).or_default().push(value);
                }
                (1000, 0) => {
                    let input = group(&at.groups, byte(a, 1).cast_signed());
                    return self.wait(at, input.map(|v| v == (byte(a, 0) != 0)));
                }
                (1000, 103) => at.next = self.label(at.next, byte(a, 0)),
                (1000, 3) => at.next += usize::from(byte(a, 0)),
                (1000, 4) => return self.end(&at),
                (1000, 1 | 2 | 101 | 7 | 8 | 107) => {
                    let value = group(&at.groups, byte(a, 2).cast_signed());
                    let taken = value.map(|v| v == (byte(a, 1) != 0));
                    return self.jump(at, id, byte(a, 0), taken);
                }
                (2004, 5) if word(a, 0) == self.entity => at.on = Some(byte(a, 4) != 0),
                (2003, 66 | 69) if self.track => {
                    at.set.insert(word(a, 4), byte(a, 8) & 1 != 0);
                }
                (2003, 22 | 63) if self.track => {
                    let flags = word(a, 0)..=word(a, 4).min(word(a, 0).saturating_add(99));
                    at.set.extend(flags.map(|f| (f, byte(a, 8) & 1 != 0)));
                }
                _ => {}
            }
        }
        self.end(&at);
    }
}

/// The copy isn't in the game: neither dialogue nor loot at its spot.
pub(super) fn absent(runs: &[Run], entity: u32) -> bool {
    entity != 0 && hidden(runs, entity).is_none()
}

/// Subtracts case `on` from the `off` sets: what stays disabled when the enabling path isn't taken.
fn without(off: Vec<Vec<Cond>>, on: &[Cond]) -> Vec<Vec<Cond>> {
    let mut left: Vec<Vec<Cond>> = vec![];
    for all in off {
        let clash = |c: &Cond| {
            all.contains(&Cond {
                want: !c.want,
                ..*c
            })
        };
        if on.iter().any(clash) {
            left.push(all);
            continue;
        }
        for c in on.iter().filter(|c| !all.contains(c)) {
            let mut rest = all.clone();
            rest.push(Cond {
                want: !c.want,
                ..*c
            });
            left.push(rest);
        }
    }
    // A set already covered by a shorter one is redundant.
    left.iter_mut()
        .for_each(|all| all.sort_by_key(|c| (c.from, c.to, c.all, c.want)));
    left.sort_by_key(|all| {
        (
            all.len(),
            all.iter().map(|c| (c.from, c.want)).collect::<Vec<_>>(),
        )
    });
    let mut short: Vec<Vec<Cond>> = vec![];
    for all in left {
        if !short.iter().any(|s| s.iter().all(|c| all.contains(c))) {
            short.push(all);
        }
    }
    short
}

/// The flags under which map scripts disable an entity. `None`: they disable it unconditionally and
/// never enable it, so this copy isn't in the game (a leftover in the files).
///
/// In doubt, show it: if any path enables it under the same flags, the object is there.
fn hidden(runs: &[Run], entity: u32) -> Option<Vec<Vec<Cond>>> {
    let (mut off, mut on) = (vec![], vec![]);
    let toggles = |run: &&Run| {
        let mut calls = run.all((2004, 5));
        calls.any(|a| a.first() == Some(&entity))
    };
    for run in runs.iter().filter(toggles) {
        let mut walk = Walk {
            code: &run.code,
            entity,
            off: vec![],
            on: vec![],
            paths: 0,
            limit: PATHS,
            track: false,
            ends: BTreeSet::new(),
        };
        walk.run(At::default());
        // shortcut: an event with too many branches is ignored, and the character stays on the map.
        if walk.paths < PATHS {
            off.extend(walk.off);
        }
        on.extend(walk.on);
    }
    off.sort_by_key(|all| all.iter().map(|c| (c.from, c.want)).collect::<Vec<_>>());
    off.dedup();
    // Short ones first: they cover the long ones, which then needn't be subtracted.
    on.iter_mut()
        .for_each(|all| all.sort_by_key(|c| (c.from, c.to, c.all, c.want)));
    on.sort_by_key(|all| {
        (
            all.len(),
            all.iter().map(|c| (c.from, c.want)).collect::<Vec<_>>(),
        )
    });
    let mut taken: Vec<&Vec<Cond>> = vec![];
    for on in &on {
        if taken
            .iter()
            .any(|short| short.iter().all(|c| on.contains(c)))
        {
            continue;
        }
        taken.push(on);
        off = without(off, on);
        // shortcut: a disable too tangled to express as
        // conditions is dropped, the character stays on the map.
        if off.len() > SETS {
            return Some(vec![]);
        }
    }
    (!off.iter().any(Vec::is_empty)).then_some(off)
}

/// How the event can end given `known`. `None`: the walk got lost.
fn outcomes(run: &Run, known: Vec<Cond>) -> Option<BTreeSet<BTreeMap<u32, bool>>> {
    let mut walk = Walk {
        code: &run.code,
        entity: 0,
        off: vec![],
        on: vec![],
        paths: 0,
        limit: 20_000,
        track: true,
        ends: BTreeSet::new(),
    };
    walk.run(At {
        known,
        ..At::default()
    });
    (walk.paths < walk.limit).then_some(walk.ends)
}

/// Does the event wait for `flag` and wipe the quest steps of the
/// character with `block`? That's how the story cuts a questline.
fn cuts(run: &Run, flag: u32, block: u32) -> bool {
    let reads = run.code.iter().any(|((bank, id), a)| {
        let single = *bank == 1003 && matches!(id, 1 | 2 | 101) || (*bank, *id) == (3, 0);
        single && word(a, 4) == flag
    });
    let clears = |code| {
        run.all(code)
            .any(|a| (block..block + 20).contains(&word(a, 0)) && byte(a, 8) & 1 == 0)
    };
    reads && (clears((2003, 22)) || clears((2003, 63)))
}

/// Is the spot visible under any flags beyond `set`?
fn shown(place: &Place, set: &BTreeMap<u32, bool>) -> bool {
    place.hidden.is_empty() || place.hidden.iter().any(|off| can_show(off, set))
}

/// The event after which a character leaves a spot: before it the spot is
/// visible, after it under no flags at all. Doubtful ones aren't marked.
fn leaving<'a>(
    places: &[&Place],
    peaceful: &BTreeMap<u32, bool>,
    block: Option<u32>,
    runs: impl Iterator<Item = &'a Run> + Clone,
) -> Vec<Option<Until>> {
    let mut until = vec![None; places.len()];
    // Only the flags these spots depend on matter from event
    // outcomes, or there are thousands of combinations.
    let conds = places
        .iter()
        .flat_map(|p| p.hidden.iter().flatten().flatten());
    let used: BTreeSet<u32> = conds.flat_map(|c| c.from..=c.to).collect();
    let events = EVENTS
        .iter()
        .flat_map(|&(flags, ru, en)| flags.iter().map(move |&f| (f, ru, en)));
    for (flag, ru, en) in events {
        let mut before = peaceful.clone();
        before.insert(flag, false);
        // The event itself under the spots' conditions,
        // then every script that cuts the questline on it.
        let mut after = vec![BTreeSet::from([BTreeMap::new()])];
        if let Some(block) = block {
            // Only a peaceful character's line goes on: the first flag of the block is set.
            let mut known = vec![Cond::flag(flag, true), Cond::flag(block, true)];
            known.extend(peaceful.iter().map(|(&f, &v)| Cond::flag(f, v)));
            let cutting = runs.clone().filter(|r| cuts(r, flag, block));
            after.extend(cutting.filter_map(|r| outcomes(r, known.clone())));
        }
        for ends in after {
            let ends: BTreeSet<BTreeMap<u32, bool>> = ends
                .into_iter()
                .filter(|end| !peaceful.keys().any(|f| end.get(f) == Some(&true)))
                .map(|mut end| {
                    end.retain(|f, _| used.contains(f));
                    end.extend(peaceful);
                    end.insert(flag, true);
                    end
                })
                .collect();
            if ends.is_empty() {
                continue;
            }
            let stays: Vec<bool> = places
                .iter()
                .map(|p| ends.iter().any(|end| shown(p, end)))
                .collect();
            for (i, place) in places.iter().enumerate() {
                if until[i].is_none() && !stays[i] && shown(place, &before) {
                    until[i] = Some(Until {
                        flag,
                        text: names_of(ru, en),
                        moves: stays.contains(&true),
                    });
                }
            }
        }
    }
    until
}

/// Are there flags (beyond those in `set`) under which no set in `off` holds?
fn can_show(off: &[Vec<Cond>], set: &BTreeMap<u32, bool>) -> bool {
    // To break a condition its flags must become `!want`: one is enough, or all are needed.
    let one = |c: &Cond| c.from == c.to || c.all == c.want;
    let is = |c: &Cond, f: u32| set.get(&f) == Some(&!c.want);
    let not = |c: &Cond, f: u32| set.get(&f) == Some(&c.want);
    // The set with the fewest ways to break, so dead ends show at once.
    let mut hardest: Option<(usize, &Vec<Cond>)> = None;
    for all in off {
        let broken = |c: &Cond| {
            let mut flags = c.from..=c.to;
            if one(c) {
                flags.any(|f| is(c, f))
            } else {
                flags.all(|f| is(c, f))
            }
        };
        if all.iter().any(broken) {
            continue;
        }
        let ways = all.iter().map(|c| {
            let mut flags = c.from..=c.to;
            if one(c) {
                flags.filter(|&f| !not(c, f)).count()
            } else {
                usize::from(!flags.any(|f| not(c, f)))
            }
        });
        let ways = ways.sum();
        if ways == 0 {
            return false;
        }
        if hardest.is_none_or(|h| ways < h.0) {
            hardest = Some((ways, all));
        }
    }
    let Some((_, all)) = hardest else {
        return true;
    };
    let mut set = set.clone();
    for c in all {
        let value = !c.want;
        if one(c) {
            for f in c.from..=c.to {
                if set.contains_key(&f) {
                    continue;
                }
                set.insert(f, value);
                if can_show(off, &set) {
                    return true;
                }
                // This path is tried: from here the flag is the opposite.
                set.insert(f, !value);
            }
        } else if (c.from..=c.to).all(|f| set.get(&f) != Some(&!value)) {
            let mut next = set.clone();
            next.extend((c.from..=c.to).map(|f| (f, value)));
            if can_show(off, &next) {
                return true;
            }
        }
    }
    false
}

/// State block from the spots' conditions: the start of a group of twenty with "hostile" or "dead"
/// next to it. That finds it for those whose death isn't set by the common event.
fn block_in(flags: std::collections::BTreeSet<u32>) -> Option<u32> {
    let mut starts = flags.range(3100..4820).filter(|&&f| (f - 3100) % 20 == 0);
    starts
        .find(|&&f| flags.contains(&(f + 1)) || flags.contains(&(f + 3)))
        .copied()
}

/// The copy is the fight itself: it's already on the map as an invasion or a boss with
/// the same name at the same spot, and the copy is hostile, invades or is that boss.
fn fight(scene: &Scene, fights: &[Marker], invaders: &BTreeSet<u32>, spot: Spot) -> bool {
    let entity = scene.part(spot).entity;
    let Some(here) = scene.marker(String::new(), "", scene.name_of(spot), spot) else {
        return false;
    };
    fights.iter().any(|f| {
        let close = (f.pos[0] - here.pos[0]).hypot(f.pos[2] - here.pos[2]) < 2.0;
        let fighting = scene.npc(spot).is_some_and(|n| !FRIENDS.contains(&n.team))
            || invaders.contains(&entity)
            || f.flag == Some(entity);
        f.layer == here.layer && f.name == here.name && close && fighting
    })
}

/// Who it is and where they stand.
struct Seen {
    spot: Spot,
    talk: u32,
    name: u32,
    state: Option<(u32, bool)>,
}

pub struct People {
    pub markers: Vec<Marker>,
    pub characters: Vec<Character>,
    /// What had to be shown against the analysis, for the report.
    pub doubts: Vec<(String, String)>,
}

impl Scene<'_> {
    fn name_of(&self, spot: Spot) -> Names {
        self.npc(spot)
            .map_or_else(Names::new, |npc| npc.name.clone())
    }
}

fn talking(scene: &Scene) -> Vec<Seen> {
    let states = states(scene.maps.iter().flat_map(|m| &m.runs));
    let mut seen = vec![];
    for (m, map) in scene.maps.iter().enumerate() {
        for (p, part) in map.file.parts.iter().enumerate() {
            if part.kind != ENEMY || part.talk == 0 || THINGS.contains(&part.talk) {
                continue;
            }
            let spot = (m, p);
            let Some(npc) = scene.npc(spot).filter(|npc| !npc.name.is_empty()) else {
                continue;
            };
            seen.push(Seen {
                spot,
                talk: part.talk,
                name: npc.name_id,
                state: states.get(&part.entity).copied(),
            });
        }
    }
    // Copies without events of their own get a block by talk
    // script, or else by name if the name has only one.
    let mut by_talk: HashMap<u32, u32> = HashMap::new();
    by_talk.extend(BLOCKS);
    let mut by_name: HashMap<Names, BTreeSet<u32>> = HashMap::new();
    for s in &seen {
        if let Some((block, _)) = s.state {
            by_talk.insert(s.talk, block);
        }
    }
    for s in &seen {
        if let Some(&block) = by_talk.get(&s.talk) {
            by_name
                .entry(scene.name_of(s.spot))
                .or_default()
                .insert(block);
        }
    }
    let dead: BTreeSet<u32> = states.values().filter(|s| s.1).map(|s| s.0).collect();
    for s in &mut seen {
        let block = s.state.map(|s| s.0).or_else(|| {
            let same_name = || {
                let blocks = by_name.get(&scene.name_of(s.spot))?;
                blocks.first().copied().filter(|_| blocks.len() == 1)
            };
            by_talk.get(&s.talk).copied().or_else(same_name)
        });
        s.state = block.map(|b| (b, dead.contains(&b)));
    }
    seen
}

/// All copies of each person: `id` -> where and as whom they're recorded.
fn persons(scene: &Scene) -> BTreeMap<String, Vec<Seen>> {
    let seen = talking(scene);
    // Without a block, one person has different name rows at different points of the story.
    let mut first_name: HashMap<Names, u32> = HashMap::new();
    for s in &seen {
        let first = first_name.entry(scene.name_of(s.spot)).or_insert(s.name);
        *first = (*first).min(s.name);
    }
    let mut persons: BTreeMap<String, Vec<Seen>> = BTreeMap::new();
    for seen in seen {
        let id = match seen.state {
            Some((block, _)) => format!("person:{block}"),
            None => format!("person:n{}", first_name[&scene.name_of(seen.spot)]),
        };
        persons.entry(id).or_default().push(seen);
    }
    for (from, to) in SAME {
        if let Some(copies) = persons.remove(from) {
            persons.entry(to.into()).or_default().extend(copies);
        }
    }
    persons
}

/// A person's shop, their bell bearing, and whether others hand bearings to them.
fn shop_of(scene: &Scene, copies: &[Seen]) -> (Vec<Goods>, Option<Bell>, bool) {
    let mut shop = vec![];
    let mut bell = None;
    let mut takes_bells = false;
    for &(talk, from, to, given) in &SHOPS {
        if !copies.iter().any(|c| c.talk == talk) {
            continue;
        }
        shop.extend(scene.tables.goods.range(from..=to).map(|g| g.1.clone()));
        if given != 0 {
            bell = scene
                .tables
                .bell(given)
                .map(|name| Bell { name, given })
                .or(bell);
        }
        takes_bells |= talk == TWINS;
    }
    (shop, bell, takes_bells)
}

/// Markers for a person's spots and the conditions under which they aren't there.
fn places(scene: &Scene, id: &str, category: &str, copies: &[&Seen]) -> Vec<Marker> {
    // One spot in neighbouring map files: one marker, copies with their own conditions.
    let spots: Vec<Spot> = copies.iter().map(|c| c.spot).collect();
    let places = scene.distinct(&spots);
    let mut markers: Vec<Marker> = places
        .iter()
        .filter_map(|&spot| {
            let [map, object] = scene.object(spot);
            let mut marker = scene.marker(
                format!("npc:{map}:{object}"),
                category,
                scene.name_of(spot),
                spot,
            )?;
            marker.picture = None;
            marker.place = Some(Place {
                person: id.into(),
                hidden: vec![],
            });
            Some(marker)
        })
        .collect();
    for copy in copies {
        let spot = copy.spot;
        let Some(at) = scene.place(spot) else {
            continue;
        };
        let same = |&(i, &kept): &(usize, &Spot)| {
            let ([map_a, a], [map_b, b]) = (scene.object(kept), scene.object(spot));
            let near_by = scene
                .place(kept)
                .is_some_and(|k| near(k, at, super::SAME_PLACE));
            i < markers.len() && (near_by || a == b && map_a.get(..9) == map_b.get(..9))
        };
        let Some((i, _)) = places.iter().enumerate().find(same) else {
            continue;
        };
        let map = &scene.maps[spot.0];
        let entity = scene.part(spot).entity;
        let off = if entity == 0 {
            Some(vec![])
        } else {
            hidden(&map.runs, entity)
        };
        let Some(mut off) = off else { continue };
        // The capital before and after the burning.
        let burnt = capital_burnt().flag;
        match map.name.as_str() {
            LEYNDELL => off.push(vec![Cond::flag(burnt, true)]),
            ASHEN => off.push(vec![Cond::flag(burnt, false)]),
            _ => {}
        }
        if let Some(place) = &mut markers[i].place
            && !place.hidden.contains(&off)
        {
            place.hidden.push(off);
        }
    }
    markers
}

pub fn extract(scene: &Scene, fights: &[Marker]) -> People {
    let runs = || scene.maps.iter().flat_map(|m| &m.runs);
    let invaders: BTreeSet<u32> = runs()
        .flat_map(|run| run.all((2000, 0)).chain(run.all((2000, 6))))
        .filter_map(|a| match *a {
            [_, INVADER_EVENT, _, _, _, entity, ..] => Some(entity),
            _ => None,
        })
        .collect();
    // Flags the story sets by itself: death doesn't only come from the common death event.
    let raised: BTreeSet<u32> = runs()
        .flat_map(|run| run.all((2003, 66)).chain(run.all((2003, 69))))
        .filter(|a| byte(a, 8) & 1 != 0)
        .map(|a| word(a, 4))
        .collect();
    let mut out = People {
        markers: vec![],
        characters: vec![],
        doubts: vec![],
    };
    for (id, copies) in persons(scene) {
        let (shop, bell, takes_bells) = shop_of(scene, &copies);
        let state = copies.iter().find_map(|c| c.state);
        let mut character = Character {
            id: id.clone(),
            name: Names::new(),
            block: None,
            dead: state
                .filter(|s| s.1)
                .map(|s| s.0 + 3)
                .or_else(|| BOSS_DEATHS.iter().find(|b| b.0 == id).map(|b| b.1)),
            hostile: None,
            bell,
            takes_bells,
            shop,
        };
        let category = if character.shop.is_empty() {
            "character"
        } else {
            "merchant"
        };

        // Hostile copies are fights and phantoms, not a place to find the person.
        let friendly = |s: &&Seen| {
            let team = scene.npc(s.spot).map(|n| n.team);
            team.is_some_and(|t| FRIENDS.contains(&t) || t == AILING)
        };
        let copies: Vec<&Seen> = match copies.iter().filter(friendly).collect::<Vec<_>>() {
            none if none.is_empty() => copies.iter().collect(),
            some => some,
        };

        let all = copies.len();
        let copies: Vec<&Seen> = copies
            .into_iter()
            .filter(|s| !fight(scene, fights, &invaders, s.spot))
            .collect();
        // Someone you also meet in a fight leaves the earlier spot rather than disappearing.
        let fought = copies.len() < all;

        let mut markers = places(scene, &id, category, &copies);
        let conds = markers.iter().filter_map(|m| m.place.as_ref());
        let conds = conds.flat_map(|p| p.hidden.iter().flatten().flatten());
        character.block = state
            .map(|s| s.0)
            .or_else(|| block_in(conds.map(|c| c.from).collect()));
        character.hostile = character.block.map(|b| b + 1);
        character.dead = character.dead.or_else(|| {
            character
                .block
                .map(|b| b + 3)
                .filter(|f| raised.contains(f))
        });
        // Sanity check of the analysis: a peaceful character is visible at each of their spots
        // under at least some flags. Otherwise we misread something, and in doubt we show it.
        let peaceful = character.block.map_or_else(BTreeMap::new, |b| {
            [b + 1, b + 2, b + 3].map(|f| (f, false)).into()
        });
        for marker in &mut markers {
            let Some(place) = &mut marker.place else {
                continue;
            };
            let mut copies = place.hidden.iter();
            if !place.hidden.is_empty() && !copies.any(|off| can_show(off, &peaceful)) {
                place.hidden.clear();
                let reason = "the marker exists and is always shown: by the scripts it isn't visible under any flags";
                out.doubts.push((marker.id.clone(), reason.into()));
            }
        }
        // No copy left: the game has no such spot.
        markers.retain(|m| m.place.as_ref().is_some_and(|p| !p.hidden.is_empty()));
        let places: Vec<&Place> = markers.iter().filter_map(|m| m.place.as_ref()).collect();
        let runs = scene.maps.iter().flat_map(|m| &m.runs);
        let until = leaving(&places, &peaceful, character.block, runs);
        for (marker, mut until) in markers.iter_mut().zip(until) {
            if let Some(until) = &mut until {
                until.moves |= fought;
            }
            marker.until = until;
        }
        let Some(first) = markers.first() else {
            continue;
        };
        character.name = first.name.clone();
        out.markers.append(&mut markers);
        out.characters.push(character);
    }
    out
}

/// Scrolls and prayerbooks. Miriel's and Corhyn's "given" flags follow their id order.
#[rustfmt::skip]
pub const BOOKS: [u32; 11] = [8850, 8851, 8855, 8856, 8857, 8858, 8859, 8862, 8864, 8865, 8866];
/// Flags that would correspond to id 8850.
const BOOK_FLAGS: [u32; 2] = [1_037_469_300, 11_109_869];
/// Seluvis and Sellen have an order of their own: (flag, scroll).
const SCROLL_FLAGS: [(u32, u32); 6] = [
    (1_034_509_450, 8850),
    (1_034_509_451, 8851),
    (1_034_509_455, 8866),
    (1_044_369_244, 8850),
    (1_044_369_245, 8851),
    (1_044_369_250, 8866),
];
/// Common boss reward script: victory flag 91xx, lot.
const BOSS_REWARD: u32 = 1100;
/// Borealis has its own shop flag, not the fight's.
const BOREALIS: (u32, &str) = (1_254_560_800, "boss:1054560800");
/// The rest in words: (flags, phrase).
#[rustfmt::skip]
const RELEASE_NOTES: [(&[u32], &str, &str); 5] = [
    (&[EDITION_FLAG], "Только с Tarnished Edition", "Tarnished Edition only"),
    (&[1_050_400_800], "Появится, когда погибнет дракониха Грейолл", "Appears once Elder Dragon Greyoll is dead"),
    (&[11_109_781], "Появится с любой колокольной сферой рудокопа [1]", "Appears with either Miner's Bell Bearing [1]"),
    (&[1_038_419_270, 1_038_419_271], "Набор меняется, когда продавец переезжает", "The stock changes when the seller moves"),
    (&[11_109_770, 11_109_771, 11_109_772, 11_109_773, 11_109_774, 11_109_775, 11_109_776, 11_109_777, 1_042_369_416],
        "Появится, если упустить эту вещь в другом месте", "Appears if you missed this item elsewhere"),
];

fn given_book(flag: u32) -> Option<u32> {
    let scroll = SCROLL_FLAGS.iter().find(|s| s.0 == flag).map(|s| s.1);
    scroll.or_else(|| {
        let ids = BOOK_FLAGS
            .iter()
            .filter_map(|&first| flag.checked_sub(first));
        ids.map(|n| n.saturating_add(BOOKS[0]))
            .find(|id| BOOKS.contains(id))
    })
}

/// What makes an item appear. Anything not found here is unlocked by the seller's quest.
pub fn releases(scene: &Scene, bosses: &[Marker], characters: &mut [Character]) {
    let tables = scene.tables;
    let boss = |flag: u32| {
        let own = bosses
            .iter()
            .find(|m| m.flag == Some(flag) && m.id.starts_with("boss:"));
        let rewarded = || {
            let mut runs = scene.maps.iter().flat_map(|m| &m.runs);
            let lot = runs.find_map(|run| match *run.args.as_slice() {
                [won, lot, ..] if run.event == BOSS_REWARD && won == flag => Some(lot),
                _ => None,
            })?;
            let item = &tables.lots.0.get(&(Table::Map, lot))?.thing.as_ref()?.item;
            let holds = |m: &&Marker| m.items.iter().any(|i| i.name == item.name);
            bosses.iter().find(holds)
        };
        let known = own.or_else(rewarded).map(|m| m.id.clone());
        known.or_else(|| (flag == BOREALIS.0).then(|| BOREALIS.1.into()))
    };
    for goods in characters.iter_mut().flat_map(|c| &mut c.shop) {
        let Some(flag) = goods.release else { continue };
        let note = RELEASE_NOTES.iter().find(|n| n.0.contains(&flag));
        let bell = tables.bell(flag).map(|name| Item {
            name,
            count: 1,
            picture: None,
            category: None,
        });
        let book = || tables.books.get(&given_book(flag)?).cloned();
        goods.after = note
            .map(|n| After::Note(names_of(n.1, n.2)))
            .or_else(|| bell.or_else(book).map(After::Give))
            .or_else(|| boss(flag).map(After::Boss));
    }
}

/// Roadside merchants share a name: add the region, or the nearest grace if a region has two.
pub fn tell_apart(data: &mut MarkerData, graces: &[Marker]) {
    let mut by_name: BTreeMap<Names, Vec<usize>> = BTreeMap::new();
    for (i, c) in data.characters.iter().enumerate() {
        if !c.shop.is_empty() {
            by_name.entry(c.name.clone()).or_default().push(i);
        }
    }
    for same in by_name.values().filter(|same| same.len() > 1) {
        let place = |i: usize| {
            let id = &data.characters[i].id;
            data.markers
                .iter()
                .find(|m| m.place.as_ref().is_some_and(|p| p.person == *id))
        };
        let regions: Vec<Option<String>> = same
            .iter()
            .map(|&i| place(i).and_then(|m| m.region.clone()))
            .collect();
        let names: Vec<(usize, Names)> = same
            .iter()
            .zip(&regions)
            .filter_map(|(&i, region)| {
                let marker = place(i)?;
                let alone = regions.iter().filter(|r| *r == region).count() == 1;
                let region = region.as_ref().and_then(|r| data.regions.get(r));
                let distance =
                    |g: &&Marker| (g.pos[0] - marker.pos[0]).hypot(g.pos[2] - marker.pos[2]) as u64;
                let grace = graces
                    .iter()
                    .filter(|g| g.layer == marker.layer)
                    .min_by_key(distance);
                let by = if alone {
                    region
                } else {
                    grace.map(|g| &g.name)
                }?;
                let name = marker.name.iter().map(|(language, name)| {
                    let by = tracker_core::localized(by, language);
                    (language.clone(), format!("{name}, {by}"))
                });
                Some((i, name.collect()))
            })
            .collect();
        for (i, name) in names {
            let id = data.characters[i].id.clone();
            for m in &mut data.markers {
                if m.place.as_ref().is_some_and(|p| p.person == id) {
                    m.name.clone_from(&name);
                }
            }
            data.characters[i].name = name;
        }
    }
}

// The event consumes a key, and the neighbouring call 90005605 sets the destination.
fn waygate(map: &super::Map, run: &Run) -> Option<&'static str> {
    if !run.all((2003, 24)).any(|a| a == [3, 8186, 1]) {
        return None;
    }
    let warp = map
        .runs
        .iter()
        .find(|r| r.event == 90005605 && r.args.get(2).is_some())?;
    match warp.args[2] {
        13002509 => Some("hint.farum"),
        12022210 => Some("hint.nokron"),
        10012690 => Some("hint.chapel"),
        2046464500 => Some("hint.rauh"),
        _ => None,
    }
}

// At the festival and special DLC signs the interaction object stands apart from the helper.
fn special_sign(run: &Run) -> Option<(u32, u32, u32)> {
    match (run.event, run.args.as_slice()) {
        (1252382200, &[npc, _, _, _, _, sign, ..]) => {
            let boss = *run.all((1003, 2)).next()?.get(1)?;
            Some((boss, sign, npc))
        }
        (21012171, &[boss, _, npc, _, sign, ..]) => Some((boss, sign, npc)),
        (2054392480, _) => {
            let boss = *run.all((1003, 2)).next()?.get(1)?;
            let sign = run.all((3, 24)).find_map(|a| match a {
                [_, 209520, sign] => Some(*sign),
                _ => None,
            })?;
            Some((boss, sign, 2054390700))
        }
        _ => None,
    }
}

/// Fights where one helper has several signs: victory flag and the points the fight starts from.
/// For Radahn that's where the host lands, for the others the regions behind the fog.
const ENTRANCES: [(u32, &[u32]); 3] = [
    (1252380800, &[1051382300]),
    (1252520800, &[1052532800, 1052532801]),
    (13000850, &[13002850, 13002852, 13002853]),
];

/// Imp statues, Martyr Effigies and character summoning signs.
pub fn statues(scene: &Scene, items: &[Marker]) -> Vec<Marker> {
    let mut markers = vec![];
    let mut taken = BTreeSet::new();
    // Fight flag and entry point.
    let mut entrances = vec![];
    for map in scene.maps {
        for &(id, [x, y, z]) in &map.file.points {
            let Some((flag, _)) = ENTRANCES.iter().find(|(_, ids)| ids.contains(&id)) else {
                continue;
            };
            let pos = [x + map.shift, y, z + map.shift];
            if let Some(place) = scene.world.conversions.place(map.id, pos) {
                entrances.push((*flag, place.pos));
            }
        }
    }
    let mut signs = vec![];
    for map in scene.maps {
        for run in &map.runs {
            let destination = waygate(map, run);
            let special = special_sign(run);
            let (category, flag, entity) = if let Some((boss, sign, _)) = special {
                ("summoning_sigil", boss, sign)
            } else {
                match (run.event, run.args.as_slice()) {
                    (IMP_EVENT, &[flag, entity, ..]) => ("imp_seal_statue", flag, entity),
                    (SIGN_EVENT | 1052532400, &[boss, _, _, entity, ..]) => {
                        ("summoning_sigil", boss, entity)
                    }
                    (_, &[flag, entity, ..]) if destination.is_some() => {
                        ("imp_seal_statue", flag, entity)
                    }
                    _ => continue,
                }
            };
            let Some(&spot) = scene.entities.get(&entity) else {
                continue;
            };
            if flag == 0 || !taken.insert((category, entity)) {
                continue;
            }
            let [own_map, object] = scene.object(spot);
            let sign = category == "summoning_sigil";
            let (id, name) = if sign {
                let helper = special.map_or(entity, |(_, _, npc)| npc);
                // The copy of Lionel in the wasteland has an empty name in NpcParam.
                let npc = if helper == 1052380320 {
                    scene.tables.lionel.clone()
                } else {
                    scene
                        .entities
                        .get(&helper)
                        .and_then(|&s| scene.npc(s))
                        .map(|n| n.name.clone())
                        .unwrap_or_default()
                };
                (format!("sign:{own_map}:{object}"), npc)
            } else {
                let name = names_of("Статуя беса", "Imp Statue");
                (format!("imp:{flag}"), name)
            };
            let name = if name.is_empty() {
                names_of("Знак призыва", "Summon Sign")
            } else {
                name
            };
            if let Some(mut marker) = scene.marker(id, category, name, spot) {
                if sign {
                    marker.until = Some(Until {
                        moves: false,
                        flag,
                        text: names_of("победа над боссом", "the boss is defeated"),
                    });
                    let distance = entrances
                        .iter()
                        .filter(|(boss, _)| *boss == flag)
                        .map(|(_, p)| (marker.pos[0] - p[0]).hypot(marker.pos[2] - p[2]))
                        .fold(f64::INFINITY, f64::min);
                    signs.push((distance, marker));
                    continue;
                } else {
                    marker.flag = Some(flag);
                    if let Some(hint) = destination {
                        let key = &scene.tables.imbued_key;
                        marker.links = items
                            .iter()
                            .filter(|m| !key.is_empty() && m.name == *key)
                            .map(|m| m.id.clone())
                            .collect();
                        marker.note = names_of(hint, hint);
                        markers.push(marker);
                        continue;
                    }
                    let (ru, en) = if scene.model(spot) == Some(IMP_TWO_KEYS) {
                        ("Нужно 2 мечевидных ключа", "Takes 2 Stonesword Keys")
                    } else {
                        ("Нужен 1 мечевидный ключ", "Takes 1 Stonesword Key")
                    };
                    marker.note = names_of(ru, en);
                }
                markers.push(marker);
            }
        }
    }
    // The first sign of each pair in the file is the
    // closest to the entrance: the map draws that one.
    signs.sort_by(|a, b| a.0.total_cmp(&b.0));
    markers.extend(signs.into_iter().map(|(_, sign)| sign));
    for &(flag, map, pos) in &scene.tables.pools {
        let Some(at) = scene.world.conversions.place(map, pos) else {
            continue;
        };
        let layer = layer(map, at.dlc);
        let name = names_of("Омут призыва", "Martyr Effigy");
        let id = format!("effigy:{flag}");
        let mut pool = marker(id, "martyr_effigy", name, layer, at, map, Some(flag));
        pool.region = scene.world.region(map, layer, at.pos);
        pool.parent = scene.world.dungeon(map, at);
        markers.push(pool);
    }
    markers
}

/// `SignPuddleParam`: the row id is the activation flag, then tile and position.
pub fn pool(flag: u32, row: crate::bytes::Bytes) -> crate::Result<(u32, MapId, [f64; 3])> {
    let map = MapId([row.u8(0x10)?, row.u8(0x11)?, row.u8(0x12)?]);
    let pos = [row.f32(0x14)?, row.f32(0x18)?, row.f32(0x1C)?];
    Ok((flag, map, pos))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(code: &[((u32, u32), &[u32])]) -> Run {
        Run {
            event: 0,
            args: vec![],
            code: code.iter().map(|(c, a)| (*c, a.to_vec())).collect(),
        }
    }

    #[test]
    fn festival_uses_the_sign_not_the_actor() {
        let mut event = run(&[((1003, 2), &[256, 99])]);
        event.event = 1252382200;
        event.args = vec![10, 0, 20, 21, 22, 30, 40];
        assert_eq!(special_sign(&event), Some((99, 30, 10)));
        event.args[5] = 31;
        assert_eq!(special_sign(&event), Some((99, 31, 10)));
        event.code.clear();
        assert_eq!(special_sign(&event), None);
    }

    #[test]
    fn teachers_flags_name_the_book() {
        assert_eq!(given_book(1_037_469_316), Some(8866), "Miriel");
        assert_eq!(given_book(11_109_874), Some(8855), "Corhyn");
        assert_eq!(given_book(1_044_369_250), Some(8866), "Sellen");
        assert_eq!(given_book(1_037_469_302), None, "no such scroll");
        assert_eq!(given_book(9104), None);
    }

    #[test]
    fn script_hides_the_character_by_flags() {
        let off = |want| vec![vec![Cond::flag(77, want)]];
        // Skip the disable while flag 77 is set: no GotoIf needed, SkipIf is enough.
        let skip = run(&[
            ((1003, 1), &[0x0101, 77]),
            ((2004, 5), &[500, 0]),
            ((2004, 5), &[999, 0]),
        ]);
        assert_eq!(hidden(&[skip], 500), Some(off(false)));
        // Wait for the flag through the main group, then enable.
        let wait = run(&[
            ((2004, 5), &[500, 0]),
            ((1003, 2), &[0x0001, 77]),
            ((2004, 5), &[500, 1]),
        ]);
        assert_eq!(hidden(&[wait], 500), Some(off(false)));
        assert_eq!(hidden(&[run(&[((2004, 5), &[500, 1])])], 500), Some(vec![]));
    }

    #[test]
    fn a_place_that_no_flags_show_is_noticed() {
        let off = |want| vec![Cond::flag(7, want)];
        let free = BTreeMap::new();
        assert!(can_show(&[off(true)], &free));
        assert!(!can_show(&[off(true), off(false)], &free));
        assert!(!can_show(&[off(false)], &[(7, false)].into()));
        assert_eq!(block_in([3220, 3221, 3705].into()), Some(3220));
        assert_eq!(block_in([4320, 4325].into()), None);
    }

    #[test]
    fn leaving_is_proved_by_conditions_and_by_the_cutting_event() {
        let place = |off: &[(u32, bool)]| Place {
            person: "p".into(),
            hidden: vec![off.iter().map(|&(f, v)| vec![Cond::flag(f, v)]).collect()],
        };
        // The first spot vanishes with flag 300, the second appears with it.
        let (old, new) = (place(&[(300, true)]), place(&[(300, false)]));
        let found = leaving(&[&old, &new], &BTreeMap::new(), None, [].iter());
        let until = found[0].as_ref().map(|u| (u.flag, u.moves));
        assert_eq!((until, &found[1]), (Some((300, true)), &None));
        // The event after Godrick wipes the steps of block 3900
        // and sets step 3906: the spot of step 3905 empties.
        let story = run(&[
            ((3, 0), &[0x0100, 9101]),
            ((2003, 63), &[3900, 3919, 0]),
            ((2003, 66), &[0, 3906, 1]),
        ]);
        let step = place(&[(3905, false)]);
        // The event only leaves an ordinary character
        // alone if the block start is clear, and it's set.
        let peaceful = [(3901, false)].into();
        let found = leaving(&[&step], &peaceful, Some(3900), [story].iter());
        let until = found[0].as_ref().map(|u| (u.flag, u.moves));
        assert_eq!(until, Some((9101, false)));
    }

    #[test]
    fn doubt_never_hides() {
        let disable: ((u32, u32), &[u32]) = ((2004, 5), &[500, 0]);
        let enable: ((u32, u32), &[u32]) = ((2004, 5), &[500, 1]);
        // A skip on a non-flag condition: disabled on one branch only.
        let unknown = run(&[
            disable,
            ((3, 35), &[5]),
            ((1000, 1), &[0x0005_0101]),
            enable,
        ]);
        assert_eq!(hidden(&[unknown], 500), Some(vec![]));
        // One event always disables, another enables by flag: disabled only without the flag.
        let other = run(&[((1003, 2), &[0x0000, 77]), enable]);
        let off = Some(vec![vec![Cond::flag(77, false)]]);
        assert_eq!(hidden(&[run(&[disable]), other], 500), off);
    }

    #[test]
    fn leftover_copy_is_dropped_but_an_unread_condition_is_not() {
        // Disabled and never enabled again.
        assert_eq!(hidden(&[run(&[((2004, 5), &[500, 0])])], 500), None);
        // Enables, waits for a non-flag condition (main
        // group) and disables: the character is there.
        let reader = run(&[
            ((2004, 5), &[500, 1]),
            ((3, 23), &[0, 500]),
            ((2004, 5), &[500, 0]),
        ]);
        assert_eq!(hidden(&[reader], 500), Some(vec![]));
    }
}
