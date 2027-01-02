//! The map: tiles, markers, mouse.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_core::{
    Layer, Viewpoint, Visibility,
    fog::ALL,
    map::{Camera, TILE_PX, TileId, drawn_area},
};

use crate::{
    bench::Bench,
    i18n::t,
    icons::Icons,
    tiles::{TILE_BORDER, TileCache, TileFolder, load_tile},
    tracker::{Slide, Tracker},
    ui::{GAP, float, seg, seg_button},
};

mod body;
mod layers;
mod marks;
mod over;

use body::Bodies;
use marks::{Motion, Scene};

actions!(map, [ToggleFound, ShowSurface, ShowUnderground, ShowDlc]);

const FAN_TIME: Duration = Duration::from_millis(150);
/// While an arrow is shown: how much the map is darkened and how much is left of unrelated markers.
const LINK_SHADE: f32 = 0.45;
const LINK_REST: f32 = 0.35;
/// What is left of other markers while one is selected, to show exactly where it is.
const CHOSEN_REST: f32 = 0.15;
/// A fan closes when the zoom changes by this factor.
const FAN_ZOOM_SLACK: f64 = 1.15;
/// From this zoom a single marker shows the picture of its item.
const PICTURE_ZOOM: f64 = 0.5;
/// These keep their icon even up close: loot must not hide a boss.
const KEEP_ICON: [&str; 4] = ["boss", "great_boss", "invasion", "unique_enemy"];
/// Zoom a jump from search goes to.
const FOCUS_ZOOM: f64 = 0.65;
/// "I'm here" zooms in at least this far.
const HERE_ZOOM: f64 = 0.8;
/// Share of the window a line to the next step takes.
const FIT: f64 = 0.7;
/// How often the map position is written to disk.
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// Mouse movement after which a press counts as a drag, not a click.
const CLICK_SLOP: f64 = 4.0;
/// A wheel notch on Windows is usually three lines, so it changes zoom by 1.4.
const ZOOM_PER_LINE: f64 = 1.12;
/// In a second the remaining distance to the target zoom shrinks e^14 times: a wheel step takes
/// about 0.2 s.
const ZOOM_SPEED: f64 = 14.0;
const PIXELS_PER_LINE: f64 = 40.0;
/// Velocity comes from mouse movement over this time before release.
const FLING_WINDOW: Duration = Duration::from_millis(80);
/// Velocity drops e^5 times in a second.
const FLING_FRICTION: f64 = 5.0;
const FLING_STOP: f64 = 15.0;

/// The underground fades in over the surface.
const LAYER_TIME: Duration = Duration::from_millis(300);
/// Between base game and DLC: fade out and fade in together.
const MAP_TIME: Duration = Duration::from_millis(500);

struct Drag {
    start: [f64; 2],
    moved: bool,
    samples: VecDeque<(Instant, [f64; 2])>,
}

struct Fling {
    /// Pixels per second.
    velocity: [f64; 2],
    last: Instant,
}

/// Smooth wheel zoom towards the point under the cursor, or a flight to a group.
struct Glide {
    cursor: [f64; 2],
    zoom: f64,
    last: Instant,
    flight: Option<Flight>,
}

/// The clicked group: it moves to the middle of the map on the way.
struct Flight {
    anchor: [f64; 2],
    /// Markers to fan out on arrival: zoom can't separate them.
    fan: Vec<String>,
}

/// An opened heap of markers lying almost on one point.
struct Fan {
    /// Position of the heap.
    place: [f64; 2],
    /// Marker ids, bottom to top.
    members: Vec<String>,
    /// Zoom when it was opened.
    zoom: f64,
    /// When it opened, or for a closing one when it closed.
    since: Instant,
}

/// What is under the cursor.
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    /// An icon of the opened fan.
    Fanned(usize),
    /// The fan's disc, not on an icon.
    Disc,
    Marker(usize),
    Group([f64; 2], Arc<[usize]>),
    Nothing,
}

/// The map being left: still visible while the switch runs.
struct Shift {
    layer: Layer,
    camera: Camera,
    scene: Scene,
    start: Instant,
}

/// What is visible in this frame, and how much.
#[derive(Debug, PartialEq)]
struct Look {
    /// The old map is still on screen.
    old: bool,
    underground: f32,
    old_markers: f32,
    markers: f32,
    /// Black veil over everything.
    veil: f32,
}

pub struct MapView {
    tracker: Entity<Tracker>,
    icons: Rc<Icons>,
    focus: FocusHandle,
    camera: Camera,
    layer: Layer,
    shift: Option<Shift>,
    /// Profile and map the camera position belongs to.
    place: (i64, bool),
    /// Top left corner of the map in the window.
    origin: Point<Pixels>,
    tiles: TileCache,
    /// Tile folder; without one a test grid is drawn.
    tile_folder: Option<Arc<TileFolder>>,
    /// Found pieces of the layer pictures; the rest is covered.
    pieces: HashMap<Layer, u32>,
    scene: Scene,
    motion: Motion,
    bodies: Bodies,
    /// Close-up layout being computed in the background.
    fans_task: Option<Task<()>>,
    /// Marker heads of the last frame: centre, radius and what it is.
    drawn: Vec<([f64; 2], f64, Hit)>,
    /// What is under the cursor now.
    hovered: Hit,
    /// When "I'm here" was pressed: rings spread from the character.
    call: Option<Instant>,
    revision: u64,
    /// Total marker count at the last layout.
    count: usize,
    drag: Option<Drag>,
    fling: Option<Fling>,
    glide: Option<Glide>,
    fan: Option<Fan>,
    /// A just closed fan while it fades.
    closing: Option<Fan>,
    cursor: Option<[f64; 2]>,
    /// How faded other markers are because this map has a selected one.
    dim: Slide,
    /// Markers are being drawn semi-transparent.
    faint: bool,
    save_timer: Option<Task<()>>,
    bench: Option<Bench>,
    frame_start: Instant,
    /// The benchmark draws all markers ungrouped.
    ungrouped: bool,
    _observer: Subscription,
}

impl MapView {
    pub fn new(
        tracker: Entity<Tracker>,
        icons: Rc<Icons>,
        tile_folder: Option<Arc<TileFolder>>,
        bench: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut map = Self {
            _observer: cx.observe(&tracker, |this, _, cx| this.sync(cx)),
            tracker,
            icons,
            focus: cx.focus_handle(),
            camera: Camera::default(),
            layer: Layer::Surface,
            shift: None,
            place: (0, false),
            origin: Point::default(),
            tiles: TileCache::new(),
            tile_folder,
            pieces: HashMap::new(),
            scene: Scene::empty(),
            motion: Motion::default(),
            bodies: Bodies::default(),
            fans_task: None,
            drawn: vec![],
            hovered: Hit::Nothing,
            call: None,
            revision: 0,
            count: 0,
            drag: None,
            fling: None,
            glide: None,
            fan: None,
            closing: None,
            cursor: None,
            dim: Slide::at(false),
            faint: false,
            save_timer: None,
            bench: bench.then(Bench::new),
            frame_start: Instant::now(),
            ungrouped: false,
        };
        map.sync(cx);
        map
    }

    /// Picks up changes of marks, filters, layer and profile.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let tracker = self.tracker.read(cx);
        let old_camera = self.camera;
        let mut old_scene = None;

