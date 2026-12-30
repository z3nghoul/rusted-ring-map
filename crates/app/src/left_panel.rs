//! Left panel: a header with the character and the section picked on the rail.

use std::{collections::HashSet, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::{
    i18n::t,
    icons::Icons,
    tracker::{Section, Tracker},
    ui::{self, small},
};

mod items;
mod map;
mod profile;
mod quests;
mod settings;

/// Icon of a list row.
const DOT: f32 = 22.;

pub struct LeftPanel {
    tracker: Entity<Tracker>,
    icons: Rc<Icons>,
    pub search: Entity<InputState>,
    language: Entity<ui::LanguageList>,
    /// Expanded lists.
    folds: HashSet<String>,
    scroll: ScrollHandle,
    quest_anchor: ScrollAnchor,
    /// The section drawn now: a new one starts scrolled to the top.
    section: Section,
    /// Version of the game whose files the map was built from.
    game_version: Option<String>,
    _subscriptions: [Subscription; 3],
}

/// The texts name the Windows key.
fn search_hint() -> SharedString {
    let hint = t!("search.placeholder");
    if cfg!(target_os = "macos") {
        hint.replace("Ctrl", "Cmd").into()
    } else {
        hint
    }
}

impl LeftPanel {
    pub fn new(
        tracker: Entity<Tracker>,
        icons: Rc<Icons>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(search_hint()));
        let (language, follow_language) = ui::language_list(Self::set_language, window, cx);
        let scroll = ScrollHandle::new();
        Self {
            _subscriptions: [
                cx.observe_in(&tracker, window, |this, _, window, cx| {
                    let (section, asked) = this.tracker.update(cx, |tracker, _| {
                        let asked = std::mem::take(&mut tracker.quest_asked);
                        (tracker.screen.section, asked)
                    });
                    if this.section != section {
                        this.section = section;
                        this.scroll.set_offset(Point::default());
                    }
                    if asked {
                        // A row's position is only known after it has been drawn.
                        let anchor = this.quest_anchor.clone();
                        window.on_next_frame(move |window, cx| anchor.scroll_to(window, cx));
                    }
                    cx.notify();
                }),
                cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.scroll.set_offset(Point::default());
                        cx.notify();
                    }
                }),
                follow_language,
            ],
            section: tracker.read(cx).screen.section,
            tracker,
            icons,
            search,
            language,
            folds: ["places", "gear", "foes", "weapon"]
                .map(String::from)
                .into(),
            quest_anchor: ScrollAnchor::for_handle(scroll.clone()),
            scroll,
            game_version: game_version(),
        }
    }

    fn change(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut Tracker)) {
        self.tracker.update(cx, |tracker, cx| {
            change(tracker);
            cx.notify();
        });
    }

    /// Button handler that changes app state.
    fn act(
        cx: &mut Context<Self>,
        change: impl Fn(&mut Tracker) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, _, cx| this.change(cx, &change))
    }

    fn is_open(&self, key: &str) -> bool {
        self.folds.contains(key)
    }

    fn toggle_fold(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.folds.remove(key) {
            self.folds.insert(key.into());
        }
        cx.notify();
    }

    /// Collapsible list header, with whatever goes to its right.
    fn fold(
        &self,
        key: &str,
        title: SharedString,
        extra: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.is_open(key);
        let arrow = ui::glyph(IconName::ChevronRight)
            .size(px(14.))
            .text_color(cx.theme().muted_foreground)
            .when(open, |arrow| arrow.rotate(percentage(0.25)));
        let name = key.to_string();
        let button = div()
            .id(SharedString::from(format!("fold-{key}")))
            .role(Role::Button)
            .aria_expanded(open)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .ml(px(-4.))
            .min_h(px(34.))
            .cursor_pointer()
            .font_weight(FontWeight::SEMIBOLD)
            .child(arrow)
            .child(div().flex_1().min_w_0().child(title))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(&name, cx)));
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .mt(px(2.))
            .child(button)
            .children(extra)
    }

    /// Round category icon, or a picture in its circle.
    fn dot(
        &self,
        category: &str,
        picture: Option<&str>,
        side: f32,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let category = self.tracker.read(cx).categories.index(category);
        let scale = window.scale_factor();
        let image = self.icons.round(category, picture, None, side, scale);
        img(image).size(px(side)).flex_none().into_any_element()
    }

    /// Marker row: the selected one is highlighted, a found one dimmed.
    fn list_row(
        &self,
        id: impl Into<ElementId>,
        chosen: bool,
        found: bool,
        image: AnyElement,
        cx: &App,
    ) -> Stateful<Div> {
        let (hover, muted) = (cx.theme().accent, cx.theme().muted_foreground);
        ui::row(id, cx)
            .role(Role::Button)
            .when(chosen, |row| row.bg(hover))
            .when(found, |row| row.text_color(muted))
            .child(div().when(found, |dot| dot.opacity(0.5)).child(image))
    }

    /// Character name, level and play time, or the profile if there's no save.
    fn character(&self, cx: &App) -> Div {
        let tracker = self.tracker.read(cx);
        let line = tracker.character.as_ref().map(|c| {
            let level = t!("char.level", level = c.level);
            let ng = match tracker.playthrough.cycle.unwrap_or_default() {
                0 => t!("char.ng"),
                cycle => format!("{}+{cycle}", t!("char.ng")).into(),
            };
            let minutes = c.played / 60;
            let (hours, minutes) = (minutes / 60, minutes % 60);
            format!("{level} · {ng} · {hours}:{minutes:02}")
        });
        let name = match &tracker.character {
            Some(character) => character.name.clone(),
            None => tracker.profile.name.clone(),
        };
        let name = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name);
        div()
            .pb(px(10.))
            .mb(px(12.))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(name)
                    .children(line),
            )
            .child(small(profile::save_line(tracker.profile.save.as_ref()), cx))
    }
}

impl Render for LeftPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.tracker.read(cx).screen.section;
        let content = match section {
            Section::Map => self.map_section(window, cx),
            Section::Quests => self.quests_section(cx),
            Section::Items => self.items_section(window, cx),
            Section::Settings => self.settings_section(cx),
        };
        let head = div().pt(px(12.)).px(px(14.)).child(self.character(cx));
        let title = |text: SharedString| {
            div()
                .mb(px(2.))
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
                .into_any_element()
        };
        let head = head.child(match section {
            Section::Map => Input::new(&self.search)
                .cleanable(true)
                .h(px(35.))
                .bg(ui::field(cx))
                .into_any_element(),
            Section::Items => title(t!("legendary.title")),
            _ => title(t!(format!("sec.{}", section.id()))),
        });
        let body = div()
            .id("body")
            .size_full()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .child(content.pt(px(10.)).px(px(14.)).pb(px(24.)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(head)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

/// A title with a dimmed line under it; long text is cut off.
fn two_lines(name: SharedString, about: SharedString, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(div().child(name))
        .child(small(about, cx))
}

fn game_version() -> Option<String> {
    let manifest = crate::folders::data().join("manifest.json");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(manifest).ok()?).ok()?;
    Some(manifest.get("game_version")?.as_str()?.to_string())
}
