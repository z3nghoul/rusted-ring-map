//! The whole window: panels, map, keys, error message.

use std::{
    path::Path,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Icon, Selectable as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::{
    i18n::t,
    icons::Icons,
    left_panel::LeftPanel,
    map_view::{MapView, ShowDlc, ShowSurface, ShowUnderground, ToggleFound},
    right_panel::RightPanel,
    save_picker,
    save_watch::SaveWatch,
    tracker::{Section, Tracker},
    ui::{self, CARD, GAP, PANEL, RAIL, float},
    updates::{self, Version},
    window_place,
};

actions!(workspace, [Search, Undo, Redo, Escape, PrepareMap, Quit]);

/// How long a toast stays.
const TOAST_TIME: Duration = Duration::from_secs(5);

/// The usual key for commands: Cmd on a Mac, Ctrl elsewhere.
macro_rules! keys {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!["cmd-", $key]
        } else {
            concat!["ctrl-", $key]
        }
    };
}

pub fn bind_keys(cx: &mut App) {
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    }
    let all = Some("Workspace");
    // Space and digits only on the map: in input fields they're ordinary text.
    let map = Some("Map");
    cx.bind_keys([
        KeyBinding::new(keys!("f"), Search, all),
        KeyBinding::new(keys!("z"), Undo, all),
        KeyBinding::new(keys!("y"), Redo, all),
        KeyBinding::new(keys!("shift-z"), Redo, all),
        KeyBinding::new("escape", Escape, all),
        KeyBinding::new("space", ToggleFound, map),
        KeyBinding::new("1", ShowSurface, map),
        KeyBinding::new("2", ShowUnderground, map),
        KeyBinding::new("3", ShowDlc, map),
    ]);
}

pub struct Workspace {
    tracker: Entity<Tracker>,
    left: Entity<LeftPanel>,
    map: Entity<MapView>,
    right: Entity<RightPanel>,
    /// The map is outdated and preparing it again is offered.
    pub outdated: bool,
    /// A newer release, and the search for it.
    update: Option<Version>,
    update_task: Option<Task<()>>,
    bench: bool,
    /// Focus inside the rail and panel, and the cursor over them.
    side: FocusHandle,
    hovered: bool,
    toast_since: Option<Instant>,
    toast_timer: Task<()>,
    _save_watch: Entity<SaveWatch>,
    _subscriptions: [Subscription; 3],
}

