//! What goes over markers: the opened heap, lines,
//! quest steps, the character, the tooltip. And clicks.

use std::{
    f64::consts::{PI, TAU},
    time::{Duration, Instant},
};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use tracker_core::{
    PLAYER,
    fans::{FAR, NEAR},
    map::UNGROUPED_ZOOM,
};

use super::{FOCUS_ZOOM, Fan, Flight, Glide, Hit, MapView, distance};
use crate::{i18n::t, tracker::Tracker};

/// Markers of an opened heap and the rings they stand on.
const DISC: f64 = 16.0;
const FIRST_RING: f64 = 44.0;
const NEXT_RING: f64 = 38.0;
/// How much bigger the hovered marker is.
const DISC_HOVER: f64 = 1.15;
/// Gap between the opened heap and the panel, card and window edges.
const FAN_EDGE: f64 = 8.0;
/// At the top it stays below the layer buttons.
pub(super) const FAN_TOP: f64 = 48.0;

const LINK_ARROW: f64 = 12.0;
const DARK: u32 = 0x12100d;

const PLAYER_RADIUS: f64 = 21.0;
const PLAYER_COLOR: u32 = 0x4ff0ff;
/// Side of the figure: the margins around it in the game image are cut off on load.
const PLAYER_SIDE: f32 = 38.0;
/// The visible middle of the figure is left of and above the picture's middle: the picture is
/// shifted by this much.
const PLAYER_SHIFT: f32 = 1.0;
/// Two rings spreading from the character after "I'm here".
const CALL_TIME: Duration = Duration::from_millis(700);
const CALL_REACH: f32 = 70.0;

/// An opened heap on screen: disc centre and radius, markers and their places.
pub(super) struct Spread {
    pub middle: [f64; 2],
    pub radius: f64,
    pub items: Vec<(usize, [f64; 2])>,
}

impl MapView {
    /// The disc stays fully in the window and, if it fits, out from under the panel and card.
    pub(super) fn spread(&self, tracker: &Tracker, fan: &Fan) -> Option<Spread> {
        let markers = fan.members.iter().filter_map(|id| tracker.index_of(id));
        let markers: Vec<usize> = markers.collect();
        let offsets = fan_offsets(markers.len());
        let last = offsets.last()?;
        let radius = distance(*last, [0.0; 2]) + DISC + 10.0;
        let place = self.camera.to_screen(fan.place);
        let [width, height] = self.camera.viewport;
        let sides = [
            [
                f64::from(tracker.left_edge()),
                width - f64::from(tracker.right_edge()),
            ],
            [FAN_TOP, height],
        ];
        let whole = [width, height];
        let middle: [f64; 2] = [0, 1].map(|i| {
            let between = |[from, to]: [f64; 2]| {
                let (min, max) = (from + radius + FAN_EDGE, to - radius - FAN_EDGE);
                (min <= max).then(|| place[i].clamp(min, max))
            };
            between(sides[i])
                .or_else(|| between([0.0, whole[i]]))
                .unwrap_or(whole[i] / 2.0)
        });
        let items = markers.into_iter().zip(offsets);
        let items = items.map(|(i, [x, y])| (i, [middle[0] + x, middle[1] + y]));
        Some(Spread {
            middle,
            radius,
            items: items.collect(),
        })
    }

    #[cfg(test)]
    pub(super) fn fanned(&self, tracker: &Tracker) -> Vec<(usize, [f64; 2])> {
        let spread = self.fan.as_ref().and_then(|fan| self.spread(tracker, fan));
        spread.map_or(vec![], |s| s.items)
    }

