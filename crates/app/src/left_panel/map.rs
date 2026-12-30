//! The "Map" section: search, counter, filters, categories, missed things, regions.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, button::Button, tooltip::Tooltip};
use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_core::{CUSTOM_CATEGORY, Count, Layer, PLAYER, ViewState, localized};

use super::{DOT, LeftPanel, two_lines};
use crate::{
    i18n::{self, t},
    map_view::near_picture,
    ui::{self, chip_box, link, small},
};

/// Name, symbol, label, is it on, what toggles it.
type Filter = (
    &'static str,
    AnyElement,
    SharedString,
    bool,
    fn(&mut ViewState),
);

const MAX_RESULTS: usize = 30;

impl LeftPanel {
    pub(super) fn map_section(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let query = self.search.read(cx).value();
        if !query.trim().is_empty() {
            return self.results(&query, window, cx);
        }
        let categories = self.categories(window, cx);
        div()
            .child(self.progress(cx))
            .child(self.filters(cx))
            .child(self.all_or_none(cx))
            .children(self.here(window, cx))
            .children(categories)
            .children(self.missed(window, cx))
            .child(self.regions(cx))
    }

    fn results(&self, query: &str, window: &Window, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let (hits, total) = tracker.found_rows(query, MAX_RESULTS);
        let sales = tracker.sales_like(query);
        let drops = tracker.drop_rows(query);
        let rows: Vec<_> = hits
            .into_iter()
            .map(|row| {
                // Which of the items found by name are sold here, and for how much.
                let goods: Vec<SharedString> = sales
                    .iter()
                    .filter(|s| s.marker == row.marker)
                    .take(3)
                    .map(|s| {
                        let item = localized(&s.goods.item.name, &i18n::current()).to_string();
                        let terms = tracker.terms(&s.goods, s.lost);
                        t!("shop.sells", item = item, terms = terms)
                    })
                    .collect();
                let i = row.marker;
                let item = row.item.and_then(|n| tracker.marker(i).items.get(n));
                let picture = item.and_then(|item| item.picture.as_deref());
                let picture = picture.or_else(|| near_picture(tracker, i, f64::MAX));
                let image = self.dot(tracker.icon_category(i), picture, DOT, window, cx);
                let found = tracker.status(i).found();
                let chosen = tracker.active_marker() == Some(i);
                (row, found, chosen, goods, image)
            })
            .collect();
        let rows: Vec<_> = rows
            .into_iter()
            .map(|(hit, found, chosen, goods, image)| {
                let (i, item) = (hit.marker, hit.item);
                let text = two_lines(hit.name, hit.about, cx)
                    .children(goods.into_iter().map(|line| small(line, cx)));
                self.list_row(("result", i), chosen, found, image, cx)
                    .child(text)
                    .on_click(Self::act(cx, move |t| {
                        t.travel_to(i);
                        t.found_item = item;
                    }))
            })
            .collect();
        div()
            .when(total == 0 && drops.is_empty(), |list| {
                list.child(small(t!("search.nothing"), cx))
            })
            .children(rows)
            .when(total > MAX_RESULTS, |list| {
                let more = small(t!("search.more", count = MAX_RESULTS), cx);
                list.child(more.mt(px(8.)))
            })
            .children(drops.into_iter().take(MAX_RESULTS).map(|drop| {
                two_lines(drop.name, drop.about, cx)
                    .py(px(4.))
                    .into_any_element()
            }))
    }

    fn progress(&self, cx: &mut Context<Self>) -> Div {
        let Count { found, total } = self.tracker.read(cx).totals.unique;
        div().child(t!("progress.unique", found = found, total = total))
    }