impl Workspace {
    pub fn new(
        tracker: Tracker,
        data: &Path,
        bench: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tiles = Some(data.join("tiles")).filter(|tiles| tiles.is_dir());
        let tiles: Option<Arc<Path>> = tiles.map(Arc::from);
        let icons = tiles.is_some().then(|| data.join("icons"));
        let icons = Rc::new(Icons::new(&tracker.categories, icons));
        let tracker = cx.new(|_| tracker);
        let map = cx.new(|cx| MapView::new(tracker.clone(), icons.clone(), tiles, bench, cx));
        let left = cx.new(|cx| LeftPanel::new(tracker.clone(), icons.clone(), window, cx));
        let right = cx.new(|cx| RightPanel::new(tracker.clone(), icons, window, cx));
        map.focus_handle(cx).focus(window, cx);
        // Weak reference: the window outlives the map, which is closed during preparation.
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.close(window, cx)).ok();
            true
        });
        let side = cx.focus_handle();
        let mut this = Self {
            _subscriptions: [
                cx.observe(&tracker, |this, _, cx| {
                    this.look_for_update(cx);
                    cx.notify();
                }),
                cx.on_focus_out(&side, window, |this, _, window, cx| this.peek(window, cx)),
                // The focused field may have left the screen: without focus keys don't work.
                cx.on_focus_lost(window, |this, window, cx| {
                    this.map.focus_handle(cx).focus(window, cx);
                }),
            ],
            _save_watch: cx.new(|cx| SaveWatch::new(tracker.clone(), cx)),
            side,
            tracker,
            left,
            map,
            right,
            outdated: false,
            update: None,
            update_task: None,
            bench,
            hovered: false,
            toast_since: None,
            toast_timer: Task::ready(()),
        };
        this.look_for_update(cx);
        this
    }

    /// Once per run, and only after the user allowed it.
    fn look_for_update(&mut self, cx: &mut Context<Self>) {
        let allowed = self.tracker.read(cx).updates == Some(true);
        if !allowed {
            self.update = None;
            self.update_task = None;
        } else if self.update_task.is_none() && !self.bench {
            let search = cx.background_spawn(async { updates::newer() });
            self.update_task = Some(cx.spawn(async move |this, cx| {
                let found = search.await;
                this.update(cx, |this, cx| this.offer(found, cx)).ok();
            }));
        }
    }

    fn offer(&mut self, found: Option<Version>, cx: &mut Context<Self>) {
        let dismissed = self.tracker.read(cx).setting(updates::DISMISSED);
        self.update = found.filter(|v| dismissed != Some(updates::text(*v)));
        cx.notify();
    }

    #[cfg(test)]
    pub fn updates(&self, cx: &App) -> Option<bool> {
        self.tracker.read(cx).updates
    }

    /// The window is about to go: save what is still unsaved and where it stood.
    pub fn close(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.save(cx);
        self.tracker
            .update(cx, |tracker, cx| window_place::save(tracker, window, cx));
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.right.update(cx, |right, cx| right.flush(cx));
        self.tracker.update(cx, |tracker, _| tracker.save_view());
    }

    fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        self.tracker.update(cx, |tracker, cx| {
            tracker.undo(redo);
            cx.notify();
        });
    }

    /// First leaves the input field, then closes the card.
    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        let map = self.map.focus_handle(cx);
        // The fan closes first, then the card.
        if map.is_focused(window) && !self.map.update(cx, |map, cx| map.close_fan(cx)) {
            self.tracker.update(cx, |tracker, cx| {
                tracker.select(None);
                cx.notify();
            });
        }
        map.focus(window, cx);
    }
}

