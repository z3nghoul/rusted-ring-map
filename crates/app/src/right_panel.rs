//! Right panel: marker card, stack list, closed region.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Selectable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_core::{CUSTOM_CATEGORY, STAMPS, State, Status, Visibility, localized};

use crate::{
    i18n::{self, t},
    icons::{Icons, LOOK_COLORS, SHAPES},
    map_view::near_picture,
    tracker::{BOSS_PLACES, Tracker, is_boss},
    ui::{self, CARD, CARD_TOP, GAP, caption, float, small},
};

mod person;
mod quest;

pub use person::state_name;

const CHOICE: f32 = 26.;
/// Marker icon and item pictures in the card.
const HEADER: f32 = 54.0;
const ITEM: f32 = 30.0;
/// Row icon.
const DOT: f32 = 22.0;

pub struct RightPanel {
    tracker: Entity<Tracker>,
    icons: Rc<Icons>,
    note: Entity<TextareaState>,
    name: Entity<InputState>,
    /// Profile and marker whose texts are in the input fields now.
    editing: Option<(i64, String)>,
    _subscriptions: [Subscription; 3],
}

impl RightPanel {
    pub fn new(
        tracker: Entity<Tracker>,
        icons: Rc<Icons>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12));
        let name = cx.new(|cx| InputState::new(window, cx));
        Self {
            _subscriptions: [
                cx.observe_in(&tracker, window, |this, _, window, cx| {
                    this.sync(window, cx);
                    cx.notify();
                }),
                cx.subscribe(&note, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Blur) {
                        this.flush(cx);
                    }
                }),
                cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.flush(cx);
                    }
                }),
            ],
            tracker,
            icons,
            note,
            name,
            editing: None,
        }
    }

    /// Saves what was typed. Called on focus loss, marker change and window close.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        let Some((profile, id)) = self.editing.clone() else {
            return;
        };
        let note = self.note.read(cx).value().to_string();
        let name = self.name.read(cx).value().trim().to_string();
        self.tracker.update(cx, |tracker, cx| {
            // The profile or own marker may have disappeared while the text sat in the field.
            if !tracker.profiles.iter().any(|p| p.id == profile) {
                return;
            }
            let changed = tracker.stored_texts(profile, &id);
            let Some((old_note, old_name)) = changed else {
                return;
            };
            if note != old_note {
                tracker.annotate(profile, &id, |a| a.note = note);
                cx.notify();
            }
            if old_name.is_some_and(|old| old != name && !name.is_empty()) {
                tracker.rename_custom(profile, &id, &name);
                cx.notify();
            }
        });
    }

    /// Shows the opened marker's texts in the fields, saving the previous one's.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tracker = self.tracker.read(cx);
        let active = tracker.active_marker();
        let key = active.map(|i| (tracker.profile.id, tracker.marker(i).id.clone()));
        let switched = self.editing != key;
        if switched {
            self.flush(cx);
            self.editing = key;
        }
        let Some(i) = active else { return };
        let tracker = self.tracker.read(cx);
        let marker = tracker.marker(i);
        let note = tracker.annotation(&marker.id).note;
        let name = localized(&marker.name, &i18n::current()).to_string();
        // Outside changes such as undo must not overwrite what is being typed.
        if switched || !self.note.focus_handle(cx).is_focused(window) {
            self.note.update(cx, |input, cx| {
                if input.value() != note {
                    input.set_value(note, window, cx);
                }
            });
        }
        if switched || !self.name.focus_handle(cx).is_focused(window) {
            self.name.update(cx, |input, cx| {
                if input.value() != name {
                    input.set_value(name, window, cx);
                }
            });
        }
    }

    #[cfg(test)]
    pub fn focus_note(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.note.update(cx, |note, cx| note.focus(window, cx));
    }

    fn act(
        cx: &mut Context<Self>,
        change: impl Fn(&mut Tracker) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, _, cx| {
            this.tracker.update(cx, |tracker, cx| {
                change(tracker);
                cx.notify();
            });
        })
    }

    /// Title and close button.
    fn header(title: SharedString, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let close = Button::new("close")
            .ghost()
            .icon(ui::glyph(IconName::Close).text_color(muted))
            .size(px(28.))
            .mt(px(-4.))
            .mr(px(-6.))
            .tooltip(t!("marker.close"))
            .on_click(Self::act(cx, |t| t.select(None)));
        let title = div()
            .flex_1()
            .min_w_0()
            .text_size(px(17.))
            .line_height(relative(1.25))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        div().flex().gap(px(8.)).child(title).child(close)
    }

    fn closed_region(&self, region: String, cx: &mut Context<Self>) -> Div {
        column()
            .child(Self::header(t!("region.unknown"), cx))
            .child(
                div()
                    .mt(px(8.))
                    .mb(px(12.))
                    .child(t!("region.unknown_hint")),
            )
            .child(
                ui::button("open-region")
                    .primary()
                    .w_full()
                    .label(t!("region.open"))
                    .on_click(Self::act(cx, move |t| t.open_region(&region, true))),
            )
    }

    /// Picking the icon and color of your own marker.
    fn look(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let marker = tracker.marker(i);
        let id = marker.id.clone();
        let current = marker.look.clone().unwrap_or_default();
        let category = tracker.categories.index(CUSTOM_CATEGORY);
        let scale = window.scale_factor();
        let (line, text) = (cx.theme().border, cx.theme().foreground);
        let edge = |chosen| if chosen { text } else { line };
        let choices = (0..SHAPES)
            .map(|n| format!("shape:{n}"))
            .chain(STAMPS.map(|n| format!("map/memo_{n}")));
        let shapes: Vec<_> = choices
            .enumerate()
            .map(|(n, icon)| {
                let look = tracker_core::Look {
                    icon: Some(icon.clone()),
                    color: current.color,
                };
                let image = self.icons.round(category, None, Some(&look), CHOICE, scale);
                let (id, chosen) = (id.clone(), current.icon.as_deref() == Some(&icon));
                Button::new(("shape", n))
                    .ghost()
                    .size(px(36.))
                    .px(px(0.))
                    .border_1()
                    .border_color(edge(chosen))
                    .selected(chosen)
                    .tooltip(t!("marker.look_icon", number = n + 1))
                    .child(img(image).size(px(CHOICE)))
                    .on_click(Self::act(cx, move |t| {
                        // Clicking again restores the normal icon.
                        let icon = (!chosen).then(|| icon.clone());
                        t.set_look(&id, |look| look.icon = icon);
                    }))
            })
            .collect();
        let colors: Vec<_> = LOOK_COLORS
            .into_iter()
            .enumerate()
            .map(|(n, color)| {
                let (id, chosen) = (id.clone(), current.color == Some(color));
                Button::new(("look-color", n))
                    .ghost()
                    .size(px(30.))
                    .px(px(0.))
                    .rounded_full()
                    .border_2()
                    .border_color(if chosen {
                        edge(true)
                    } else {
                        transparent_black()
                    })
                    .tooltip(t!("marker.look_color", number = n + 1))
                    .child(div().size(px(22.)).rounded_full().bg(rgb(color)))
                    .on_click(Self::act(cx, move |t| {
                        t.set_look(&id, |look| look.color = (!chosen).then_some(color));
                    }))
            })
            .collect();
        let row = || div().flex().flex_wrap().gap(px(5.));
        column()
            .child(caption(t!("marker.icon"), cx))
            .child(row().children(shapes))
            .child(caption(t!("marker.color"), cx))
            .child(row().children(colors))
    }

    /// Links between a dungeon and its bosses, a puzzle, gesture and reward.
    fn links(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let tracker = self.tracker.read(cx);
        if let Some(count) = tracker.arena_count(i) {
            return Some(div().child(t!("marker.arena_signs", count = count)));
        }
        let linked = tracker.link_rows(i);
        // Other places of the same find: one line per region.
        let mut elsewhere: Vec<(usize, SharedString, usize)> = vec![];
        for j in tracker.siblings(i) {
            let region = tracker.marker(j).region.as_deref();
            let place = region.map_or_else(|| tracker.name(j), |r| tracker.region_name(r));
            match elsewhere.iter_mut().find(|row| row.1 == place) {
                Some(row) => row.2 += 1,
                None => elsewhere.push((j, place, 1)),
            }
        }
        if linked.is_empty() && elsewhere.is_empty() {
            return None;
        }
        let marker = tracker.marker(i);
        let in_place = |j: usize| marker.parent.as_ref() == Some(&tracker.marker(j).id);
        let bosses = |row: &&(usize, usize)| is_boss(tracker.marker(row.0));
        let count = linked.iter().filter(bosses).count();
        let place = BOSS_PLACES.contains(&marker.category.as_str());
        let scale = window.scale_factor();
        // First what the marker is inside of or what's inside it, then the rest.
        let mut parts: [Vec<(usize, usize)>; 3] = Default::default();
        for (j, same) in linked {
            let part = if is_boss(marker) && in_place(j) {
                0
            } else if place && is_boss(tracker.marker(j)) {
                1
            } else {
                2
            };
            parts[part].push((j, same));
        }
        let bosses = if count > 1 {
            t!("marker.bosses")
        } else {
            t!("marker.boss")
        };
        let titles = [t!("marker.inside"), bosses, t!("marker.links")];
        let mut links = column();
        for (title, rows) in titles.into_iter().zip(parts) {
            if rows.is_empty() {
                continue;
            }
            links = links.child(caption(title, cx));
            for (j, same) in rows {
                links = links.child(self.linked(j, same, scale, cx));
            }
        }
        if !elsewhere.is_empty() {
            links = links.child(caption(t!("marker.or_here"), cx));
        }
        for (j, place, count) in elsewhere {
            let place = match count {
                1 => place,
                _ => format!("{place}: {count}").into(),
            };
            links = links.child(Self::jump(("or-here", j), j, place, cx));
        }
        Some(links)
    }

    /// A linked marker's row: icon, name, and a check mark if found.
    fn linked(&self, j: usize, same: usize, scale: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let tracker = self.tracker.read(cx);
        let name = match (same, tracker.visibility(j)) {
            (1, _) => tracker.name(j),
            (_, Visibility::Full) => format!("{}: {same}", tracker.name(j)).into(),
            _ => format!("{}: {same}", tracker.category_names(j)).into(),
        };
        let found = tracker.status(j).found();
        // A boss gets its rank icon, a dungeon the icon of the place itself.
        let category = tracker.categories.index(&tracker.marker(j).category);
        let image = self.icons.round(category, None, None, DOT, scale);
        ui::row(("link", j), cx)
            .child(img(image).size(px(DOT)).flex_none())
            .child(div().flex_1().min_w_0().child(name))
            .when(found, |row| row.child(ui::glyph(IconName::Check)))
            .on_click(Self::act(cx, move |t| t.travel_to(j)))
    }

    /// After what the marker disappears. The event name
    /// gives away the story, so it's hidden with the rest.
    fn until_text(&self, i: usize, cx: &App) -> Option<SharedString> {
        let tracker = self.tracker.read(cx);
        let u = tracker.marker(i).until.as_ref()?;
        let full = tracker.visibility(i) == Visibility::Full;
        let event = localized(&u.text, &i18n::current()).to_string();
        Some(match (full, u.moves) {
            (true, _) if let Some(boss) = tracker.sign_boss(i) => {
                t!("marker.until_boss", name = tracker.name(boss))
            }
            (true, false) => t!("marker.until", event = event),
            (true, true) => t!("marker.leaves", event = event),
            (false, false) => t!("marker.until_hidden"),
            (false, true) => t!("marker.leaves_hidden"),
        })
    }

    fn item_rows(&self, i: usize, window: &Window, cx: &App) -> Vec<Div> {
        let tracker = self.tracker.read(cx);
        let marker = tracker.marker(i);
        let language = i18n::current();
        let pixels = |side: f32| (side * window.scale_factor()).round() as u32;
        // The item the marker was found by comes first, on a
        // plate. With a single one there's nothing to single out.
        let found_item = tracker.found_item.filter(|_| marker.items.len() > 1);
        let accent = cx.theme().accent;
        let mut items: Vec<_> = marker.items.iter().enumerate().collect();
        items.sort_by_key(|&(n, _)| Some(n) != found_item);
        items
            .into_iter()
            .map(|(n, item)| {
                let name = localized(&item.name, &language);
                let text = match item.count {
                    1 => name.to_string(),
                    count => format!("{name} ×{count}"),
                };
                let picture = item.picture.as_deref();
                let image = picture.and_then(|p| self.icons.bare(p, pixels(ITEM)));
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .min_h(px(34.))
                    .when(Some(n) == found_item, |row| {
                        row.mx(px(-8.)).px(px(8.)).rounded(px(6.)).bg(accent)
                    })
                    .children(image.map(|image| img(image).size(px(ITEM)).flex_none()))
                    .child(div().flex_1().min_w_0().child(text))
            })
            .collect()
    }

    /// "Mark as found", or a character's state; the star; where the mark came from.
    fn mark_rows(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let marker = tracker.marker(i);
        let id = marker.id.clone();
        let own = tracker.is_custom(i);
        // Plants and characters have no "found".
        let uncounted = !marker.counted();
        let status = tracker.status(i);
        let found = status.found();
        let manual = matches!(status, Status::Manual(_));
        let favorite = tracker.annotation(&id).favorite;
        let state = tracker.person(i).and_then(|person| tracker.state(person));
        let danger = cx.theme().danger;
        let star = if favorite {
            (IconName::StarFill, t!("marker.unfavorite"))
        } else {
            (IconName::Star, t!("marker.favorite"))
        };
        let star = ui::button("favorite")
            .icon(ui::glyph(star.0))
            .w(px(36.))
            .px(px(0.))
            .toggled(favorite)
            .tooltip(star.1)
            .when(favorite, |star| {
                star.bg(rgb(0x2b2620)).text_color(rgb(0xffd84d))
            })
            .on_click(Self::act(cx, move |t| {
                t.annotate(t.profile.id, &id, |a| a.favorite = !favorite)
            }));
        let main = if uncounted {
            // An unknown state isn't written out: some can't have one.
            let lost = state.is_some_and(|state| state != State::Alive);
            div()
                .flex_1()
                .when(lost, |state| state.text_color(danger))
                .children(state.map(state_name))
                .into_any_element()
        } else {
            ui::button("found")
                .flex_1()
                .toggled(found)
                .tooltip(t!("marker.space"))
                .map(|button| match found {
                    true => button
                        .icon(ui::glyph(IconName::Check))
                        .label(t!("marker.found")),
                    false => button.primary().label(t!("marker.mark_found")),
                })
                .on_click(Self::act(cx, |t| t.toggle_found()))
                .into_any_element()
        };
        let source = match status {
            _ if own || uncounted => None,
            Status::Manual(_) => Some(t!("marker.source_manual")),
            Status::Save(true) => Some(t!("marker.source_save")),
            _ => None,
        };
        let reset = manual && !own && !uncounted;
        let reset = reset.then(|| {
            ui::link("reset", t!("marker.reset"), cx)
                .mr(px(-6.))
                .on_click(Self::act(cx, |t| t.mark(None)))
        });
        column()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mt(px(12.))
                    .child(main)
                    .child(star),
            )
            .children(source.map(|source| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mt(px(6.))
                    .child(small(source, cx))
                    .children(reset)
            }))
    }

    fn card(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let marker = tracker.marker(i);
        let language = i18n::current();
        let own = tracker.is_custom(i);
        let full = tracker.visibility(i) == Visibility::Full;
        let found = tracker.status(i).found();
        let name = tracker.title(i);
        let category = tracker.category_names(i);
        let region = marker.region.as_deref().map(|r| tracker.region_name(r));
        let until = self.until_text(i, cx);
        let missed = tracker.is_missed(i);
        let edition = full && tracker.is_edition(i);
        let id = marker.id.clone();
        // The same icon as up close on the map: a hidden marker only shows its category.
        let header = self.icons.round(
            tracker.categories.index(tracker.icon_category(i)),
            near_picture(tracker, i, f64::MAX),
            marker.look.as_ref(),
            HEADER,
            window.scale_factor(),
        );
        let items = if full {
            self.item_rows(i, window, cx)
        } else {
            vec![]
        };
        let names: Vec<_> = if full && marker.place.is_none() {
            marker.items.iter().map(|item| item.name.clone()).collect()
        } else {
            vec![]
        };
        let hint = if full {
            localized(&marker.note, &language).to_string()
        } else {
            String::new()
        };
        let foe = tracker.categories.index(&marker.category);
        let foe = foe.is_some_and(|c| tracker.categories.all[c].group == "foes");
        let title = if foe {
            t!("marker.loot")
        } else {
            t!("marker.items")
        };
        let (danger, text) = (cx.theme().danger, cx.theme().foreground);
        let about = small(category, cx).children(region.map(|region| div().child(region)));
        let card = column()
            .child(Self::header(name, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .mt(px(10.))
                    .child(img(header).size(px(HEADER)).flex_none())
                    .child(about.flex_1().min_w_0()),
            )
            .when(edition, |card| {
                let badge = div()
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(text)
                    .text_size(px(12.))
                    .child(t!("marker.edition"));
                card.child(div().flex().mt(px(10.)).child(badge))
            })
            .when(missed, |card| {
                let missed = div().mt(px(10.)).text_color(danger);
                card.child(missed.child(t!("marker.missed")))
            })
            .children(
                until
                    .filter(|_| !found)
                    .map(|text| ui::until(text).mt(px(10.))),
            );
        if !full {
            let hint = div().my(px(12.)).child(t!("marker.masked_hint"));
            let reveal = ui::button("reveal")
                .primary()
                .w_full()
                .label(t!("marker.reveal"))
                .on_click(Self::act(cx, move |t| {
                    t.change_view(|view| {
                        view.revealed.insert(id.clone());
                    });
                }));
            return card.child(hint).child(reveal);
        }

        card.child(self.mark_rows(i, cx))
            .when(own, |card| {
                card.child(caption(t!("marker.name"), cx))
                    .child(Input::new(&self.name).bg(ui::field(cx)))
                    .child(self.look(i, window, cx))
            })
            .when(!hint.is_empty(), |card| {
                card.child(caption(t!("marker.hint"), cx)).child(hint)
            })
            .when(!items.is_empty(), |card| {
                card.child(caption(title, cx)).children(items)
            })
            .children(self.links(i, window, cx))
            .children(self.person(i, window, cx))
            .children(self.sellers(&names, cx))
            .children(self.quests_at(i, cx))
            .child(caption(t!("marker.note"), cx))
            .child(Textarea::new(&self.note).bg(ui::field(cx)))
            .when(own, |card| {
                card.child(
                    ui::button("delete-marker")
                        .w_full()
                        .mt(px(10.))
                        .text_color(danger)
                        .label(t!("marker.delete"))
                        .on_click(Self::act(cx, |t| t.delete_custom())),
                )
            })
    }
}

impl Render for RightPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tracker = self.tracker.read(cx);
        let region = tracker.closed_region.clone();
        let active = tracker.active_marker();
        let content = match (active, region) {
            (Some(i), _) => self.card(i, window, cx),
            (None, Some(region)) => self.closed_region(region, cx),
            (None, None) => column(),
        };
        float(cx)
            .absolute()
            .top(px(CARD_TOP))
            .right(px(GAP))
            .w(px(CARD))
            .max_h(window.viewport_size().height - px(ui::TITLE + CARD_TOP * 2.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                content
                    .pt(px(14.))
                    .px(px(16.))
                    .pb(px(16.))
                    .overflow_y_scrollbar(),
            )
    }
}

fn column() -> Div {
    div().flex().flex_col().gap_2()
}
