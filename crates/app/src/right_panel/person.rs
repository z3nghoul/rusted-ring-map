//! Character card: state, shop, other places. Also "sold by" for item cards.

use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_core::{Bought, Goods, Names, State, Visibility, localized};

use super::{ITEM, RightPanel, column};
use crate::{
    i18n::{self, t},
    tracker::Sale,
    ui::{self, caption, small},
};

pub fn state_name(state: State) -> SharedString {
    match state {
        State::Alive => t!("person.alive"),
        State::Dead => t!("person.dead"),
        State::Hostile => t!("person.hostile"),
    }
}

impl RightPanel {
    /// A link row to a marker.
    pub(super) fn jump(
        id: (&'static str, usize),
        j: usize,
        text: SharedString,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        ui::row(id, cx)
            .child(div().flex_1().min_w_0().child(ui::go(text, cx)))
            .on_click(Self::act(cx, move |t| t.travel_to(j)))
    }

    /// Picture, name, price with stock left and the "bought" button.
    fn goods_row(
        &self,
        n: usize,
        goods: &Goods,
        lost: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tracker = self.tracker.read(cx);
        let name = localized(&goods.item.name, &i18n::current());
        let name = match goods.item.count {
            0 | 1 => name.to_string(),
            count => format!("{name} ×{count}"),
        };
        let name = if let Some(ash) = &goods.ash {
            format!("{name} + {}", localized(&ash.name, &i18n::current()))
        } else {
            name
        };
        let pixels = (ITEM * window.scale_factor()).round() as u32;
        let picture = goods.item.picture.as_deref();
        let image = picture.and_then(|p| self.icons.bare(p, pixels));
        let terms = tracker.terms(goods, lost);
        let all = tracker.bought(goods) == Some(Bought::All);
        let manual = tracker.bought_by_hand(goods);
        let muted = cx.theme().muted_foreground;
        let reset = goods.choice().filter(|_| manual).map(|key| {
            ui::link(("goods-reset", n), t!("marker.reset"), cx)
                .ml(px(-6.))
                .on_click(Self::act(cx, move |t| t.choose(&key, None)))
        });
        let mark = goods.choice().map(|key| {
            let icon = if all {
                IconName::SquareCheck
            } else {
                IconName::Square
            };
            Button::new(("goods", n))
                .ghost()
                .icon(ui::glyph(icon).text_color(muted))
                .size(px(28.))
                .toggled(all)
                .tooltip(t!("shop.mark"))
                .on_click(Self::act(cx, move |t| {
                    t.choose(&key, Some(u8::from(!all)));
                }))
        });
        let image = image.map(|image| {
            let image = img(image).size(px(ITEM)).flex_none();
            image.when(all, |image| image.opacity(0.5))
        });
        div()
            .flex()
            .items_center()
            .gap(px(9.))
            .py(px(2.))
            .when(all, |row| row.text_color(muted))
            .children(image)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(name)
                    .child(small(terms, cx))
                    .children(reset.map(|reset| div().flex().child(reset))),
            )
            .children(mark)
    }

    /// Everything a character marker has; `None` for an ordinary marker.
    pub(super) fn person(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let tracker = self.tracker.read(cx);
        let person = tracker.person(i)?.clone();
        if tracker.visibility(i) != Visibility::Full {
            return None;
        }
        let state = tracker.state(&person);
        let away = state != Some(State::Dead) && tracker.nowhere(&person.id);
        let others: Vec<(usize, SharedString)> = tracker
            .places(&person.id)
            .into_iter()
            .filter(|&j| j != i)
            .map(|j| {
                let marker = tracker.marker(j);
                let region = marker.region.as_deref().map(|r| tracker.region_name(r));
                let region = region.unwrap_or_else(|| tracker.name(j));
                let text = if tracker.is_away(j) {
                    region
                } else {
                    t!("person.here", place = region)
                };
                (j, text)
            })
            .collect();
        let lost = tracker.lost(&person);
        let given = tracker.bell_given(&person);
        let sphere = tracker.bell_place(&person);
        let twins = tracker.twins();
        let shelves: Vec<_> = tracker
            .shelves(&person)
            .into_iter()
            .map(|(owner, goods)| (owner.map(|j| tracker.name(j)), goods))
            .collect();

        let mut card = column().when(away, |card| {
            card.child(small(t!("person.nowhere"), cx).mt(px(6.)))
        });

        // Where a gone merchant's goods are.
        if lost && !person.shop.is_empty() {
            card = match (given, twins, sphere) {
                _ if person.bell.is_none() => {
                    card.child(div().mt(px(10.)).child(t!("shop.gone_for_good")))
                }
                (true, Some(j), _) => {
                    card.child(Self::jump(("twins", 0), j, t!("shop.at_twins"), cx))
                }
                (false, _, Some(j)) => {
                    card.child(Self::jump(("sphere", 0), j, t!("shop.in_sphere"), cx))
                }
                _ => card.child(div().mt(px(10.)).child(t!("shop.sphere_somewhere"))),
            };
        }

        let mut n = 0;
        for (owner, goods) in shelves {
            if goods.is_empty() {
                continue;
            }
            card = card.child(caption(owner.unwrap_or_else(|| t!("shop.title")), cx));
            let tracker = self.tracker.read(cx);
            let (goods, secret): (Vec<_>, Vec<_>) =
                goods.into_iter().partition(|g| tracker.is_known(g));
            let mut hidden: BTreeMap<String, usize> = BTreeMap::new();
            for g in secret {
                *hidden.entry(g.category).or_default() += 1;
            }
            for g in goods {
                let gone = lost && person.bell.is_none();
                card = card.child(self.goods_row(n, &g, gone, window, cx));
                n += 1;
            }
            card = card.children(hidden.into_iter().map(|(category, count)| {
                let category = t!(format!("category.{category}"));
                small(t!("shop.hidden", category = category, count = count), cx).mt(px(4.))
            }));
        }
        if !others.is_empty() {
            card = card.child(caption(t!("person.places"), cx));
            for (j, text) in others {
                card = card.child(Self::jump(("place", j), j, text, cx));
            }
        }
        Some(card)
    }

    /// "Sold by ..." for the marker's items.
    pub(super) fn sellers(&self, items: &[Names], cx: &mut Context<Self>) -> Option<Div> {
        let tracker = self.tracker.read(cx);
        let language = i18n::current();
        let rows: Vec<(usize, SharedString, SharedString)> = items
            .iter()
            .flat_map(|item| tracker.sellers(item))
            .map(
                |Sale {
                     marker,
                     goods,
                     lost,
                 }| {
                    let item = localized(&goods.item.name, &language);
                    let seller = t!("shop.sold_by", name = tracker.name(marker));
                    let terms = format!("{item}: {}", tracker.terms(&goods, lost));
                    (marker, seller, terms.into())
                },
            )
            .collect();
        if rows.is_empty() {
            return None;
        }
        let rows: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(n, (j, seller, terms))| {
                let text = div().flex_1().min_w_0();
                ui::row(("seller", n), cx)
                    .child(text.child(ui::go(seller, cx)).child(small(terms, cx)))
                    .on_click(Self::act(cx, move |t| t.travel_to(j)))
            })
            .collect();
        Some(column().mt(px(10.)).children(rows))
    }
}