impl Workspace {
    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = &self.tracker.read(cx).screen;
        let (pinned, now) = (screen.pinned, screen.section);
        let visible = self.tracker.read(cx).panel_visible();
        let sections = Section::ALL.map(|section| {
            // A temporarily slid out panel differs from a
            // pinned one: its section is light but not filled.
            let on = pinned && now == section;
            let current = visible && now == section;
            let icon = match section {
                Section::Map => IconName::Map,
                Section::Quests => IconName::ScrollText,
                Section::Items => IconName::Sword,
                Section::Settings => IconName::SlidersHorizontal,
            };
            let muted = cx.theme().muted_foreground;
            let label = t!(format!("sec.{}", section.id()));
            Button::new(section.id())
                .ghost()
                .selected(on)
                .toggled(on)
                .accessibility_label(label.clone())
                .w_full()
                .h(px(54.))
                .px(px(0.))
                .rounded(px(8.))
                .when(!current, |button| button.text_color(muted))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(3.))
                        .text_size(px(11.))
                        .child(Icon::new(icon).size(px(21.)))
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(cx, |tracker| tracker.press_section(section));
                }))
        });
        div()
            .absolute()
            .left_0()
            .top_0()
            .h_full()
            .w(px(RAIL))
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(6.))
            .py(px(8.))
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .children(sections)
    }

    /// The panel stays while the cursor is on it or someone types in its field.
    fn peek(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wanted = self.hovered || self.side.contains_focused(window, cx);
        self.change(cx, |tracker| tracker.peek_panel(wanted));
    }

    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Tracker)) {
        self.tracker.update(cx, |tracker, cx| {
            change(tracker);
            cx.notify();
        });
    }

    /// Messages over the map. A red bar only where something failed.
    fn banners(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let banner = |text: SharedString, bad: bool, buttons: Vec<Button>, cx: &App| {
            let theme = cx.theme();
            let side = if bad {
                theme.danger
            } else {
                theme.muted_foreground
            };
            float(cx)
                .overflow_hidden()
                .flex()
                .child(div().w(px(4.)).flex_shrink_0().bg(side))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(12.))
                        .py(px(10.))
                        .pl(px(14.))
                        .pr(px(12.))
                        .child(div().flex_1().min_w_0().child(text))
                        .children(buttons),
                )
        };
        let tracker = self.tracker.read(cx);
        let all: [(_, _, fn(&mut Tracker)); 3] = [
            ("dismiss", tracker.error.clone(), |t| t.error = None),
            ("dismiss-save", tracker.save_error.clone(), |t| {
                t.save_error = None;
            }),
            ("dismiss-notice", tracker.notice.clone(), |t| {
                t.notice = None;
            }),
        ];
        let mut banners = vec![];
        for (id, text, clear) in all {
            let Some(text) = text else { continue };
            let dismiss = ui::button(id)
                .label(t!("app.dismiss"))
                .on_click(cx.listener(move |this, _, _, cx| this.change(cx, clear)));
            banners.push(banner(text, id != "dismiss-notice", vec![dismiss], cx));
        }
        if tracker.welcome && !tracker.has_no_map() {
            let id = tracker.profile.id;
            let pick = ui::button("welcome-pick")
                .primary()
                .label(t!("welcome.pick"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let tracker = this.tracker.clone();
                    let bind = move |save, known, cx: &mut App| {
                        tracker.update(cx, |tracker, cx| {
                            tracker.bind_profile(id, &save, known);
                            cx.notify();
                        });
                    };
                    save_picker::open(this.tracker.clone(), Some(id), bind, window, cx);
                }));
            let show = ui::button("welcome-show")
                .label(t!("welcome.show"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.change(cx, |tracker| {
                        tracker.change_view(|view| view.show_spoilers = true);
                    });
                }));
            banners.push(banner(t!("welcome.text"), false, vec![pick, show], cx));
        }
        let tracker = self.tracker.read(cx);
        if let Some(text) = tracker.stranger_text() {
            let buttons = [
                (
                    "stranger-new",
                    t!("save.stranger_new"),
                    Tracker::move_stranger_out as fn(&mut Tracker),
                ),
                (
                    "stranger-same",
                    t!("save.stranger_same"),
                    Tracker::accept_stranger,
                ),
            ];
            let buttons = buttons.map(|(id, label, act)| {
                let button = ui::button(id).label(label);
                button.on_click(cx.listener(move |this, _, _, cx| this.change(cx, act)))
            });
            banners.push(banner(text, true, buttons.into(), cx));
        }
        // One question at a time.
        if tracker.updates.is_none() && !tracker.welcome && !self.bench {
            let buttons = [
                ("updates-yes", t!("updates.yes"), true),
                ("updates-no", t!("updates.no"), false),
            ];
            let buttons = buttons.map(|(id, label, on)| {
                let answer = move |t: &mut Tracker| t.set_updates(on);
                let click = cx.listener(move |this, _, _, cx| this.change(cx, answer));
                ui::button(id).label(label).on_click(click)
            });
            let text = format!("{} {}", t!("updates.question"), t!("updates.hint"));
            banners.push(banner(text.into(), false, buttons.into(), cx));
        }
        if let Some(version) = self.update {
            let open = ui::button("update-open")
                .primary()
                .label(t!("updates.open"))
                .on_click(move |_, _, cx| cx.open_url(&updates::page(version)));
            let dismiss = ui::button("update-dismiss")
                .label(t!("app.dismiss"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update = None;
                    this.change(cx, |tracker| {
                        tracker.set_setting(updates::DISMISSED, &updates::text(version));
                    });
                }));
            let text = t!(
                "updates.found",
                version = updates::text(version),
                current = updates::text(updates::current())
            );
            banners.push(banner(text, false, vec![open, dismiss], cx));
        }
        if self.outdated {
            let prepare = ui::button("prepare")
                .primary()
                .label(t!("setup.again"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(PrepareMap), cx));
            let later = ui::button("later")
                .label(t!("app.dismiss"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.outdated = false;
                    cx.notify();
                }));
            banners.push(banner(
                t!("setup.outdated"),
                false,
                vec![prepare, later],
                cx,
            ));
        }
        banners
    }

    /// Toast at the bottom; it fades by itself, hence the timer.
    fn toast(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let tracker = self.tracker.read(cx);
        let toast = tracker.screen.toast.clone()?;
        let left = TOAST_TIME.checked_sub(toast.since.elapsed())?;
        let (from, to) = (tracker.left_edge(), tracker.right_edge());
        if self.toast_since != Some(toast.since) {
            self.toast_since = Some(toast.since);
            self.toast_timer = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(left).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            });
        }
        let undo = toast.undo.then(|| {
            ui::link("undo", t!("undo"), cx).on_click(cx.listener(|this, _, _, cx| {
                this.change(cx, |tracker| tracker.screen.toast = None);
                this.undo(false, cx);
            }))
        });
        let toast = float(cx)
            .flex()
            .items_center()
            .gap(px(10.))
            .py(px(7.))
            .pl(px(14.))
            .pr(px(if undo.is_some() { 8. } else { 14. }))
            .child(toast.text)
            .children(undo);
        let row = div()
            .absolute()
            .bottom(px(20.))
            .left(px(from))
            .right(px(to))
            .flex()
            .justify_center();
        Some(row.child(toast))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tracker = self.tracker.read(cx);
        if tracker.panel_moves() {
            window.request_animation_frame();
        }
        let (edge, card) = (tracker.left_edge(), tracker.card_open());
        let layers = self.map.update(cx, |map, cx| map.layer_switch(cx));
        let banners = self.banners(cx);
        let toast = self.toast(cx);
        // Messages don't go under the buttons or the card, which can be wider than the buttons.
        let top = div()
            .absolute()
            .top(px(GAP))
            .left(px(edge + GAP))
            .right(px(GAP))
            .flex()
            .items_start()
            .justify_between()
            .gap(px(GAP))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(560.))
                    .gap(px(8.))
                    .children(banners),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .justify_end()
                    .when(card, |place| place.min_w(px(CARD)))
                    .child(layers),
            );
        let theme = cx.theme();
        // Cache: moving the map must not redraw the panels.
        let whole = || StyleRefinement::default().size_full();
        let panel = div()
            .absolute()
            .top_0()
            .left(px(edge - PANEL))
            .w(px(PANEL))
            .h_full()
            .child(self.left.clone().cached(whole()));
        div()
            .key_context("Workspace")
            .on_action(cx.listener(|this, _: &Search, window, cx| {
                this.change(cx, |tracker| {
                    tracker.choose_section(Section::Map);
                    tracker.peek_panel(true);
                });
                let search = this.left.read(cx).search.clone();
                search.update(cx, |input, cx| input.focus(window, cx));
            }))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(false, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.undo(true, cx)))
            .on_action(cx.listener(Self::escape))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme.background)
            .text_color(theme.foreground)
            .line_height(relative(1.4))
            .child(self.map.clone())
            .child(top)
            .when(card, |this| this.child(self.right.clone()))
            .children(toast)
            .child(
                // Rail and panel together: moving the cursor between them doesn't count as leaving.
                div()
                    .id("side")
                    .track_focus(&self.side)
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(edge))
                    .occlude()
                    .on_hover(cx.listener(|this, inside: &bool, window, cx| {
                        this.hovered = *inside;
                        this.peek(window, cx);
                    }))
                    // A hidden panel doesn't exist at all: Tab can't reach its fields.
                    .when(edge > RAIL, |side| side.child(panel))
                    .child(self.rail(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui_kit::{
        AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext, base::Root, px,
        size,
    };
    use tracker_core::{Categories, Layer, MarkerData};

    use super::{Tracker, Workspace, bind_keys};

    fn data() -> MarkerData {
        crate::demo::markers(300, &Categories::builtin())
    }

    fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let mut content = None;
        let window = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
            let view = cx.new(|cx| {
                Workspace::new(Tracker::for_test(data()), Path::new(""), false, window, cx)
            });
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        (
            content.unwrap(),
            VisualTestContext::from_window(window.into(), cx),
        )
    }

    fn select(view: &Entity<Workspace>, marker: usize, cx: &mut VisualTestContext) {
        view.update(cx, |this, cx| {
            this.tracker.update(cx, |tracker, cx| {
                tracker.travel_to(marker);
                cx.notify();
            });
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn map_keys_mark_and_switch_layers(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx);
        let cx = &mut cx;
        select(&view, 0, cx);
        let found = |cx: &mut VisualTestContext| {
            view.update(cx, |this, cx| this.tracker.read(cx).status(0).found())
        };
        cx.simulate_keystrokes("space");
        assert!(found(cx));
        cx.simulate_keystrokes(keys!("z"));
        assert!(!found(cx));
        cx.simulate_keystrokes(keys!("y"));
        assert!(found(cx));
        for (key, layer) in [
            ("2", Layer::Underground),
            ("3", Layer::Dlc),
            ("1", Layer::Surface),
        ] {
            cx.simulate_keystrokes(key);
            let now = view.update(cx, |this, cx| this.tracker.read(cx).view().layer());
            assert_eq!(now, layer);
        }
    }

    /// The panel slides out to the cursor and stays while it's there or someone types in its field.
    #[gpui_kit::test]
    fn panel_follows_the_cursor_and_the_typing(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx);
        let cx = &mut cx;
        let press = |cx: &mut VisualTestContext| {
            view.update(cx, |this, cx| {
                this.change(cx, |tracker| tracker.press_section(super::Section::Map));
            });
            cx.run_until_parked();
        };
        let to = |cx: &mut VisualTestContext, x: f32| {
            cx.simulate_mouse_move(gpui_kit::point(px(x), px(500.)), None, Default::default());
            std::thread::sleep(std::time::Duration::from_millis(200));
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            view.update(cx, |this, cx| this.tracker.read(cx).panel_visible())
        };
        // Only the foreground window is told about focus changes.
        cx.update(|window, _| window.activate_window());
        press(cx);
        assert!(!to(cx, 700.));
        assert!(to(cx, 30.), "at the edge");
        assert!(to(cx, 200.), "on the panel itself");
        assert!(!to(cx, 700.), "left");
        cx.simulate_keystrokes(keys!("f"));
        assert!(to(cx, 710.), "typing in search");
        cx.simulate_keystrokes("escape");
        assert!(!to(cx, 720.));
        press(cx);
        assert!(to(cx, 700.), "pinned");
    }

    /// Real files and `notify`, so we really wait; pauses run on the test clock.
    #[gpui_kit::test]
    fn save_file_is_followed(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx);
        let cx = &mut cx;
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("rrm-watch-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("ER0000.sl2");
        let tracker = view.update(cx, |this, _| this.tracker.clone());
        tracker.update(cx, |t, cx| {
            let save = tracker_core::SaveBinding {
                path: path.to_string_lossy().into_owned(),
                slot: 0,
            };
            t.bind_profile(t.profile.id, &save, Default::default());
            cx.notify();
        });
        let mut wait_for = |key: &str| {
            let text = crate::i18n::text(key);
            for _ in 0..500 {
                cx.executor()
                    .advance_clock(std::time::Duration::from_secs(2));
                cx.run_until_parked();
                let error = tracker.update(cx, |t, _| t.save_error.clone());
                if error.is_some_and(|e| e.contains(text.as_ref())) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("no message {key}");
        };
        wait_for("save.error.missing");
        std::fs::write(&path, "это не сейв").unwrap();
        wait_for("save.error.not_a_save");
        std::fs::write(&path, "BND4").unwrap();
        wait_for("save.error.truncated");
        std::fs::remove_file(&path).unwrap();
        wait_for("save.error.missing");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Reading a save started for one profile but another
    /// is open now: the result must not land in it.
    #[gpui_kit::test]
    fn a_save_read_for_one_profile_never_lands_in_another(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx);
        let cx = &mut cx;
        cx.executor().allow_parking();
        let path = std::env::temp_dir().join(format!("rrm-other-{}.sl2", std::process::id()));
        std::fs::write(&path, "это не сейв").unwrap();
        let tracker = view.update(cx, |this, _| this.tracker.clone());
        let first = tracker.update(cx, |t, cx| {
            let first = t.profile.id;
            t.create_profile("Второй", 0);
            let save = tracker_core::SaveBinding {
                path: path.to_string_lossy().into_owned(),
                slot: 0,
            };
            t.bind_profile(t.profile.id, &save, Default::default());
            cx.notify();
            first
        });
        // The read is queued but not finished.
        tracker.update(cx, |t, cx| {
            t.switch_profile(first);
            cx.notify();
        });
        cx.run_until_parked();
        tracker.update(cx, |t, _| assert_eq!(t.save_error, None));
        std::fs::remove_file(&path).unwrap();
    }

    /// Nothing goes online until the user says yes; a dismissed version isn't offered again.
    #[gpui_kit::test]
    fn updates_wait_for_permission(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx);
        let cx = &mut cx;
        view.update(cx, |this, cx| {
            assert!(this.updates(cx).is_none() && this.update_task.is_none());
            this.change(cx, |tracker| tracker.set_updates(false));
        });
        cx.run_until_parked();
        view.update(cx, |this, cx| {
            assert!(this.update_task.is_none());
            this.offer(Some([9, 0, 0]), cx);
            assert_eq!(this.update, Some([9, 0, 0]));
            this.change(cx, |t| t.set_setting(crate::updates::DISMISSED, "9.0.0"));
            this.offer(Some([9, 0, 0]), cx);
            assert_eq!(this.update, None);
            this.offer(Some([9, 0, 1]), cx);
            assert_eq!(this.update, Some([9, 0, 1]));
        });
    }

    #[gpui_kit::test]
    fn typing_in_search_does_not_trigger_map_keys(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx);
        let cx = &mut cx;
        cx.simulate_keystrokes(keys!("f"));
        cx.simulate_input("test 2");
        cx.run_until_parked();
        view.update(cx, |this, cx| {
            assert_eq!(this.left.read(cx).search.read(cx).value(), "test 2");
            assert_eq!(this.tracker.read(cx).view().layer(), Layer::Surface);
        });
        cx.simulate_keystrokes("escape");
        let on_map = view.update_in(cx, |this, window, cx| {
            this.map.focus_handle(cx).is_focused(window)
        });
        assert!(on_map);
    }

    #[gpui_kit::test]
    fn note_is_saved_for_its_own_marker(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx);
        let cx = &mut cx;
        select(&view, 0, cx);
        view.update_in(cx, |this, window, cx| {
            this.right
                .update(cx, |right, cx| right.focus_note(window, cx));
        });
        cx.simulate_input("ключ 1");
        // Another marker selected while the field still has focus.
        select(&view, 1, cx);
        view.update(cx, |this, cx| {
            let tracker = this.tracker.read(cx);
            let note = |i: usize| tracker.annotation(&tracker.marker(i).id).note;
            assert_eq!((note(0).as_str(), note(1).as_str()), ("ключ 1", ""));
        });
    }
}
