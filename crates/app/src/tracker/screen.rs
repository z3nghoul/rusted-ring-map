//! What is open on screen: section, panel, card, toast. Independent of the profile.

use std::time::{Duration, Instant};

use gpui_kit::SharedString;

use super::Tracker;
use crate::ui::{CARD, GAP, PANEL, RAIL};

/// Time the panel takes to hide and slide out.
const PANEL_TIME: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Map,
    Quests,
    Items,
    Settings,
}

impl Section {
    pub const ALL: [Self; 4] = [Self::Map, Self::Quests, Self::Items, Self::Settings];

    pub fn id(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Quests => "quests",
            Self::Items => "items",
            Self::Settings => "settings",
        }
    }
}

/// Toast at the bottom of the map.
#[derive(Clone)]
pub struct Toast {
    pub text: SharedString,
    /// Whether to offer "Undo".
    pub undo: bool,
    pub since: Instant,
}

/// A smooth 0 to 1 transition and back; can be reversed halfway.
#[derive(Clone, Copy)]
pub struct Slide {
    from: f32,
    on: bool,
    since: Option<Instant>,
}

impl Slide {
    pub fn at(on: bool) -> Self {
        Self {
            from: f32::from(on),
            on,
            since: None,
        }
    }

    pub fn turn(&mut self, on: bool) {
        if self.on != on {
            *self = Self {
                from: self.now(),
                on,
                since: Some(Instant::now()),
            };
        }
    }

    pub fn moves(&self) -> bool {
        self.since.is_some_and(|since| since.elapsed() < PANEL_TIME)
    }

    pub fn now(&self) -> f32 {
        let part = self.since.map_or(1.0, |since| {
            (since.elapsed().as_secs_f32() / PANEL_TIME.as_secs_f32()).min(1.0)
        });
        let eased = 1.0 - (1.0 - part).powi(2);
        self.from + (f32::from(self.on) - self.from) * eased
    }
}

pub struct Screen {
    pub section: Section,
    /// The panel is pinned. An unpinned one slides out only while the cursor is on it.
    pub pinned: bool,
    peek: bool,
    /// Just unpinned: it doesn't slide out again until the cursor leaves it.
    rest: bool,
    shown: Slide,
    /// A pinned one also pushes the map's edge.
    pin: Slide,
    pub inertia: bool,
    /// Show zoom and coordinates?
    pub readout: bool,
    pub toast: Option<Toast>,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            section: Section::Map,
            pinned: true,
            peek: false,
            rest: false,
            shown: Slide::at(true),
            pin: Slide::at(true),
            inertia: true,
            readout: false,
            toast: None,
        }
    }
}

impl Tracker {
    pub(super) fn load_screen(&mut self) {
        let section = self.setting("section").unwrap_or_default();
        let section = Section::ALL.into_iter().find(|s| s.id() == section);
        let pinned = self.setting("panel").as_deref() != Some("off");
        self.screen = Screen {
            section: section.unwrap_or_default(),
            pinned,
            shown: Slide::at(pinned),
            pin: Slide::at(pinned),
            inertia: self.setting("inertia").as_deref() != Some("off"),
            readout: self.setting("readout").as_deref() == Some("on"),
            ..Screen::default()
        };
    }

    /// Clicking a section pins the panel, clicking the pinned section hides it.
    pub fn press_section(&mut self, section: Section) {
        if self.screen.pinned && self.screen.section == section {
            self.screen.rest = true;
            self.screen.peek = false;
            self.pin_panel(false);
        } else {
            self.open_section(section);
        }
    }

    /// Opens a section and pins the panel.
    pub fn open_section(&mut self, section: Section) {
        self.choose_section(section);
        self.pin_panel(true);
    }

    pub fn choose_section(&mut self, section: Section) {
        if self.screen.section != section {
            self.screen.section = section;
            self.set_setting("section", section.id());
        }
    }

    fn pin_panel(&mut self, pinned: bool) {
        if self.screen.pinned != pinned {
            self.screen.pinned = pinned;
            self.set_flag("panel", pinned);
        }
        self.slide_panel();
    }

    /// `wanted`: the cursor is on the panel or someone is typing in its field.
    pub fn peek_panel(&mut self, wanted: bool) {
        self.screen.rest &= wanted;
        self.screen.peek = wanted && !self.screen.rest;
        self.slide_panel();
    }

    fn slide_panel(&mut self) {
        let (visible, pinned) = (self.panel_visible(), self.screen.pinned);
        self.screen.shown.turn(visible);
        self.screen.pin.turn(pinned);
    }

    pub fn panel_visible(&self) -> bool {
        self.screen.pinned || self.screen.peek
    }

    fn set_flag(&mut self, key: &str, on: bool) {
        self.set_setting(key, if on { "on" } else { "off" });
    }

    pub fn set_inertia(&mut self, on: bool) {
        self.screen.inertia = on;
        self.set_flag("inertia", on);
    }

    pub fn set_updates(&mut self, on: bool) {
        self.updates = Some(on);
        self.set_flag(crate::updates::SETTING, on);
    }

    pub fn set_readout(&mut self, on: bool) {
        self.screen.readout = on;
        self.set_flag("readout", on);
    }

    pub fn panel_moves(&self) -> bool {
        self.screen.shown.moves() || self.screen.pin.moves()
    }

    /// Right edge of the panel, or of the rail without it. Moves with the panel while it slides.
    pub fn left_edge(&self) -> f32 {
        RAIL + PANEL * self.screen.shown.now()
    }

    /// How much of the map is covered on the left for
    /// good: a temporarily slid out panel doesn't count.
    pub fn covered_left(&self) -> f32 {
        RAIL + PANEL * self.screen.pin.now()
    }

    /// Is there anything to show in the card?
    pub fn card_open(&self) -> bool {
        self.active_marker().is_some() || self.closed_region.is_some()
    }

    /// How much room the card takes on the right.
    pub fn right_edge(&self) -> f32 {
        if self.card_open() { CARD + GAP } else { 0.0 }
    }

    pub fn say(&mut self, text: SharedString, undo: bool) {
        self.screen.toast = Some(Toast {
            text,
            undo,
            since: Instant::now(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{PANEL, RAIL, Section, Tracker};

    #[test]
    fn panel_peeks_under_the_cursor_and_is_pinned_by_a_click() {
        let mut t = Tracker::for_test(crate::demo::markers(
            10,
            &tracker_core::Categories::builtin(),
        ));
        let wait = || std::thread::sleep(super::PANEL_TIME);
        assert!(t.screen.pinned);
        t.press_section(Section::Map);
        assert!(!t.panel_visible());
        // The cursor is still on the rail: a panel hidden by a click doesn't pop back.
        t.peek_panel(true);
        assert!(!t.panel_visible());
        t.peek_panel(false);
        t.peek_panel(true);
        assert!(t.panel_visible() && !t.screen.pinned);
        wait();
        assert_eq!((t.left_edge(), t.covered_left()), (RAIL + PANEL, RAIL));
        t.press_section(Section::Map);
        t.peek_panel(false);
        assert!(t.panel_visible(), "pinned");
        wait();
        assert_eq!(t.covered_left(), RAIL + PANEL);
        assert!(!t.panel_moves());
    }
}