    pub(super) fn paint_fan(&self, window: &mut Window, cx: &mut App) {
        let tracker = self.tracker.read(cx);
        let Some(fan) = self.fan.as_ref().or(self.closing.as_ref()) else {
            return;
        };
        let Some(spread) = self.spread(tracker, fan) else {
            return;
        };
        let t = f64::from(self.fan_shown());
        let shown = |p: [f64; 2]| [0, 1].map(|i| spread.middle[i] + (p[i] - spread.middle[i]) * t);
        let under = self.cursor.filter(|_| self.fan.is_some());
        let under = under.map(|cursor| self.under(tracker, cursor).0);

        let side = px((2.0 * spread.radius * t) as f32);
        window.paint_quad(quad(
            Bounds::centered_at(self.to_window(spread.middle), size(side, side)),
            side / 2.,
            rgb(DARK).opacity(0.82),
            px(0.),
            transparent_black(),
            BorderStyle::Solid,
        ));
        // Lines go to the markers' real places, shifted along with the disc.
        let place = self.camera.to_screen(fan.place);
        for &(i, center) in &spread.items {
            let pos = tracker.marker(i).pos;
            let real = self.camera.to_screen([pos[0], pos[2]]);
            let real = [0, 1].map(|k| real[k] + spread.middle[k] - place[k]);
            let mut path = PathBuilder::stroke(px(1.));
            path.move_to(self.to_window(real));
            path.line_to(self.to_window(shown(center)));
            if let Ok(path) = path.build() {
                window.paint_path(path, white().opacity(0.35));
            }
        }
        for &(i, center) in &spread.items {
            let hovered = under == Some(Hit::Fanned(i));
            let scale = if hovered { DISC_HOVER } else { 1.0 };
            self.paint_disc(i, shown(center), DISC * scale, window, cx);
        }
    }

    /// What is under a screen point, with its centre and radius.
    pub(super) fn under(&self, tracker: &Tracker, screen: [f64; 2]) -> (Hit, [f64; 2], f64) {
        if let Some(fan) = &self.fan
            && let Some(spread) = self.spread(tracker, fan)
        {
            let mut items = spread.items.iter().rev();
            if let Some(&(i, center)) = items.find(|(_, p)| distance(*p, screen) <= DISC) {
                return (Hit::Fanned(i), center, DISC);
            }
            if distance(spread.middle, screen) <= spread.radius {
                return (Hit::Disc, spread.middle, spread.radius);
            }
        }
        // What was drawn last is on top.
        let mut drawn = self.drawn.iter().rev();
        match drawn.find(|(center, radius, _)| distance(*center, screen) <= radius + 1.0) {
            Some((center, radius, hit)) => (hit.clone(), *center, *radius),
            None => (Hit::Nothing, screen, 0.0),
        }
    }

    pub(super) fn hit(&self, tracker: &Tracker, screen: [f64; 2]) -> Hit {
        self.under(tracker, screen).0
    }

    /// Marker name or number of markers under the cursor.
    pub(super) fn paint_label(&self, window: &mut Window, cx: &mut App) {
        let Some(cursor) = self.cursor.filter(|_| self.drag.is_none()) else {
            return;
        };
        let tracker = self.tracker.read(cx);
        let (hit, center, radius) = self.under(tracker, cursor);
        let text = match &hit {
            Hit::Marker(i) | Hit::Fanned(i) => tracker.name(*i),
            Hit::Group(_, items) => t!("map.group", count = items.len()),
            Hit::Disc | Hit::Nothing => return,
        };
        // Under a drop there's also the tip, a circle has none.
        let drop = matches!(hit, Hit::Marker(_)) && radius > NEAR;
        let theme = cx.theme();
        let (background, border) = (theme.background, theme.border);
        let mut style = window.text_style();
        style.color = theme.foreground;
        let run = style.to_run(text.len());
        let line = window.text_system().shape_line(text, px(13.), &[run], None);
        let (width, height) = (f64::from(line.width()) + 20.0, 26.0);
        let [right, bottom] = self.camera.viewport;
        let left = (center[0] - width / 2.0).min(right - width).max(0.0);
        let top = center[1] + radius + if drop { 16.0 } else { 8.0 };
        let top = top.min(bottom - height).max(0.0);
        let origin = self.to_window([left, top]);
        window.paint_quad(quad(
            Bounds::new(origin, size(px(width as f32), px(height as f32))),
            px(8.),
            background,
            px(1.),
            border,
            BorderStyle::Solid,
        ));
        let at = origin + point(px(10.), px(4.));
        let painted = line.paint(at, px(18.), TextAlign::Left, None, window, cx);
        debug_assert!(painted.is_ok(), "{painted:?}");
    }