        if self.revision != tracker.revision {
            self.revision = tracker.revision;
            self.pieces = tracker.pieces().clone();
            let mut scene = Scene::new(tracker, &self.icons);
            if !scene.keep_fans(&self.scene) {
                self.fans_task = None;
            }
            old_scene = Some(std::mem::replace(&mut self.scene, scene));
            // Own marker indices shifted: the remembered positions no longer apply to anyone.
            if std::mem::replace(&mut self.count, tracker.count()) != tracker.count() {
                self.motion = Motion::default();
                self.scene.forget();
            }
            // Only markers still on the map stay in the fan.
            if let Some(fan) = &mut self.fan {
                let shown: HashSet<&str> = tracker
                    .shown()
                    .map(|i| tracker.marker(i).id.as_str())
                    .collect();
                fan.members.retain(|id| shown.contains(id.as_str()));
                if fan.members.len() < 2 {
                    self.fan = None;
                }
            }
        }
        let view = tracker.view();
        let place = (tracker.profile.id, view.dlc);
        let old_layer = std::mem::replace(&mut self.layer, view.layer());
        if old_layer != self.layer {
            // shortcut: picking a third map halfway cuts the previous
            // switch off instead of finishing it. Changed your mind
            // halfway: the switch runs backwards from the same point.
            let back = self.shift.take().filter(|s| s.layer == self.layer);
            let passed = back.map_or(Duration::ZERO, |s| {
                shift_time(old_layer, self.layer).saturating_sub(s.start.elapsed())
            });
            // Another profile has its own map and marks, so there's nothing to crossfade.
            self.shift = old_scene
                .filter(|_| self.place.0 == place.0)
                .map(|scene| Shift {
                    layer: old_layer,
                    camera: old_camera,
                    scene,
                    start: Instant::now() - passed,
                });
        }
        if self.place != place {
            self.place = place;
            let saved = if view.dlc {
                view.dlc_view
            } else {
                view.base_view
            };
            (self.camera.center, self.camera.zoom) = (saved.center, saved.zoom);
            self.camera.area = drawn_area(view.layer());
            self.camera.settle();
            (self.fling, self.glide) = (None, None);
            (self.fan, self.closing) = (None, None);
        }
        if old_layer != self.layer {
            self.motion = Motion::default();
            self.drawn.clear();
            (self.fan, self.closing) = (None, None);
        }
        if let Some(anchor) = tracker.travel {
            let here = tracker.called;
            let closer = if here {
                HERE_ZOOM
            } else {
                // The found one stands as its own drop instead of hiding in a number.
                let own = tracker
                    .active_marker()
                    .and_then(|i| self.scene.drop_zoom(i));
                self.close_enough(anchor).max(own.unwrap_or(0.0))
            };
            let mut zoom = self.camera.zoom.max(closer);
            if !here && tracker.fit.is_none() {
                zoom = self.with_links(tracker, anchor, zoom);
            }
            for (size, room) in tracker.fit.iter().flatten().zip(self.camera.viewport) {
                zoom = zoom.min(FIT * room / size.max(1.0));
            }
            self.close_fan(cx);
            self.fling = None;
            self.glide = Some(Glide {
                cursor: self.camera.to_screen(anchor),
                zoom: self.camera.clamp_zoom(zoom),
                last: Instant::now(),
                flight: Some(Flight {
                    anchor,
                    fan: vec![],
                }),
            });
            if here {
                self.call = Some(Instant::now());
            }
            self.tracker.update(cx, |tracker, _| {
                (tracker.travel, tracker.called) = (None, false);
            });
        }
        cx.notify();
    }

    /// Remembers the map position and saves it soon.
    fn moved(&mut self, cx: &mut Context<Self>) {
        let viewpoint = Viewpoint {
            center: self.camera.center,
            zoom: self.camera.zoom,
        };
        // No notify: panels don't care about the map position.
        self.tracker
            .update(cx, |tracker, _| tracker.set_viewpoint(viewpoint));
        if self.save_timer.is_none() {
            self.save_timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAVE_EVERY).await;
                this.update(cx, |this, cx| {
                    this.save_timer = None;
                    this.tracker.update(cx, |tracker, _| tracker.save_view());
                })
                .ok();
            }));
        }
        cx.notify();
    }

    fn set_layer(&mut self, layer: Layer, cx: &mut Context<Self>) {
        self.tracker.update(cx, |tracker, cx| {
            tracker.set_layer(layer);
            cx.notify();
        });
    }

    /// The base map returns to the layer where you left it.
    fn set_dlc(&mut self, dlc: bool, cx: &mut Context<Self>) {
        let underground = self.tracker.read(cx).view().underground;
        self.set_layer(
            match (dlc, underground) {
                (true, _) => Layer::Dlc,
                (false, true) => Layer::Underground,
                (false, false) => Layer::Surface,
            },
            cx,
        );
    }

    fn add_marker(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let place = self.camera.to_world(self.local(event.position));
        let [min, max] = self.camera.area;
        if (0..2).any(|i| place[i] < min[i] || place[i] > max[i]) {
            return;
        }
        self.tracker.update(cx, |tracker, cx| {
            tracker.add_custom(place);
            cx.notify();
        });
    }

    fn local(&self, position: Point<Pixels>) -> [f64; 2] {
        let p = position - self.origin;
        [f64::from(p.x), f64::from(p.y)]
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.local(event.position);
        (self.fling, self.glide) = (None, None);
        self.drag = Some(Drag {
            start,
            moved: false,
            samples: [(Instant::now(), start)].into(),
        });
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let position = self.local(event.position);
        self.cursor = Some(position);
        if !event.dragging() {
            // The button may have been released outside the window.
            self.drag = None;
        }
        let mut panned = false;
        if let Some(drag) = &mut self.drag {
            drag.moved |= distance(position, drag.start) > CLICK_SLOP;
            if drag.moved {
                let last = drag.samples.back().map_or(drag.start, |(_, p)| *p);
                self.camera
                    .pan([position[0] - last[0], position[1] - last[1]]);
                panned = true;
                drag.samples.push_back((Instant::now(), position));
                while drag
                    .samples
                    .front()
                    .is_some_and(|(t, _)| t.elapsed() > FLING_WINDOW)
                {
                    drag.samples.pop_front();
                }
            }
        }
        if panned {
            self.moved(cx);
        }
        let tracker = self.tracker.read(cx);
        let hovered = self.hit(tracker, position);
        // The cursor over empty map changes nothing, so no need to redraw.
        if panned || hovered != self.hovered || tracker.screen.readout {
            self.hovered = hovered;
            cx.notify();
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        if !drag.moved {
            self.click(drag.start, cx);
        } else if self.tracker.read(cx).screen.inertia {
            let now = Instant::now();
            self.fling = fling_velocity(&drag.samples, now).map(|velocity| Fling {
                velocity,
                last: now,
            });
        }
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let lines = match event.delta {
            ScrollDelta::Lines(delta) => f64::from(delta.y),
            ScrollDelta::Pixels(delta) => f64::from(delta.y) / PIXELS_PER_LINE,
        };
        self.fling = None;
        // Quick notches add up: each counts from the zoom not yet reached.
        // The wheel interrupts a flight to a group where the camera is now.
        let (from, last) = self
            .glide
            .as_ref()
            .filter(|g| g.flight.is_none())
            .map_or((self.camera.zoom, Instant::now()), |g| (g.zoom, g.last));
        self.glide = Some(Glide {
            cursor: self.local(event.position),
            zoom: self.camera.clamp_zoom(from * ZOOM_PER_LINE.powf(lines)),
            last,
            flight: None,
        });
        cx.notify();
    }

    fn step_glide(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(mut glide) = self.glide.take() else {
            return;
        };
        let dt = glide.last.elapsed().as_secs_f64();
        glide.last = Instant::now();
        let step = 1.0 - (-ZOOM_SPEED * dt).exp();
        let left = glide.zoom / self.camera.zoom;
        let middle = self.camera.viewport.map(|v| v / 2.0);
        if glide.flight.is_some() {
            glide.cursor = [0, 1].map(|i| glide.cursor[i] + (middle[i] - glide.cursor[i]) * step);
        }
        let arrived = glide.flight.is_none() || distance(glide.cursor, middle) < 0.5;
        let done = left.ln().abs() < 0.001 && arrived;
        let factor = if done { left } else { left.powf(step) };
        match &glide.flight {
            None => self.camera.zoom_at(glide.cursor, factor),
            Some(flight) => {
                if done {
                    glide.cursor = middle;
                }
                // End on the exact zoom: at 0.4999999 instead of 0.5 the groups wouldn't split.
                self.camera.zoom = if done {
                    glide.zoom
                } else {
                    self.camera.clamp_zoom(self.camera.zoom * factor)
                };
                self.camera.center = [0, 1]
                    .map(|i| flight.anchor[i] - (glide.cursor[i] - middle[i]) / self.camera.zoom);
                self.camera.settle();
            }
        }
        if !done {
            self.glide = Some(glide);
            window.request_animation_frame();
        } else if let Some(flight) = glide.flight.filter(|f| f.fan.len() > 1) {
            self.fan = Some(Fan {
                place: flight.anchor,
                members: flight.fan,
                zoom: self.camera.zoom,
                since: Instant::now(),
            });
            window.request_animation_frame();
        }
        self.moved(cx);
    }

    /// A click selects one marker, fans out a heap or flies to a group.
    fn click(&mut self, screen: [f64; 2], cx: &mut Context<Self>) {
        let hit = self.hit(self.tracker.read(cx), screen);
        match hit {
            Hit::Disc => return,
            // A click outside the disc only closes the fan.
            Hit::Fanned(_) => {}
            _ if self.close_fan(cx) => return,
            _ => {}
        }
        let tracker = self.tracker.read(cx);
        let point = self.camera.to_world(screen);
        let selected = match hit {
            Hit::Group(place, markers) => {
                self.fly(place, &markers, cx);
                cx.notify();
                return;
            }
            Hit::Marker(i) | Hit::Fanned(i) => Some(i),
            Hit::Nothing => None,
            Hit::Disc => return,
        };
        // The one picked from a fan needs a line drawn from it, and the fan would cover it.
        if selected.is_some_and(|i| !tracker.lines(i).is_empty()) {
            self.close_fan(cx);
        }
        self.tracker.update(cx, |tracker, cx| {
            let steps = tracker.quest_marks();
            match selected {
                Some(i) if steps.iter().any(|(j, _)| *j == i) => tracker.pick_step(i),
                Some(i) => tracker.select(Some(i)),
                None => tracker.click_empty(point),
            }
            cx.notify();
        });
        self.move_from_under_the_card(cx);
    }

    /// Closes the fan; `false` if there was none.
    pub fn close_fan(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut fan) = self.fan.take() else {
            return false;
        };
        fan.since = Instant::now();
        self.closing = Some(fan);
        cx.notify();
        true
    }

    /// How visible the fan is, 0 to 1: fast at first, soft at the end.
    fn fan_shown(&self) -> f32 {
        let Some(fan) = self.fan.as_ref().or(self.closing.as_ref()) else {
            return 0.0;
        };
        let passed = (fan.since.elapsed().as_secs_f32() / FAN_TIME.as_secs_f32()).min(1.0);
        let t = 1.0 - (1.0 - passed).powi(3);
        if self.fan.is_some() { t } else { 1.0 - t }
    }

    fn step_fling(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(fling) = &mut self.fling else { return };
        let dt = fling.last.elapsed().as_secs_f64();
        fling.last = Instant::now();
        let before = self.camera.center;
        self.camera.pan(fling.velocity.map(|v| v * dt));
        // Hit an edge: velocity on that axis is dropped, and the map keeps sliding along the edge.
        fling.velocity = [0, 1].map(|i| {
            let at_edge = dt > 0.0 && self.camera.center[i] == before[i];
            let slowed = fling.velocity[i] * (-FLING_FRICTION * dt).exp();
            if at_edge { 0.0 } else { slowed }
        });
        if distance(fling.velocity, [0.0; 2]) < FLING_STOP {
            self.fling = None;
        } else {
            window.request_animation_frame();
        }
        self.moved(cx);
    }

    fn look(&self) -> Look {
        let underground = |layer| f32::from(u8::from(layer == Layer::Underground));
        let Some(shift) = &self.shift else {
            return Look {
                old: false,
                underground: underground(self.layer),
                old_markers: 0.0,
                markers: 1.0,
                veil: 0.0,
            };
        };
        let whole = shift_time(shift.layer, self.layer).as_secs_f32();
        let t = (shift.start.elapsed().as_secs_f32() / whole).min(1.0);
        let t = t * t * (3.0 - 2.0 * t);
        if same_map(shift.layer, self.layer) {
            let (from, to) = (underground(shift.layer), underground(self.layer));
            return Look {
                old: false,
                underground: from + (to - from) * t,
                old_markers: 1.0 - t,
                markers: t,
                veil: 0.0,
            };
        }
        // First the old map darkens, then the new one appears out of the dark.
        let old = t < 0.5;
        Look {
            old,
            underground: underground(if old { shift.layer } else { self.layer }),
            old_markers: f32::from(u8::from(old)),
            markers: f32::from(u8::from(!old)),
            veil: 1.0 - (2.0 * t - 1.0).abs(),
        }
    }

    /// Puts the old map in place of the current one for `paint`.
    fn on_old_map(&mut self, paint: impl FnOnce(&mut Self)) {
        let Some(mut shift) = self.shift.take() else {
            return;
        };
        if same_map(shift.layer, self.layer) {
            shift.camera = self.camera;
        } else {
            shift.camera.left = self.camera.left;
            shift.camera.set_viewport(self.camera.viewport);
        }
        let swap = |map: &mut Self, shift: &mut Shift| {
            std::mem::swap(&mut map.layer, &mut shift.layer);
            std::mem::swap(&mut map.camera, &mut shift.camera);
            std::mem::swap(&mut map.scene, &mut shift.scene);
        };
        swap(self, &mut shift);
        paint(self);
        swap(self, &mut shift);
        self.shift = Some(shift);
    }

    /// Moves the camera and prepares tiles. Called first in a frame.
    fn begin_frame(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.frame_start = Instant::now();
        self.motion.begin_frame();
        self.origin = bounds.origin;
        self.camera.left = self.tracker.read(cx).covered_left().into();
        self.camera
            .set_viewport([bounds.size.width.into(), bounds.size.height.into()]);
        self.step_fling(window, cx);
        self.step_glide(window, cx);
        let zoom = self.camera.zoom;
        let changed = |fan: &Fan| (zoom / fan.zoom).ln().abs() > FAN_ZOOM_SLACK.ln();
        if self.fan.as_ref().is_some_and(changed) {
            self.close_fan(cx);
        }
        self.ungrouped = false;
        if let Some(bench) = &mut self.bench {
            match bench.drive(&mut self.camera) {
                Some(ungrouped) => {
                    self.ungrouped = ungrouped;
                    window.request_animation_frame();
                }
                None => {
                    bench.report();
                    self.bench = None;
                    cx.defer(|cx| cx.quit());
                }
            }
        }
        // The previous frame is on screen already, its tiles are still marked as needed.
        for image in self.tiles.evict() {
            cx.drop_image(image, Some(window));
        }
        self.tiles.begin_frame();
        self.load_tiles(window, cx);
    }

    fn load_tiles(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The underground lies over a darkened surface, as in the game.
        let layers: &[Layer] = match self.layer {
            Layer::Underground => &[Layer::Surface, Layer::Underground],
            Layer::Surface => &[Layer::Surface],
            Layer::Dlc => &[Layer::Dlc],
        };
        // Coarsest tile first so there are no holes.
        let root = TileId {
            level: 0,
            x: 0,
            y: 0,
        };
        let level = self.camera.tile_level(f64::from(window.scale_factor()));
        let visible = self.camera.visible_tiles(level);
        let roots = layers.iter().map(|&layer| (layer, root));
        let rest = layers
            .iter()
            .flat_map(|&layer| visible.iter().map(move |&id| (layer, id)));
        let keys = roots.chain(rest);
        let keys = keys.map(|(layer, id)| (layer, self.found_pieces(layer), id));
        let keys: Vec<_> = keys.collect();
        for key in self.tiles.start_loading(keys) {
            let folder = self.tile_folder.clone();
            cx.spawn(async move |this, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move { load_tile(folder.as_deref(), key) })
                    .await;
                this.update(cx, |this, cx| {
                    this.tiles.finish_loading(key, image);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    fn found_pieces(&self, layer: Layer) -> u32 {
        self.pieces.get(&layer).copied().unwrap_or(ALL)
    }

    /// Draws a layer's tiles, clipped to the drawn part of the map.
    fn paint_tiles(&mut self, layer: Layer, window: &mut Window) {
        // The blank tile background around the art is not
        // shown; the window background is used instead.
        let [min, max] = self
            .camera
            .area
            .map(|p| self.to_window(self.camera.to_screen(p)));
        let scale = window.scale_factor();
        let snap = |v: Pixels, round: fn(f32) -> f32| px(round(f32::from(v) * scale) / scale);
        let bounds = Bounds::from_corners(
            min.map(|v| snap(v, f32::ceil)),
            max.map(|v| snap(v, f32::floor)),
        );
        let level = self.camera.tile_level(f64::from(scale));
        let found = self.found_pieces(layer);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if layer == Layer::Underground {
                window.paint_quad(fill(window.content_mask().bounds, black().opacity(0.72)));
            }
            for id in self.camera.visible_tiles(level) {
                if let Some((source, image)) = self.tiles.best((layer, found, id)) {
                    let whole = self.tile_bounds(source, scale);
                    let border = whole.size.width * (TILE_BORDER as f32 / TILE_PX as f32);
                    let whole = whole.dilate(border);
                    // The coarse tile is drawn whole, but only the
                    // part in place of the wanted one is visible.
                    let painted = window.paint_image(
                        self.tile_bounds(id, scale),
                        whole,
                        Corners::default(),
                        image,
                        0,
                        false,
                    );
                    debug_assert!(painted.is_ok(), "{painted:?}");
                }
            }
        });
    }

    /// Edges on whole screen pixels, or seams show between neighbouring tiles.
    fn tile_bounds(&self, id: TileId, scale: f32) -> Bounds<Pixels> {
        let [x, y] = id.origin();
        let corner = |x, y| {
            let place = self.to_window(self.camera.to_screen([x, y]));
            place.map(|v| px((f32::from(v) * scale).round() / scale))
        };
        Bounds::from_corners(corner(x, y), corner(x + id.size(), y + id.size()))
    }

    fn to_window(&self, screen: [f64; 2]) -> Point<Pixels> {
        self.origin + point(px(screen[0] as f32), px(screen[1] as f32))
    }

    /// The selected marker and its linked ones on this layer, if at least one has room for a line.
    /// One standing right next to it gets no line but isn't dimmed. With a fan, only its lines.
    fn links(&self, tracker: &Tracker) -> Option<(usize, Vec<usize>)> {
        if self.fan.is_some() || self.closing.is_some() {
            return None;
        }
        let from = tracker.active_marker()?;
        let mut to = tracker.lines(from);
        to.retain(|&to| tracker.marker(to).layer == self.layer);
        let mut drawn = to
            .iter()
            .filter_map(|&to| self.link_line(tracker, from, to));
        drawn.next()?;
        Some((from, to))
    }

    /// Map buttons and "I'm here". They sit in the window
    /// next to messages, so the window draws them.
    pub fn layer_switch(&self, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let layer = tracker.view().layer();
        let dlc = layer == Layer::Dlc;
        let here = tracker.player.is_some();
        let has_dlc = tracker.has_dlc();
        let underground = !dlc && tracker.layer_known(Layer::Underground);
        // Surface and underground go on the left: the DLC
        // has neither, and the other buttons don't move.
        let layers = underground.then(|| {
            let button = |id: &'static str, label, target: Layer, cx: &mut Context<Self>| {
                seg_button(id, label, layer == target, cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_layer(target, cx)))
            };
            let underground = t!("map.underground");
            seg(cx)
                .child(button("surface", t!("map.surface"), Layer::Surface, cx))
                .child(button("underground", underground, Layer::Underground, cx))
        });
        let maps = has_dlc.then(|| {
            seg(cx)
                .child(
                    seg_button("base", t!("map.base"), !dlc, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.set_dlc(false, cx))),
                )
                .child(
                    seg_button("dlc", t!("map.dlc"), dlc, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.set_dlc(true, cx))),
                )
        });
        let here = here.then(|| {
            let go = cx.listener(|this, _, _, cx| {
                this.tracker.update(cx, |tracker, cx| {
                    tracker.go_to_player();
                    cx.notify();
                });
            });
            seg(cx).child(seg_button("here", t!("map.here"), false, cx).on_click(go))
        });
        div()
            .flex()
            .flex_shrink_0()
            .gap(px(8.))
            // Clicks on the buttons must not reach the map under them.
            .occlude()
            .children(layers)
            .children(maps)
            .children(here)
    }

    fn status(&self) -> String {
        let zoom = t!(
            "map.zoom",
            zoom = format!("{:.0}", self.camera.zoom * 100.0)
        );
        match self.cursor.map(|c| self.camera.to_world(c)) {
            Some([x, y]) => {
                let cursor = t!("map.cursor", x = format!("{x:.0}"), y = format!("{y:.0}"));
                format!("{zoom} · {cursor}")
            }
            None => zoom.into(),
        }
    }
}

