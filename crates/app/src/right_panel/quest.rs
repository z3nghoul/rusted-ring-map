//! The "quest" line in a marker card.

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{RightPanel, column};
use crate::{i18n::t, ui};

impl RightPanel {
    /// Which quests need the marker and where to go next.
    pub(super) fn quests_at(&self, i: usize, cx: &mut Context<Self>) -> Option<Div> {
        let tracker = self.tracker.read(cx);
        let rows: Vec<_> = tracker
            .quests_at(i)
            .into_iter()
            .map(|(q, step, next)| {
                let name = t!("quest.of", name = tracker.quest_name(q));
                let next: Vec<_> = next.into_iter().map(|j| (j, tracker.name(j))).collect();
                (q, name, step.unwrap_or_else(|| t!("quest.later")), next)
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let mut n = 0;
        let mut list = column().mt(px(12.));
        for (row, (q, name, step, next)) in rows.into_iter().enumerate() {
            let text = div().flex_1().min_w_0();
            list = list.child(
                ui::row(("quest-of", row), cx)
                    .child(text.child(ui::go(name, cx)).child(ui::small(step, cx)))
                    .on_click(Self::act(cx, move |t| t.show_quest(q))),
            );
            for (j, name) in next {
                let text = t!("quest.next", step = name);
                list = list.child(Self::jump(("quest-next", n), j, text, cx));
                n += 1;
            }
        }
        Some(list)
    }
}
