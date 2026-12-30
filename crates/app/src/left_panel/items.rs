//! The "Items" section: legendary items by list.

use gpui_kit::assets::IconName;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{LeftPanel, two_lines};
use crate::{
    i18n::t,
    ui::{self, small},
};

const PICTURE: f32 = 34.;

impl LeftPanel {
    pub(super) fn items_section(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut section = div();
        for list in self.tracker.read(cx).legendary() {
            let got = list.rows.iter().filter(|row| row.got).count();
            let count = small(format!("{got}/{}", list.total), cx).into_any_element();
            let title = t!(format!("legendary.{}", list.key));
            section = section.child(self.fold(list.key, title, Some(count), cx));
            if !self.is_open(list.key) {
                continue;
            }
            for (n, row) in list.rows.into_iter().enumerate() {
                let (i, item) = (row.marker, row.item);
                let tracker = self.tracker.read(cx);
                let marker = tracker.marker(i);
                let place = if marker.place.is_some() {
                    t!("shop.sold_by", name = tracker.name(i))
                } else {
                    let region = marker.region.as_deref();
                    region.map_or_else(SharedString::default, |r| tracker.region_name(r))
                };
                let picture = tracker.legend_picture(&row);
                let category = tracker.icon_category(i);
                let image = self.dot(category, picture, PICTURE, window, cx);
                let chosen = tracker.active_marker() == Some(i) && tracker.found_item == item;
                let line = self
                    .list_row((list.key, n), chosen, row.got, image, cx)
                    .child(two_lines(row.name, place, cx))
                    .when(row.got, |line| {
                        line.child(ui::glyph(IconName::Check))
                            .aria_label(t!("legendary.got"))
                    })
                    .on_click(Self::act(cx, move |t| {
                        t.travel_to(i);
                        t.found_item = item;
                    }));
                section = section.child(line);
            }
            if list.hidden > 0 {
                section = section.child(small(t!("quest.hidden", count = list.hidden), cx));
            }
        }
        section
    }
}