    /// Click on a number: fly closer until it splits, and if it won't split, open it.
    pub(super) fn fly(&mut self, place: [f64; 2], markers: &[usize], cx: &mut Context<Self>) {
        let tracker = self.tracker.read(cx);
        let zoom = self.camera.zoom;
        let split = self.scene.split_zoom(place, markers, zoom);
        let members = || {
            let ids = markers.iter().map(|&i| tracker.marker(i).id.clone());
            ids.collect::<Vec<_>>()
        };
        let (zoom, fan) = match split {
            Some(split) => (split.max(zoom * 2.0), vec![]),
            None if zoom >= UNGROUPED_ZOOM => {
                self.fan = Some(Fan {
                    place,
                    members: members(),
                    zoom,
                    since: Instant::now(),
                });
                return;
            }
            None => (FOCUS_ZOOM, members()),
        };
        self.glide = Some(Glide {
            cursor: self.camera.to_screen(place),
            zoom: self.camera.clamp_zoom(zoom),
            last: Instant::now(),
            flight: Some(Flight { anchor: place, fan }),
        });
    }

    /// A line between tips. At a circle it stops short
    /// of the edge: under it the line isn't visible.
    pub(super) fn link_line(
        &self,
        tracker: &Tracker,
        from: usize,
        to: usize,
    ) -> Option<[[f64; 2]; 2]> {
        let place = |i: usize| {
            let marker = tracker.marker(i);
            (marker.layer == self.layer)
                .then(|| self.camera.to_screen([marker.pos[0], marker.pos[2]]))
        };
        let gap = if self.is_near() { 0.0 } else { FAR + 3.0 };
        link_ends(place(from)?, place(to)?, 0.0, gap)
    }

    pub(super) fn paint_links(&mut self, window: &mut Window, cx: &mut App) {
        let tracker = self.tracker.read(cx);
        let Some((from, mut markers)) = self.links(tracker) else {
            return;
        };
        for &to in &markers {
            self.paint_link(tracker, from, to, window);
        }
        markers.push(from);
        self.paint_apart(&markers, window, cx);
    }