impl Focusable for MapView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MapView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(shift) = &self.shift {
            if shift.start.elapsed() < shift_time(shift.layer, self.layer) {
                window.request_animation_frame();
            } else {
                self.shift = None;
            }
        }
        let look = self.look();
        let old = look.old;
        let fan = self.fan_shown();
        let settled = |f: &Fan| f.since.elapsed() >= FAN_TIME;
        if self.closing.as_ref().is_some_and(settled) {
            self.closing = None;
        }
        if self.closing.is_some() || self.fan.as_ref().is_some_and(|f| !settled(f)) {
            window.request_animation_frame();
        }
        let tracker = self.tracker.read(cx);
        let readout = tracker.screen.readout.then(|| {
            float(cx)
                .absolute()
                .left(px(tracker.left_edge() + GAP))
                .bottom(px(GAP))
                .px(px(9.))
                .py(px(3.))
                .text_size(px(12.))
                .child(self.status())
        });
        // gpui only has opacity on elements, so each part of the map is its own element.
        let part = |opacity: f32, paint: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let map = cx.entity();
            let paint = move |_, _, window: &mut Window, cx: &mut App| {
                map.update(cx, |map, cx| paint(map, window, cx));
            };
            (opacity > 0.0).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .opacity(opacity)
                    .child(canvas(|_, _, _| (), paint).size_full())
            })
        };
        let underground = part(
            look.underground,
            if old {
                |map, window, _| map.on_old_map(|map| map.paint_tiles(Layer::Underground, window))
            } else {
                |map, window, _| map.paint_tiles(Layer::Underground, window)
            },
        );
        let old_markers = part(look.old_markers, |map, window, cx| {
            map.on_old_map(|map| map.paint_markers(true, window, cx));
        });
        let tracker = self.tracker.read(cx);
        let linked = self.links(tracker).is_some();
        // Steps may be on the other map: then there's nothing to dim.
        let quest = !self.step_marks(tracker).is_empty();
        // While lines, quest steps or an opened heap are shown, other markers are dimmed.
        let rest = if linked || quest {
            LINK_REST
        } else {
            1.0 - (1.0 - LINK_REST) * fan
        };
        let chosen = tracker.active_marker();
        let chosen = chosen.is_some_and(|i| tracker.marker(i).layer == self.layer);
        self.dim.turn(chosen);
        if self.dim.moves() {
            window.request_animation_frame();
        }
        let rest = rest.min(1.0 - (1.0 - CHOSEN_REST) * self.dim.now());
        self.faint = look.markers * rest < 0.99;
        let markers = part(look.markers * rest, |map, window, cx| {
            map.paint_markers(false, window, cx);
            // The selected one and everything drawn after it are opaque.
            map.faint = false;
            if let Some(bench) = &mut map.bench {
                bench.record(map.frame_start.elapsed());
            }
        });
        let links = part(
            if linked { look.markers } else { 0.0 },
            |map, window, cx| {
                map.paint_links(window, cx);
            },
        );
        let steps = part(if quest { look.markers } else { 0.0 }, |map, window, cx| {
            map.paint_steps(window, cx);
        });
        let chosen = part(look.markers, |map, window, cx| {
            map.paint_chosen(window, cx);
        });
        let player = part(look.markers, |map, window, cx| {
            map.paint_player(window, cx);
        });
        let opened = part(fan, |map, window, cx| map.paint_fan(window, cx));
        let label = part(look.markers, |map, window, cx| map.paint_label(window, cx));
        let pointer = !matches!(self.hovered, Hit::Nothing | Hit::Disc);
        let map = cx.entity();
        let paint = move |bounds, _, window: &mut Window, cx: &mut App| {
            map.update(cx, |map, cx| {
                map.begin_frame(bounds, window, cx);
                let mut paint = |map: &mut Self| {
                    let dlc = map.layer == Layer::Dlc;
                    map.paint_tiles(if dlc { Layer::Dlc } else { Layer::Surface }, window);
                };
                if old {
                    map.on_old_map(paint);
                } else {
                    paint(map);
                }
            });
        };
        div()
            .id("map")
            .key_context("Map")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ToggleFound, _, cx| {
                this.tracker.update(cx, |tracker, cx| {
                    tracker.toggle_found();
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &ShowSurface, _, cx| {
                this.set_layer(Layer::Surface, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowUnderground, _, cx| {
                this.set_layer(Layer::Underground, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowDlc, _, cx| {
                this.set_layer(Layer::Dlc, cx);
            }))
            .bg(rgb(0x1c1c1e))
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::add_marker))
            .on_scroll(cx.listener(Self::scroll))
            .child(canvas(|_, _, _| (), paint).size_full())
            .children(underground)
            // The map around a fan and under arrows is shaded.
            .when(fan > 0.0 || linked, |map| {
                let shade = LINK_SHADE * if linked { 1.0 } else { fan };
                map.child(div().absolute().inset_0().bg(black().opacity(shade)))
            })
            .children(old_markers)
            .children(markers)
            .children(links)
            .children(steps)
            .children(chosen)
            .children(player)
            .children(opened)
            .children(label)
            .when(pointer, |map| map.cursor_pointer())
            // Moved onto a panel: the tooltip at the old spot isn't needed.
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    (this.cursor, this.hovered) = (None, Hit::Nothing);
                    cx.notify();
                }
            }))
            .when(look.veil > 0.0, |map| {
                map.child(div().absolute().inset_0().bg(black().opacity(look.veil)))
            })
            .children(readout)
    }
}