    /// These act on the category list, so they sit right above it, apart from the filters.
    fn all_or_none(&self, cx: &mut Context<Self>) -> Div {
        let all = |id: &'static str, label, shown, cx: &mut Context<Self>| {
            ui::button(id)
                .outline()
                .label(label)
                .flex_1()
                .min_w_0()
                .on_click(Self::act(cx, move |t| t.show_all(shown)))
        };
        div()
            .flex()
            .gap(px(6.))
            .pt(px(10.))
            .mb(px(10.))
            .border_t_1()
            .border_color(cx.theme().border)
            .child(all("show-all", t!("filter.show_all"), true, cx))
            .child(all("hide-all", t!("filter.hide_all"), false, cx))
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let view = self.tracker.read(cx).view();
        let icon = |name| Icon::new(name).size(px(13.)).into_any_element();
        let dot = div().size(px(8.)).rounded_full().bg(rgb(ui::MISSABLE));
        let rows: [Filter; 3] = [
            (
                "hide-found",
                icon(IconName::Check),
                t!("filter.hide_found"),
                view.hide_found,
                |v| v.hide_found ^= true,
            ),
            (
                "favorites",
                icon(IconName::Star),
                t!("filter.only_favorites"),
                view.only_favorites,
                |v| v.only_favorites ^= true,
            ),
            (
                "missable",
                dot.into_any_element(),
                t!("filter.only_missable"),
                view.only_missable,
                |v| v.only_missable ^= true,
            ),
        ];
        let chips = rows.map(|(id, sign, label, on, toggle)| {
            chip_box(id, on, cx)
                .accessibility_label(label.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(sign)
                        .child(label),
                )
                .on_click(Self::act(cx, move |t| t.change_view(toggle)))
        });
        div()
            .flex()
            .flex_wrap()
            .gap(px(5.))
            .mt(px(8.))
            .mb(px(10.))
            .children(chips)
    }

    /// The player marker hides like a category, but "Show all" and "Hide all" leave it alone.
    fn here(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        // The figure sits up and left of the picture's middle. At this size its own middle falls on
        // a whole point, exactly in the middle of the ring.
        const SIDE: f32 = 15.;
        let tracker = self.tracker.read(cx);
        tracker.player?;
        let hidden = tracker.view().hide_player;
        let picture = self
            .icons
            .bare(PLAYER, (SIDE * window.scale_factor()).round() as u32);
        let image = div()
            .relative()
            .size(px(DOT))
            .flex_none()
            .rounded_full()
            .border_2()
            .border_color(rgb(0x4ff0ff))
            .bg(rgb(0x101114))
            .children(picture.map(|picture| {
                let picture = img(picture).size(px(SIDE));
                picture.absolute().left(px(2.)).top(px(2.))
            }))
            .into_any_element();
        let row = self.category_row("player", image, t!("map.here"), None, hidden, cx);
        Some(row.on_click(Self::act(cx, |t| {
            t.change_view(|view| view.hide_player ^= true);
        })))
    }

    /// There are more plants and materials than everything else, so "Show all" leaves them off.
    fn renewables(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        const ID: &str = "renewable";
        let hidden = !self.tracker.read(cx).view().show_renewables;
        let image = self.dot(ID, None, DOT, window, cx);
        let name = t!("category.renewable");
        let row = self.category_row(ID, image, name, None, hidden, cx);
        row.on_click(Self::act(cx, |t| {
            t.change_view(|view| view.show_renewables ^= true);
        }))
    }

    /// A row that hides and brings back on click.
    fn category_row(
        &self,
        id: impl Into<ElementId>,
        image: AnyElement,
        name: SharedString,
        count: Option<String>,
        hidden: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let muted = cx.theme().muted_foreground;
        ui::row(id, cx)
            .role(Role::Button)
            .aria_toggled(match hidden {
                true => accesskit::Toggled::False,
                false => accesskit::Toggled::True,
            })
            .child(div().when(hidden, |dot| dot.opacity(0.35)).child(image))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(hidden, |name| name.text_color(muted))
                    .child(name),
            )
            .children(count.map(|count| small(count, cx)))
    }

    fn categories(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let tracker = self.tracker.read(cx);
        let hidden = &tracker.view().hidden_categories;
        let all = &tracker.categories;
        // Own markers first: they're yours in any playthrough and not part of progress.
        let own = all.groups.iter().filter(|g| *g == CUSTOM_CATEGORY);
        let game = all.groups.iter().filter(|g| *g != CUSTOM_CATEGORY);
        let mut groups = vec![];
        for group in own.chain(game) {
            let rows: Vec<_> = all
                .all
                .iter()
                .enumerate()
                .filter(|(_, c)| c.group == *group)
                .filter_map(|(i, c)| {
                    let count = tracker.totals.categories.get(&c.id).copied();
                    let count = count.or((c.id == CUSTOM_CATEGORY).then(Count::default))?;
                    Some((i, c.id.clone(), count, hidden.contains(&c.id)))
                })
                .collect();
            if !rows.is_empty() {
                groups.push((group.clone(), rows));
            }
        }

        let mut list = vec![];
        for (g, (group, rows)) in groups.into_iter().enumerate() {
            let own = group == CUSTOM_CATEGORY;
            let any_shown = rows.iter().any(|(.., hidden)| !hidden);
            let ids: Vec<String> = rows.iter().map(|(_, id, ..)| id.clone()).collect();
            // The group of own markers has one category and needs no header.
            if !own {
                let toggle = if any_shown {
                    t!("filter.group_hide")
                } else {
                    t!("filter.group_show")
                };
                let toggle = link(("group", g), toggle, cx)
                    .mr(px(-6.))
                    .on_click(Self::act(cx, move |t| {
                        t.change_view(|view| {
                            for id in &ids {
                                if any_shown {
                                    view.hidden_categories.insert(id.clone());
                                } else {
                                    view.hidden_categories.remove(id);
                                }
                            }
                        });
                    }));
                let title = t!(format!("group.{group}"));
                let toggle = toggle.into_any_element();
                list.push(self.fold(&group, title, Some(toggle), cx));
                if !self.is_open(&group) {
                    continue;
                }
            }
            let rows = rows.into_iter().map(|(i, id, count, hidden)| {
                let count = match id.as_str() {
                    // People aren't "found": just how many there are.
                    "merchant" | "character" => count.total.to_string(),
                    _ => format!("{}/{}", count.found, count.total),
                };
                let name = t!(format!("category.{id}"));
                let image = self.dot(&id, None, DOT, window, cx);
                let row = self
                    .category_row(("category", i), image, name, Some(count), hidden, cx)
                    // Otherwise there's no way to learn about the right button.
                    .when(own, |row| {
                        row.tooltip(|window, cx| Tooltip::new(t!("map.hint")).build(window, cx))
                    });
                row.on_click(Self::act(cx, move |t| {
                    t.change_view(|view| {
                        if !view.hidden_categories.remove(&id) {
                            view.hidden_categories.insert(id.clone());
                        }
                    });
                }))
            });
            list.push(div().children(rows.collect::<Vec<_>>()));
            // Not part of any group either, so it stands with them.
            if own {
                list.push(div().child(self.renewables(window, cx)));
            }
        }
        list
    }

    fn missed(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        const KEY: &str = "missed";
        let tracker = self.tracker.read(cx);
        let missed = tracker.missed();
        if missed.is_empty() {
            return None;
        }
        let title = t!("missed.title", count = missed.len());
        // shortcut: the whole list at once; hundreds of
        // rows are fine, thousands need lazy scrolling.
        let open = missed.into_iter().filter(|_| self.is_open(KEY));
        let rows: Vec<_> = open
            .map(|i| {
                let picture = near_picture(tracker, i, f64::MAX);
                let image = self.dot(tracker.icon_category(i), picture, DOT, window, cx);
                (i, tracker.name(i), tracker.category_name(i), image)
            })
            .collect();
        let header = self.fold(KEY, title, None, cx);
        let rows = rows.into_iter().map(|(i, name, category, image)| {
            self.list_row((KEY, i), false, false, image, cx)
                .child(two_lines(name, category, cx))
                .on_click(Self::act(cx, move |t| t.travel_to(i)))
        });
        Some(div().child(header).children(rows.collect::<Vec<_>>()))
    }

    fn regions(&self, cx: &mut Context<Self>) -> Div {
        const KEY: &str = "regions";
        let tracker = self.tracker.read(cx);
        let regions: Vec<_> = tracker
            .regions()
            .map(|r| {
                let layer = match r.layer {
                    Layer::Surface => t!("map.surface"),
                    Layer::Underground => t!("map.underground"),
                    Layer::Dlc => t!("map.dlc"),
                };
                (r.clone(), tracker.region_name(&r.name), layer)
            })
            .collect();
        let open = regions.iter().filter(|(r, ..)| r.open).count();
        let title = t!("region.title", open = open, total = regions.len());
        let header = div().child(self.fold(KEY, title, None, cx));
        if !self.is_open(KEY) {
            return header;
        }
        let rows = regions
            .into_iter()
            .enumerate()
            .map(|(i, (region, name, layer))| {
                let known = region.open;
                let name = if known {
                    name
                } else {
                    t!("region.unknown_numbered", number = i + 1)
                };
                let row = div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .min_h(px(31.))
                    .py(px(2.))
                    .child(two_lines(name, layer, cx));
                if known && !region.manual {
                    return row.child(small(t!("region.found"), cx));
                }
                let label = if known {
                    t!("region.close")
                } else {
                    t!("region.open")
                };
                let toggle: Button = link(("region", i), label, cx).mr(px(-6.));
                row.child(
                    toggle.on_click(Self::act(cx, move |t| t.open_region(&region.name, !known))),
                )
            });
        let rows: Vec<_> = rows.collect();
        header
            .child(small(t!("region.unknown_hint"), cx).mb(px(4.)))
            .children(rows)
    }
}