    fn paint_link(&self, tracker: &Tracker, from: usize, to: usize, window: &mut Window) {
        let Some([start, end]) = self.link_line(tracker, from, to) else {
            return;
        };
        let along = [0, 1].map(|i| (end[i] - start[i]) / distance(start, end));
        let at = |back: f64, side: f64| {
            self.to_window([
                end[0] - along[0] * back - along[1] * side,
                end[1] - along[1] * back + along[0] * side,
            ])
        };
        let arrow = |window: &mut Window, mut path: PathBuilder, color: Hsla| {
            path.move_to(at(0.0, 0.0));
            path.line_to(at(LINK_ARROW, LINK_ARROW * 0.55));
            path.line_to(at(LINK_ARROW, -LINK_ARROW * 0.55));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        // Light with a dark outline reads on any terrain.
        let dark = Hsla::from(rgb(DARK));
        for (width, color) in [(5.0, dark), (2.0, white())] {
            let mut path = PathBuilder::stroke(px(width));
            path.move_to(self.to_window(start));
            path.line_to(at(LINK_ARROW * 0.6, 0.0));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
        arrow(window, PathBuilder::stroke(px(4.0)), dark);
        arrow(window, PathBuilder::fill(), white());
    }

    /// Steps of the open quest on this map: place, marker, numbers. Nearly coincident places are
    /// gathered under one marker, the current step on top.
    pub(super) fn step_marks(&self, tracker: &Tracker) -> Vec<([f64; 2], usize, Vec<usize>)> {
        let mut marks: Vec<([f64; 2], usize, Vec<usize>)> = vec![];
        for (i, mut steps) in tracker.quest_marks() {
            let marker = tracker.marker(i);
            if marker.layer != self.layer {
                continue;
            }
            let center = self.camera.to_screen([marker.pos[0], marker.pos[2]]);
            marks.retain(|(other, _, numbers)| {
                let apart = distance(*other, center) > self.head();
                if !apart {
                    steps.extend(numbers);
                }
                apart
            });
            steps.sort_unstable();
            marks.push((center, i, steps));
        }
        marks
    }

    pub(super) fn paint_steps(&mut self, window: &mut Window, cx: &mut App) {
        let marks = self.step_marks(self.tracker.read(cx));
        for (_, i, steps) in marks {
            let (head, radius) = self.paint_apart(&[i], window, cx)[0];
            let text = steps.iter().map(usize::to_string).collect::<Vec<_>>();
            let below = [head[0], head[1] + radius + 2.0];
            self.paint_badge(below, text.join(", ").into(), window, cx);
        }
    }

    /// Badge with step numbers under the marker head.
    fn paint_badge(&self, middle: [f64; 2], text: SharedString, window: &mut Window, cx: &mut App) {
        let mut style = window.text_style();
        style.color = rgb(0x111111).into();
        style.font_weight = FontWeight::SEMIBOLD;
        let run = style.to_run(text.len());
        let line = window.text_system().shape_line(text, px(11.), &[run], None);
        let middle = self.to_window(middle);
        window.paint_quad(quad(
            Bounds::centered_at(middle, size(line.width() + px(11.), px(19.))),
            px(5.),
            white(),
            px(1.5),
            rgb(DARK),
            BorderStyle::Solid,
        ));
        let at = middle - point(line.width() / 2., px(7.));
        let painted = line.paint(at, px(14.), TextAlign::Left, None, window, cx);
        debug_assert!(painted.is_ok(), "{painted:?}");
    }

    pub(super) fn paint_player(&mut self, window: &mut Window, cx: &mut App) {
        let tracker = self.tracker.read(cx);
        let player = tracker.player.filter(|p| p.0 == self.layer);
        let Some((_, place)) = player.filter(|_| !tracker.view().hide_player) else {
            return;
        };
        // On a whole point: the circles and the figure round the same way and don't drift apart.
        let center = self.to_window(self.camera.to_screen(place));
        let center = center.map(|v| v.round());
        let circle = |radius: f32, fill: Hsla, width: f32, line: Hsla| {
            let side = px(2.0 * radius);
            quad(
                Bounds::centered_at(center, size(side, side)),
                side / 2.,
                fill,
                px(width),
                line,
                BorderStyle::Solid,
            )
        };
        let radius = PLAYER_RADIUS as f32;
        let color = Hsla::from(rgb(PLAYER_COLOR));
        if let Some(since) = self.call {
            let passed = since.elapsed().as_secs_f32() / CALL_TIME.as_secs_f32();
            if passed < 2.0 {
                let part = passed.fract();
                let reach = radius + part * CALL_REACH + 2.5;
                let line = color.opacity(1.0 - part);
                window.paint_quad(circle(reach, transparent_black(), 5.0, line));
                window.request_animation_frame();
            } else {
                self.call = None;
            }
        }
        window.paint_quad(circle(radius + 3.0, rgb(DARK).into(), 0.0, color));
        window.paint_quad(circle(radius + 2.0, rgb(0x101114).into(), 4.0, color));
        let pixels = (PLAYER_SIDE * window.scale_factor()).round() as u32;
        let Some(image) = self.icons.bare(PLAYER, pixels) else {
            return;
        };
        let middle = center + point(px(PLAYER_SHIFT), px(PLAYER_SHIFT));
        let bounds = Bounds::centered_at(middle, size(px(PLAYER_SIDE), px(PLAYER_SIDE)));
        let painted = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
        debug_assert!(painted.is_ok(), "{painted:?}");
    }

    /// How close to zoom on a place so that the nearest other marker separates from it.
    pub(super) fn close_enough(&self, place: [f64; 2]) -> f64 {
        const APART: f64 = 42.0;
        let near = self.scene.index.near(0, place, APART / FOCUS_ZOOM);
        let apart = near.iter().map(|node| distance(node.pos, place));
        // Those on the same point won't separate at any zoom.
        let nearest = apart.filter(|&d| d > 3.0).fold(f64::MAX, f64::min);
        (APART / nearest).clamp(FOCUS_ZOOM, 2.0)
    }

    /// Zooms out so the nearest linked marker fits on screen too. If it's far,
    /// doesn't zoom out so much that the marker itself can't be made out.
    pub(super) fn with_links(&self, tracker: &Tracker, place: [f64; 2], zoom: f64) -> f64 {
        const FARTHEST: f64 = 0.3;
        let [width, height] = self.camera.viewport;
        let sides = f64::from(tracker.left_edge().max(tracker.right_edge()));
        let room = (width - 2.0 * sides).max(200.0);
        let markers = tracker.active_marker().map_or(vec![], |i| tracker.lines(i));
        let far = markers.into_iter().filter_map(|j| {
            let marker = tracker.marker(j);
            let [dx, dy] = [marker.pos[0] - place[0], marker.pos[2] - place[1]].map(f64::abs);
            let far = (dx / room).max(dy / height);
            (marker.layer == self.layer && far > 0.0).then_some(far)
        });
        match far.min_by(f64::total_cmp) {
            Some(far) => (0.36 / far).clamp(FARTHEST, zoom.max(FARTHEST)),
            None => zoom,
        }
    }

    /// The card covered the selected marker: the map moves so it can be seen.
    pub(super) fn move_from_under_the_card(&mut self, cx: &mut Context<Self>) {
        let tracker = self.tracker.read(cx);
        let Some(i) = tracker.active_marker() else {
            return;
        };
        let pos = tracker.marker(i).pos;
        let anchor = [pos[0], pos[2]];
        let screen = self.camera.to_screen(anchor);
        let edge = self.camera.viewport[0] - f64::from(tracker.right_edge()) - 40.0;
        if self.fan.is_none() && screen[0] > edge {
            self.glide = Some(Glide {
                cursor: screen,
                zoom: self.camera.zoom,
                last: Instant::now(),
                flight: Some(Flight {
                    anchor,
                    fan: vec![],
                }),
            });
        }
    }
}

/// Ends of a line between markers; `None` if they nearly coincide and there's nothing to connect.
pub(super) fn link_ends(a: [f64; 2], b: [f64; 2], from: f64, to: f64) -> Option<[[f64; 2]; 2]> {
    let length = distance(a, b);
    (length > from + to + 2.0 * LINK_ARROW).then(|| {
        let at = |along: f64| [0, 1].map(|i| a[i] + (b[i] - a[i]) * along / length);
        [at(from), at(length - to)]
    })
}

/// Places of an opened heap's markers around the centre: in rings, the first on top.
pub(super) fn fan_offsets(count: usize) -> Vec<[f64; 2]> {
    let mut offsets = Vec::with_capacity(count);
    let mut radius = FIRST_RING;
    while offsets.len() < count {
        let fits = (2.0 * PI * radius / (2.0 * DISC + 5.0)) as usize;
        let here = fits.min(count - offsets.len());
        for n in 0..here {
            let (sin, cos) = (TAU * n as f64 / here as f64).sin_cos();
            offsets.push([sin * radius, -cos * radius]);
        }
        radius += NEXT_RING;
    }
    offsets
}