/// Base map and underground share coordinates, the DLC is separate.
fn same_map(a: Layer, b: Layer) -> bool {
    (a == Layer::Dlc) == (b == Layer::Dlc)
}

fn shift_time(from: Layer, to: Layer) -> Duration {
    if same_map(from, to) {
        LAYER_TIME
    } else {
        MAP_TIME
    }
}

/// Picture of the item or place itself: a place's art always shows, an item's up close.
/// A marker hidden by spoiler settings only shows its category icon.
pub fn near_picture(tracker: &Tracker, i: usize, zoom: f64) -> Option<&str> {
    let marker = tracker.marker(i);
    let picture = marker.picture.as_deref()?;
    let category = tracker.icon_category(i);
    let shown = if picture.starts_with("map/") {
        category == marker.category
    } else {
        zoom >= PICTURE_ZOOM && !KEEP_ICON.contains(&category)
    };
    (shown && tracker.visibility(i) == Visibility::Full).then_some(picture)
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Velocity at release; `None` if the mouse stopped before that.
fn fling_velocity(samples: &VecDeque<(Instant, [f64; 2])>, now: Instant) -> Option<[f64; 2]> {
    let recent = || {
        samples
            .iter()
            .filter(|(t, _)| now.duration_since(*t) <= FLING_WINDOW)
    };
    let (first, from) = recent().next()?;
    let (last, to) = recent().next_back()?;
    let time = last.duration_since(*first).as_secs_f64();
    (time > 0.0).then(|| [0, 1].map(|i| (to[i] - from[i]) / time))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui exports its own `test` macro.
    use super::{
        Duration, Hit, Icons, Instant, Layer, MapView, Tracker, VecDeque, drawn_area,
        fling_velocity, near_picture,
        over::{fan_offsets, link_ends},
    };
    use crate::ui::{PANEL, RAIL};
    use gpui_kit::{
        AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent,
        TestAppContext, VisualTestContext, point, px, size,
    };
    use tracker_core::fans::{HEAD, HEAP, TAIL};

    use tracker_core::Categories;

    const LEFT: MouseButton = MouseButton::Left;

    #[test]
    fn picture_only_up_close_and_never_for_bosses_or_hidden() {
        let mut data = crate::demo::markers(40, &Categories::builtin());
        data.markers.drain(..30);
        data.markers.truncate(3);
        for (marker, (category, picture)) in data.markers.iter_mut().zip([
            ("weapon", "item/1"),
            ("boss", "item/1"),
            ("landmark", "map/05"),
        ]) {
            marker.category = category.into();
            marker.also.clear();
            marker.picture = Some(picture.into());
        }
        let mut tracker = Tracker::for_test(data);
        let at = |t: &Tracker, i, zoom| near_picture(t, i, zoom).map(str::to_string);
        assert_eq!(at(&tracker, 0, 1.0).as_deref(), Some("item/1"));
        assert_eq!(at(&tracker, 0, 0.2), None, "category icon from afar");
        assert_eq!(at(&tracker, 1, 1.0), None, "a boss stays itself");
        assert_eq!(at(&tracker, 2, 0.1).as_deref(), Some("map/05"));
        tracker.change_view(|view| view.show_spoilers = false);
        assert_eq!(at(&tracker, 0, 1.0), None, "hidden marker");
    }

    /// Markers 0 and 1 of different categories on one point, 2 and 3 of one category side by side.
    fn open(cx: &mut TestAppContext) -> (Entity<MapView>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let categories = Categories::builtin();
        let mut data = crate::demo::markers(40, &categories);
        data.markers.drain(..30);
        data.markers.truncate(6);
        let places = [
            ("boss", 8000.0, 8000.0),
            ("weapon", 8000.0, 8000.0),
            ("boss", 9000.0, 8000.0),
            ("boss", 9040.0, 8000.0),
            ("boss", 5000.0, 5000.0),
            // Without it there's no DLC map.
            ("boss", 5000.0, 5000.0),
        ];
        for (marker, (category, x, y)) in data.markers.iter_mut().zip(places) {
            marker.pos = [x, 0.0, y];
            marker.category = category.into();
            marker.layer = Layer::Surface;
        }
        data.markers[4].layer = Layer::Underground;
        data.markers[5].layer = Layer::Dlc;
        let icons = std::rc::Rc::new(Icons::new(&categories, None));
        let tracker = cx.update(|cx| cx.new(|_| Tracker::for_test(data)));
        let (view, cx) = cx.add_window_view(|_, cx| MapView::new(tracker, icons, None, false, cx));
        cx.run_until_parked();
        view.update(cx, |map, cx| {
            assert!(map.camera.viewport[0] > 100.0, "the map was not drawn");
            map.tracker.update(cx, |t, _| t.screen.inertia = false);
            // Bigger than the whole map: otherwise it's centred and doesn't move.
            map.camera.zoom = 0.25;
            map.camera.center = [5500.0, 6800.0];
            map.camera.settle();
            cx.notify();
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn selected(view: &Entity<MapView>, cx: &mut VisualTestContext) -> usize {
        view.update(cx, |map, cx| {
            usize::from(map.tracker.read(cx).selection.is_some())
        })
    }

    fn at(view: &Entity<MapView>, cx: &mut VisualTestContext, world: [f64; 2]) -> Point<Pixels> {
        view.update(cx, |map, _| map.to_window(map.camera.to_screen(world)))
    }

    fn click(cx: &mut VisualTestContext, position: Point<Pixels>) {
        cx.simulate_mouse_down(position, LEFT, Modifiers::default());
        cx.simulate_mouse_up(position, LEFT, Modifiers::default());
    }

    #[gpui_kit::test]
    fn dragging_moves_map_with_cursor(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let start = at(&view, cx, [8000.0, 8000.0]);
        let end = start + point(px(60.), px(-30.));
        cx.simulate_mouse_down(start, LEFT, Modifiers::default());
        cx.simulate_mouse_move(start + point(px(20.), px(0.)), LEFT, Modifiers::default());
        cx.simulate_mouse_move(end, LEFT, Modifiers::default());
        cx.simulate_mouse_up(end, LEFT, Modifiers::default());
        let moved = at(&view, cx, [8000.0, 8000.0]);
        assert!(
            (moved - end).magnitude() < 0.1,
            "{moved:?} instead of {end:?}"
        );
        assert_eq!(selected(&view, cx), 0, "a drag is not a click");

        // Button released outside the window: the map no longer follows.
        cx.simulate_mouse_down(start, LEFT, Modifiers::default());
        cx.simulate_mouse_move(start, None, Modifiers::default());
        cx.simulate_mouse_move(end, LEFT, Modifiers::default());
        assert_eq!(at(&view, cx, [8000.0, 8000.0]), moved);
    }

    #[gpui_kit::test]
    fn inertia_dies_at_the_edge_and_slides_along_it(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let edge = view.update(cx, |map, cx| {
            map.camera.pan([1e9, 0.0]);
            map.fling = Some(super::Fling {
                velocity: [3000.0, -500.0],
                last: Instant::now() - Duration::from_millis(10),
            });
            cx.notify();
            map.camera.center
        });
        cx.run_until_parked();
        view.update(cx, |map, _| {
            assert_eq!(map.camera.center[0], edge[0]);
            assert!(map.camera.center[1] > edge[1]);
            assert!(map.fling.as_ref().is_none_or(|f| f.velocity[0] == 0.0));
        });
    }

    #[gpui_kit::test]
    fn search_near_the_corner_keeps_map_at_the_edge(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        view.update(cx, |map, cx| {
            map.tracker.update(cx, |tracker, cx| {
                tracker.travel = Some([10.0, 10.0]);
                cx.notify();
            })
        });
        fly(&view, cx, 1500);
        let world = drawn_area(Layer::Surface)[0];
        let corner = |cx: &mut VisualTestContext| {
            let origin = view.update(cx, |m, _| m.origin);
            at(&view, cx, world) - origin
        };
        // The map edge reaches the panel instead of hiding under it.
        let edge = |x: f32| point(px(x), px(0.));
        let shown = corner(cx);
        assert!((shown - edge(RAIL + PANEL)).magnitude() < 0.1, "{shown:?}");
        view.update(cx, |map, cx| {
            map.tracker.update(cx, |tracker, cx| {
                tracker.press_section(crate::tracker::Section::Map);
                cx.notify();
            });
        });
        std::thread::sleep(Duration::from_millis(200));
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let shown = corner(cx);
        assert!((shown - edge(RAIL)).magnitude() < 0.1, "{shown:?}");
    }

    #[gpui_kit::test]
    fn wheel_zooms_to_cursor(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let position = at(&view, cx, [9000.0, 8000.0]);
        let before = view.update(cx, |map, _| map.camera.zoom);
        let zoom = |cx: &mut VisualTestContext| view.update(cx, |map, _| map.camera.zoom);
        let target = before * super::ZOOM_PER_LINE.powi(3);
        // Three notches in a row add up even though the map hasn't arrived yet.
        for _ in 0..3 {
            cx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Lines(point(0., 1.)),
                ..Default::default()
            });
        }
        let planned = view.update(cx, |map, _| map.glide.as_ref().unwrap().zoom);
        assert!(
            (planned - target).abs() < 1e-9,
            "{planned} instead of {target}"
        );
        // Half the time: the map is on its way, the point under the cursor stays put.
        for (ms, arrived) in [(50, false), (1000, true)] {
            view.update(cx, |map, cx| {
                map.glide.as_mut().unwrap().last = Instant::now() - Duration::from_millis(ms);
                cx.notify();
            });
            cx.run_until_parked();
            let now = zoom(cx);
            assert!(now > before && now < target * 1.000001, "{now}");
            assert_eq!((now / target).ln().abs() < 0.001, arrived, "{now}");
            assert!((at(&view, cx, [9000.0, 8000.0]) - position).magnitude() < 0.1);
        }
        // A click stops the zoom.
        cx.simulate_mouse_down(position, LEFT, Modifiers::default());
        assert!(view.update(cx, |map, _| map.glide.is_none()));
    }

    /// Own markers at given places and zoom, none selected.
    fn put(view: &Entity<MapView>, cx: &mut VisualTestContext, zoom: f64, places: &[[f64; 2]]) {
        view.update(cx, |map, cx| {
            map.camera.zoom = zoom;
            map.camera.center = places[0];
            map.camera.settle();
            map.tracker.update(cx, |tracker, cx| {
                for &place in places {
                    tracker.add_custom(place);
                }
                tracker.select(None);
                cx.notify();
            });
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// Puts `count` markers on a new point and returns its place on screen.
    fn pile_up(view: &Entity<MapView>, cx: &mut VisualTestContext, count: usize) -> Point<Pixels> {
        let used = view.update(cx, |map, cx| map.tracker.read(cx).shown().count());
        let place = [2000.0 + 100.0 * used as f64, 3000.0];
        put(view, cx, 1.0, &vec![place; count]);
        at(view, cx, place)
    }

    fn fanned(view: &Entity<MapView>, cx: &mut VisualTestContext) -> Vec<(usize, Point<Pixels>)> {
        view.update(cx, |map, cx| {
            let items = map.fanned(map.tracker.read(cx));
            items
                .into_iter()
                .map(|(i, p)| (i, map.to_window(p)))
                .collect()
        })
    }

    /// Head of a drop with its tip at `tip`.
    fn head(tip: Point<Pixels>, radius: f64) -> Point<Pixels> {
        tip - point(px(0.), px((radius * TAIL) as f32))
    }

    /// Drawn markers and the centres of their heads in the window.
    fn drawn(view: &Entity<MapView>, cx: &mut VisualTestContext) -> Vec<(Hit, Point<Pixels>)> {
        view.update(cx, |map, _| {
            let drawn = map.drawn.iter();
            drawn
                .map(|(p, _, hit)| (hit.clone(), map.to_window(*p)))
                .collect()
        })
    }

    #[gpui_kit::test]
    fn click_picks_one_marker_by_its_visible_circle(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put(&view, cx, 1.0, &[[3000.0, 3000.0], [3060.0, 3000.5]]);
        let left = head(at(&view, cx, [3000.0, 3000.0]), HEAD);
        // Where the marker picked by clicking stands.
        let picked = |cx: &mut VisualTestContext, shift: [f32; 2]| {
            click(cx, left + point(px(shift[0]), px(shift[1])));
            let picked = view.update(cx, |map, cx| {
                assert!(map.fan.is_none());
                map.tracker.update(cx, |tracker, cx| {
                    let id = tracker.selection.as_deref();
                    let index = id.and_then(|id| tracker.index_of(id));
                    let x = index.map(|i| tracker.marker(i).pos[0]);
                    tracker.select(None);
                    cx.notify();
                    x
                })
            });
            cx.run_until_parked();
            picked
        };
        assert_eq!(picked(cx, [0., 0.]), Some(3000.0));
        assert_eq!(picked(cx, [-14., 0.]), Some(3000.0));
        assert_eq!(picked(cx, [60., 0.]), Some(3060.0));
        // Just past the edge of the circle there's nothing, at the very tip too.
        assert_eq!(picked(cx, [-17., 0.]), None);
        assert_eq!(picked(cx, [30., 0.]), None);
        assert_eq!(picked(cx, [0., 24.]), None);
    }

    /// Up to five close markers stand as a fan: each has its own head, nothing to open.
    #[gpui_kit::test]
    fn every_drop_of_a_small_pile_is_picked_at_once(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        for count in [2, 5] {
            pile_up(&view, cx, count);
            let drops = drawn(&view, cx);
            let drops: Vec<_> = drops.into_iter().rev().take(count).collect();
            for (hit, place) in drops {
                let Hit::Marker(i) = hit else {
                    panic!("a number instead of a drop")
                };
                click(cx, place);
                view.update(cx, |map, cx| {
                    let tracker = map.tracker.read(cx);
                    assert_eq!(tracker.active_marker(), Some(i));
                    assert!(map.fan.is_none());
                    map.tracker.update(cx, |tracker, cx| {
                        tracker.select(None);
                        cx.notify();
                    });
                });
                cx.run_until_parked();
            }
        }
    }

    #[gpui_kit::test]
    fn pile_opens_as_a_fan_and_picks_one(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        for count in [6, 9, 12] {
            let place = pile_up(&view, cx, count);
            click(cx, head(place, HEAP));
            assert_eq!(selected(&view, cx), 0, "only the fan first");
            let items = fanned(&view, cx);
            assert_eq!(items.len(), count);
            for (n, a) in items.iter().enumerate() {
                for b in &items[n + 1..] {
                    assert!((a.1 - b.1).magnitude() >= 30.0, "{count}: overlapping");
                }
            }
            cx.run_until_parked();
            view.update(cx, |map, cx| {
                let tracker = map.tracker.read(cx);
                let fan = map.fan.as_ref().unwrap();
                let spread = map.spread(tracker, fan).unwrap();
                // Markers 0 and 1 of the test map lie aside and aren't part of the fan.
                assert!(!spread.items.iter().any(|&(i, _)| i == 0));
                let under = |place| map.hit(tracker, place);
                assert_eq!(under(spread.middle), Hit::Disc, "under the disc");
                let far = [spread.middle[0] + spread.radius + 100.0, spread.middle[1]];
                assert_eq!(under(far), Hit::Nothing, "off to the side");
                let heap = |hit: &Hit| matches!(hit, Hit::Group(_, items) if items.len() == count);
                let left = map.drawn.iter().filter(|(.., hit)| heap(hit));
                assert_eq!(left.count(), 0, "the opened heap has no number anymore");
            });
            let (marker, position) = items[count / 2];
            click(cx, position);
            view.update(cx, |map, cx| {
                let tracker = map.tracker.read(cx);
                assert_eq!(tracker.selection.as_ref(), Some(&tracker.marker(marker).id));
                assert!(map.fan.is_some(), "the fan stays");
            });
            // "Found" is set on the selected one, the fan stays.
            view.update(cx, |map, cx| {
                map.tracker.update(cx, |tracker, cx| {
                    tracker.toggle_found();
                    cx.notify();
                })
            });
            cx.run_until_parked();
            view.update(cx, |map, cx| {
                assert!(map.tracker.read(cx).status(marker).found());
            });
            view.update(cx, |map, cx| {
                map.close_fan(cx);
                map.tracker.update(cx, |tracker, cx| {
                    tracker.toggle_found();
                    tracker.select(None);
                    cx.notify();
                });
            });
            cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn fan_closes_on_miss_escape_layer_and_zoom(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let open_fan = |cx: &mut VisualTestContext| {
            // With a fan open, clicking another heap would only close it.
            view.update(cx, |map, cx| map.close_fan(cx));
            let place = pile_up(&view, cx, 6);
            click(cx, head(place, HEAP));
            assert!(view.update(cx, |map, _| map.fan.is_some()));
            place
        };
        let closed = |cx: &mut VisualTestContext| view.update(cx, |map, _| map.fan.is_none());

        let place = open_fan(cx);
        // The disc between icons neither closes the fan nor picks anything.
        let middle = view.update(cx, |map, cx| {
            let fan = map.fan.as_ref().unwrap();
            let spread = map.spread(map.tracker.read(cx), fan).unwrap();
            map.to_window(spread.middle)
        });
        click(cx, middle);
        assert!(!closed(cx), "disc");
        assert_eq!(selected(&view, cx), 0);
        // Own marker nearby: clicking it only closes the fan.
        let beside = place + point(px(150.), px(150.));
        view.update(cx, |map, cx| {
            let world = map.camera.to_world(map.local(beside));
            map.tracker.update(cx, |tracker, cx| {
                tracker.add_custom(world);
                tracker.select(None);
                cx.notify();
            });
        });
        cx.run_until_parked();
        let beside = head(beside, HEAD);
        click(cx, beside);
        assert!(closed(cx), "miss");
        assert_eq!(selected(&view, cx), 0);
        view.update(cx, |map, _| {
            assert!(map.closing.is_some(), "fading out");
            assert!(map.fan_shown() > 0.0);
        });
        std::thread::sleep(super::FAN_TIME);
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        view.update(cx, |map, _| assert!(map.closing.is_none()));
        click(cx, beside);
        assert_eq!(
            selected(&view, cx),
            1,
            "without a fan the marker gets selected"
        );

        open_fan(cx);
        assert!(view.update(cx, |map, cx| map.close_fan(cx)), "Esc");
        assert!(closed(cx));
        assert!(!view.update(cx, |map, cx| map.close_fan(cx)));

        for (factor, stays) in [(1.05, true), (1.4, false)] {
            open_fan(cx);
            view.update(cx, |map, cx| {
                map.camera.zoom *= factor;
                cx.notify();
            });
            cx.run_until_parked();
            assert_eq!(!closed(cx), stays, "zoom {factor}");
        }

        open_fan(cx);
        view.update(cx, |map, cx| map.set_layer(Layer::Dlc, cx));
        cx.run_until_parked();
        assert!(closed(cx), "another map");
    }

    #[gpui_kit::test]
    fn fan_stays_inside_the_window(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let pile = pile_up(&view, cx, 12);
        // A heap at the top left corner of the window, just under the layer buttons.
        let world = view.update(cx, |map, _| map.camera.to_world(map.local(pile)));
        view.update(cx, |map, cx| {
            let [x, y] = map.camera.to_screen(world);
            map.camera.pan([3.0 - x, 60.0 - y]);
            cx.notify();
        });
        cx.run_until_parked();
        let corner = at(&view, cx, world);
        click(cx, head(corner, HEAP));
        assert!(
            view.update(cx, |map, _| map.fan.is_some()),
            "the fan is open"
        );
        let origin = view.update(cx, |map, _| map.origin);
        view.update(cx, |map, cx| {
            let fan = map.fan.as_ref().unwrap();
            let spread = map.spread(map.tracker.read(cx), fan).unwrap();
            let [x, y] = spread.middle;
            let [width, height] = map.camera.viewport;
            assert!(x >= spread.radius && x <= width - spread.radius);
            assert!(y >= spread.radius + super::over::FAN_TOP);
            assert!(y <= height - spread.radius);
        });
        for (_, p) in fanned(&view, cx) {
            let p = p - origin;
            assert!(
                p.x >= px(15.) && p.y >= px(super::over::FAN_TOP as f32),
                "{p:?}"
            );
        }
    }

    /// Runs the flight to its end.
    fn fly(view: &Entity<MapView>, cx: &mut VisualTestContext, ms: u64) {
        view.update(cx, |map, cx| {
            if let Some(glide) = &mut map.glide {
                glide.last = Instant::now() - Duration::from_millis(ms);
            }
            cx.notify();
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn click_on_group_flies_until_it_splits(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let before = view.update(cx, |map, _| map.camera.zoom);
        let group = at(&view, cx, [9020.0, 8000.0]);
        click(cx, group);
        let zoom = |cx: &mut VisualTestContext| view.update(cx, |map, _| map.camera.zoom);
        assert!(zoom(cx) < before * 1.2, "not in one jump");
        let planned = view.update(cx, |map, _| map.glide.as_ref().unwrap().zoom);
        fly(&view, cx, 50);
        let halfway = zoom(cx);
        assert!(halfway > before);
        fly(&view, cx, 2000);
        assert!(view.update(cx, |map, _| map.glide.is_none() && map.fan.is_none()));
        assert!(zoom(cx) >= before * 2.0);
        assert_eq!(zoom(cx), planned, "exactly as planned, no rounding tail");
        view.update(cx, |map, cx| {
            let apart = [2, 3].map(|i| map.drawn.iter().any(|(.., hit)| *hit == Hit::Marker(i)));
            assert_eq!(apart, [true; 2], "the group split up");
            assert_eq!(selected_count(map.tracker.read(cx)), 0);
        });
    }

    fn selected_count(tracker: &Tracker) -> usize {
        usize::from(tracker.selection.is_some())
    }

    #[gpui_kit::test]
    fn drag_and_wheel_stop_the_flight_where_it_is(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let zoom = |cx: &mut VisualTestContext| view.update(cx, |map, _| map.camera.zoom);
        for wheel in [false, true] {
            view.update(cx, |map, cx| {
                map.camera.zoom = 0.25;
                map.camera.center = [5500.0, 6800.0];
                map.camera.settle();
                cx.notify();
            });
            cx.run_until_parked();
            let group = at(&view, cx, [9020.0, 8000.0]);
            click(cx, group);
            fly(&view, cx, 40);
            let stopped = zoom(cx);
            if wheel {
                cx.simulate_event(ScrollEvent {
                    position: group,
                    delta: ScrollDelta::Lines(point(0., 1.)),
                    ..Default::default()
                });
                let planned = view.update(cx, |map, _| map.glide.as_ref().unwrap().zoom);
                assert!((planned / stopped - super::ZOOM_PER_LINE.powi(3).cbrt()).abs() < 1e-9);
            } else {
                cx.simulate_mouse_down(group, LEFT, Modifiers::default());
                assert!(view.update(cx, |map, _| map.glide.is_none()));
                assert_eq!(zoom(cx), stopped);
                cx.simulate_mouse_up(group + point(px(40.), px(0.)), LEFT, Modifiers::default());
            }
        }
    }

    #[gpui_kit::test]
    fn group_that_cannot_split_opens_as_a_fan(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        // Six markers on one point: they don't fit as fan drops at any zoom.
        put(&view, cx, 0.25, &[[3000.0, 3000.0]; 6]);
        let group = at(&view, cx, [3000.0, 3000.0]);
        click(cx, group);
        fly(&view, cx, 2000);
        assert_eq!(view.update(cx, |map, _| map.camera.zoom), super::FOCUS_ZOOM);
        assert_eq!(fanned(&view, cx).len(), 6);
    }

    #[gpui_kit::test]
    fn marker_from_search_is_shown_on_top_of_its_pile(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        view.update(cx, |map, cx| {
            map.tracker.update(cx, |tracker, cx| {
                tracker.travel_to(0);
                cx.notify();
            })
        });
        fly(&view, cx, 1500);
        view.update(cx, |map, cx| {
            let tracker = map.tracker.read(cx);
            // Marker 1 is next to it in the fan, but the selected one is bigger and on top.
            let (center, radius, hit) = map.drawn.last().unwrap();
            assert_eq!(*hit, Hit::Marker(0));
            assert!(*radius > HEAD);
            assert_eq!(map.hit(tracker, *center), Hit::Marker(0));
            assert!(map.drawn.iter().any(|(.., hit)| *hit == Hit::Marker(1)));
        });
    }

    #[gpui_kit::test]
    fn the_rest_fades_while_a_marker_is_chosen(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let mut dim = |marker: Option<usize>| {
            view.update(cx, |map, cx| {
                map.tracker.update(cx, |tracker, cx| {
                    tracker.select(marker);
                    cx.notify();
                })
            });
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(250));
            view.update(cx, |map, _| map.dim.now())
        };
        assert_eq!(dim(Some(2)), 1.0);
        assert_eq!(dim(None), 0.0);
        // The selected one is on the other map: nothing to highlight here.
        assert_eq!(dim(Some(4)), 0.0);
    }

    /// Jumping to a marker in a tight heap zooms in until it becomes a drop.
    #[gpui_kit::test]
    fn search_zooms_until_the_marker_is_a_drop(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        // Seven markers together and one beside: at the
        // usual jump zoom they're in a number or a circle.
        let mut places = vec![[3000.0, 3000.0]; 7];
        places.push([3012.0, 3000.0]);
        put(&view, cx, 0.7, &places);
        let shown = |cx: &mut VisualTestContext, i: usize| {
            view.update(cx, |map, cx| {
                map.tracker.update(cx, |tracker, cx| {
                    tracker.travel_to(i);
                    cx.notify();
                })
            });
            fly(&view, cx, 3000);
            view.update(cx, |map, _| {
                let numbers = map.drawn.iter().filter_map(|(.., hit)| match hit {
                    Hit::Group(_, items) => Some(items.contains(&i)),
                    _ => None,
                });
                (map.camera.zoom, numbers.into_iter().any(|with| with))
            })
        };
        let at = |cx: &mut VisualTestContext, x: f64| {
            view.update(cx, |map, cx| {
                let tracker = map.tracker.read(cx);
                (0..tracker.count()).find(|&i| tracker.marker(i).pos[0] == x)
            })
        };
        let (beside, piled) = (at(cx, 3012.0).unwrap(), at(cx, 3000.0).unwrap());
        let (zoom, hidden) = shown(cx, beside);
        assert!(!hidden && zoom > super::FOCUS_ZOOM && zoom < 4.0, "{zoom}");
        // Ones on exactly the same point spread into a ring at the closest zoom.
        let (zoom, hidden) = shown(cx, piled);
        assert!(!hidden && zoom == 4.0, "{zoom}");
    }

    #[gpui_kit::test]
    fn link_starts_at_the_edges_and_skips_touching_icons() {
        let ends = link_ends([0.0, 0.0], [100.0, 0.0], 15.0, 20.0);
        assert_eq!(ends, Some([[15.0, 0.0], [80.0, 0.0]]));
        assert_eq!(link_ends([0.0, 0.0], [40.0, 0.0], 15.0, 20.0), None);
    }

    #[gpui_kit::test]
    fn touching_linked_marker_stays_lit(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        view.update(cx, |map, cx| {
            let mut data = crate::demo::markers(40, &Categories::builtin());
            data.markers.drain(..30);
            data.markers.truncate(4);
            // The second right next to the first, the third far away, the fourth on another layer.
            for (marker, x) in data
                .markers
                .iter_mut()
                .zip([8000.0, 8001.0, 8900.0, 8900.0])
            {
                (marker.category, marker.pos) = ("weapon".into(), [x, 0.0, 8000.0]);
                (marker.layer, marker.parent) = (Layer::Surface, None);
            }
            data.markers[3].layer = Layer::Underground;
            data.markers[0].links = data.markers[1..].iter().map(|m| m.id.clone()).collect();
            let near = vec![data.markers[1].id.clone()];
            map.tracker = cx.new(|_| Tracker::for_test(data.clone()));
            map.tracker.update(cx, |t, _| t.select(Some(0)));
            assert_eq!(map.links(map.tracker.read(cx)), Some((0, vec![1, 2])));
            // Not one line, so no reason to shade the map.
            data.markers[0].links = near;
            map.tracker = cx.new(|_| Tracker::for_test(data));
            map.tracker.update(cx, |t, _| t.select(Some(0)));
            assert_eq!(map.links(map.tracker.read(cx)), None);
        });
    }

    #[gpui_kit::test]
    fn link_in_the_card_flies_there_and_back(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let start = view.update(cx, |map, _| map.camera.center);
        // Markers 2 and 3 of the test map stand side by side, 4 apart from them.
        for i in [2, 0] {
            view.update(cx, |map, cx| {
                map.tracker.update(cx, |tracker, cx| {
                    tracker.travel_to(i);
                    cx.notify();
                })
            });
            cx.run_until_parked();
            assert!(
                view.update(cx, |map, _| map.glide.is_some()),
                "not by jumping"
            );
            fly(&view, cx, 3000);
            fly(&view, cx, 3000);
            view.update(cx, |map, cx| {
                let tracker = map.tracker.read(cx);
                assert_eq!(tracker.active_marker(), Some(i));
                let pos = tracker.marker(i).pos;
                // The camera stops at the map edge, so compare with what it allows itself.
                let mut there = map.camera;
                there.center = [pos[0], pos[2]];
                there.settle();
                let off = [0, 1].map(|i| (map.camera.center[i] - there.center[i]).abs());
                assert!(off[0] < 1.0 && off[1] < 1.0, "{off:?}");
                assert!(map.camera.zoom >= super::FOCUS_ZOOM);
                assert_ne!(map.camera.center, start);
            });
        }
    }

    #[gpui_kit::test]
    fn fan_places_never_overlap() {
        for count in [1, 2, 5, 7, 12, 60] {
            let places = fan_offsets(count);
            assert_eq!(places.len(), count);
            for (n, a) in places.iter().enumerate() {
                for b in &places[n + 1..] {
                    assert!((a[0] - b[0]).hypot(a[1] - b[1]) >= 30.0 - 1e-6, "{count}");
                }
            }
        }
    }

    #[gpui_kit::test]
    fn each_map_keeps_its_place(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        view.update(cx, |map, cx| {
            map.camera.zoom = 1.5;
            map.moved(cx);
            map.set_layer(Layer::Dlc, cx);
        });
        assert_ne!(view.update(cx, |map, _| map.camera.zoom), 1.5);
        view.update(cx, |map, cx| map.set_dlc(false, cx));
        assert_eq!(view.update(cx, |map, _| map.camera.zoom), 1.5);
    }

    /// Moves the start of the map switch into the past. No frame is drawn: the switch would finish.
    fn shift_to(view: &Entity<MapView>, cx: &mut VisualTestContext, ms: u64) -> super::Look {
        view.update(cx, |map, _| {
            map.shift.as_mut().unwrap().start = Instant::now() - Duration::from_millis(ms);
            map.look()
        })
    }

    #[gpui_kit::test]
    fn underground_fades_in_over_the_surface(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        view.update(cx, |map, cx| map.set_layer(Layer::Underground, cx));
        let look = shift_to(&view, cx, 150);
        assert!(!look.old && look.veil == 0.0, "{look:?}");
        assert!((0.4..1.0).contains(&look.underground), "{look:?}");
        assert!((look.old_markers + look.markers - 1.0).abs() < 1e-3);

        // Changed your mind: it fades from the same point, without a jump.
        view.update(cx, |map, cx| map.set_layer(Layer::Surface, cx));
        let back = view.update(cx, |map, _| map.look());
        assert!(back.underground > 0.0 && back.underground <= 1.0);
        let passed = view.update(cx, |map, _| map.shift.as_ref().unwrap().start.elapsed());
        assert!(passed > Duration::ZERO && passed < super::LAYER_TIME);

        shift_to_end(&view, cx);
        let look = view.update(cx, |map, _| map.look());
        assert_eq!((look.underground, look.markers), (0.0, 1.0));
    }

    fn shift_to_end(view: &Entity<MapView>, cx: &mut VisualTestContext) {
        view.update(cx, |map, cx| {
            if let Some(shift) = &mut map.shift {
                shift.start -= 2 * super::LAYER_TIME;
            }
            cx.notify();
        });
        cx.run_until_parked();
        assert!(view.update(cx, |map, _| map.shift.is_none()));
    }

    #[gpui_kit::test]
    fn dlc_goes_through_the_dark(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let base = view.update(cx, |map, _| map.camera);
        view.update(cx, |map, cx| map.set_layer(Layer::Dlc, cx));
        // The new map already takes the mouse, but the old one is still darkening on screen.
        view.update(cx, |map, _| {
            let shift = map.shift.as_ref().unwrap();
            assert!(map.look().old);
            assert_eq!((shift.layer, shift.camera), (Layer::Surface, base));
            assert_eq!(map.camera.area, drawn_area(Layer::Dlc));
        });
        let look = shift_to(&view, cx, 400);
        assert!(!look.old && look.veil < 1.0, "{look:?}");
        assert_eq!((look.old_markers, look.markers), (0.0, 1.0));
        shift_to_end(&view, cx);
        assert_eq!(view.update(cx, |map, _| map.look().veil), 0.0);
    }

    #[gpui_kit::test]
    fn far_zoom_is_raised_after_loading_and_resizing(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        // A position saved when you could zoom out further.
        view.update(cx, |map, cx| {
            map.tracker.update(cx, |tracker, cx| {
                tracker.change_view(|v| v.dlc_view.zoom = 1.0 / 32.0);
                cx.notify();
            });
            map.set_dlc(true, cx);
        });
        cx.run_until_parked();
        let zoom = |cx: &mut VisualTestContext| view.update(cx, |map, _| map.camera.zoom);
        let loaded = zoom(cx);
        assert!(loaded > 1.0 / 32.0);
        cx.simulate_resize(size(px(2000.), px(1800.)));
        cx.run_until_parked();
        assert!(zoom(cx) > loaded);
    }

    #[gpui_kit::test]
    fn own_marker_is_added_only_on_the_drawing(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        view.update(cx, |map, cx| {
            map.camera.zoom_at([0.0; 2], 0.0);
            cx.notify();
        });
        cx.run_until_parked();
        let count = |cx: &mut VisualTestContext| {
            view.update(cx, |map, cx| map.tracker.read(cx).shown().count())
        };
        let before = count(cx);
        let [min, max] = drawn_area(Layer::Surface);
        for (place, added) in [
            ([min[0] - 100.0, 5000.0], 0),
            ([max[0] + 100.0, 5000.0], 0),
            ([max[0] - 100.0, 5000.0], 1),
        ] {
            let position = at(&view, cx, place);
            cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::default());
            assert_eq!(count(cx), before + added, "{place:?}");
        }
    }

    /// Drops arrive exactly at their spot and ask for no more frames.
    #[gpui_kit::test]
    fn drops_come_to_rest(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put(&view, cx, 0.25, &[[3000.0, 3000.0]; 3]);
        assert!(
            drawn(&view, cx)
                .iter()
                .any(|(hit, _)| matches!(hit, Hit::Group(..)))
        );
        view.update(cx, |map, cx| {
            map.camera.zoom = 1.0;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            view.update(cx, |map, _| map.motion.is_moving()),
            "they slide out of the number"
        );
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(15));
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        assert!(!view.update(cx, |map, _| map.motion.is_moving()));
        let rest = drawn(&view, cx);
        view.update(cx, |map, cx| {
            map.motion = Default::default();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(drawn(&view, cx), rest);
    }

    #[gpui_kit::test]
    fn fling_uses_only_recent_movement() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let samples: VecDeque<_> = [
            (at(0), [-900.0, 0.0]),
            (at(200), [0.0, 0.0]),
            (at(250), [50.0, -25.0]),
        ]
        .into();
        assert_eq!(fling_velocity(&samples, at(255)), Some([1000.0, -500.0]));
        assert_eq!(fling_velocity(&samples, at(400)), None, "the mouse stopped");
        assert_eq!(fling_velocity(&VecDeque::new(), at(0)), None);
    }
}
