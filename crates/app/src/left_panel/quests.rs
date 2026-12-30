//! The "Quests" section: the list, and the open quest's steps right under its row.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_core::{Outcome, Progress};

use super::{LeftPanel, two_lines};
use crate::{
    i18n::t,
    right_panel::state_name,
    tracker::StepRow,
    ui::{self, link, small},
};

const PAST: &str = "quest-past";

impl LeftPanel {
    pub(super) fn quests_section(&self, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let hidden = tracker.quests_hidden();
        let open = tracker.open_quest();
        let mut groups: [Vec<_>; 4] = Default::default();
        for q in tracker.quests() {
            let outcome = tracker.quest_outcome(q);
            let (group, about) = match outcome {
                Outcome::Paused => (0, Some(t!("quest.paused"))),
                Outcome::Running => (0, tracker.next_step(q)),
                Outcome::NotStarted => (1, None),
                Outcome::Finished => (2, None),
                Outcome::Broken => (3, None),
            };
            groups[group].push((q, tracker.quest_name(q), about));
        }
        let mut section = div();
        for (n, quests) in groups.into_iter().enumerate() {
            // Current ones are always shown, the rest collapse into a row each.
            if n > 0 && !quests.is_empty() {
                let count = quests.len();
                let (key, title) = match n {
                    1 => ("quests-new", t!("quest.group_not_started", count = count)),
                    2 => ("quests-done", t!("quest.group_finished", count = count)),
                    _ => ("quests-lost", t!("quest.group_broken", count = count)),
                };
                section = section.child(self.fold(key, title, None, cx));
                // The open quest shows even in a collapsed
                // group: it may have been opened from a card.
                let inside = quests.iter().any(|(q, ..)| open == Some(*q));
                if !self.is_open(key) && !inside {
                    continue;
                }
            }
            for (q, name, about) in quests {
                let on = open == Some(q);
                let text = match about.filter(|_| !on) {
                    Some(about) => two_lines(name, about, cx),
                    None => div().flex_1().min_w_0().child(name),
                };
                let selected = cx.theme().accent;
                let row = ui::row(("quest", q), cx)
                    .role(Role::Button)
                    .aria_expanded(on)
                    .when(on, |row| {
                        row.bg(selected)
                            .anchor_scroll(Some(self.quest_anchor.clone()))
                    })
                    .child(text)
                    .on_click(Self::act(cx, move |t| t.toggle_quest(q)));
                section = section.child(row);
                if on {
                    section = section.child(self.quest(q, cx));
                }
            }
        }
        section.when(hidden > 0, |section| {
            section.child(small(t!("quest.hidden", count = hidden), cx).mt(px(8.)))
        })
    }

    fn quest(&self, q: usize, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let state = tracker.quest_person(q).and_then(|p| tracker.state(p));
        let steps = tracker.quest_steps(q);
        let more = tracker.unnamed_step(q);
        // First what to do now and next; completed steps are collapsed, except the selected one.
        let missed = |s: &&StepRow| matches!(s.progress, Progress::Lost(_) | Progress::Closed);
        let missed = steps.iter().filter(missed).count();
        let done = steps.iter().filter(|s| s.progress == Progress::Done);
        let past = match (done.count(), missed) {
            (0, 0) => None,
            (done, 0) => Some(t!("quest.past", count = done)),
            (done, missed) => Some(t!("quest.past_missed", count = done, missed = missed)),
        };
        let selected = tracker.open_step().map(str::to_string);
        let past_open = self.is_open(PAST);
        let mut rows = [vec![], vec![]];
        let mut fork_said = false;
        for (n, step) in steps.into_iter().enumerate() {
            let ahead = step.progress.open() || step.progress == Progress::Later;
            if ahead || past_open || selected.as_ref() == Some(&step.id) {
                let fork = step.progress.open() && step.fork && !fork_said;
                fork_said |= fork;
                let row = self.step(q, n, step, cx);
                let head = fork.then(|| div().mt(px(8.)).child(t!("quest.fork")));
                rows[usize::from(!ahead)].push(div().children(head).child(row));
            }
        }
        let [ahead, done] = rows;
        let past = past.map(|label| {
            link("quest-past", label, cx)
                .ml(px(-6.))
                .toggled(past_open)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_fold(PAST, cx)))
        });
        let more = more.map(|id| {
            link("quest-more", t!("quest.reveal_next"), cx)
                .ml(px(-6.))
                .on_click(Self::act(cx, move |t| t.reveal_step(&id)))
        });
        div()
            .mt(px(2.))
            .mb(px(10.))
            .mx(px(-8.))
            .px(px(8.))
            .pt(px(4.))
            .pb(px(10.))
            .rounded(px(6.))
            .bg(cx.theme().secondary)
            // An unknown state isn't written out.
            .children(state.map(|state| small(state_name(state), cx)))
            .child(div().flex().children(past))
            .children(done)
            .children(ahead)
            .child(div().flex().children(more))
    }

    /// A jump link inside a step.
    fn jump(
        id: (&'static str, usize),
        j: usize,
        text: SharedString,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Link)
            .cursor_pointer()
            .text_size(px(12.))
            .child(ui::go(text, cx))
            .on_click(Self::act(cx, move |t| t.travel_to(j)))
    }

    fn step(&self, q: usize, n: usize, step: StepRow, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let trouble = tracker.step_trouble(&step.progress);
        let peace = tracker.peace(&step.progress);
        let selected = tracker.open_step() == Some(&step.id);
        // No line can be drawn to another layer, hence the links too.
        let next = if selected && step.progress == Progress::Done {
            tracker.after(q, &step.id)
        } else {
            vec![]
        };
        let next: Vec<_> = next.into_iter().map(|j| (j, tracker.name(j))).collect();
        let theme = cx.theme();
        let (danger, background) = (theme.danger, theme.background);
        let (muted, border, text_color) = (theme.muted_foreground, theme.border, theme.foreground);
        let open = step.progress.open();
        let row = div().flex().flex_col().gap(px(3.)).py(px(9.));
        let row = if open && step.fork {
            row.mt(px(6.))
                .pl(px(10.))
                .border_l_2()
                .border_color(text_color)
        } else {
            row.border_t_1().border_color(border)
        };
        let StepRow { id, choice, .. } = step;
        let Some(text) = step.text else {
            let reveal = link(("step-reveal", n), t!("quest.reveal"), cx)
                .ml(px(-6.))
                .on_click(Self::act(cx, move |t| t.reveal_step(&id)));
            return row
                .child(small(t!("quest.closed_area"), cx))
                .child(div().flex().child(reveal));
        };
        let done = step.progress == Progress::Done;
        let head = div()
            .id(("step", n))
            .role(Role::Link)
            .cursor_pointer()
            .flex()
            .gap(px(5.))
            .when(!open, |head| head.text_color(muted))
            .when(selected, |head| head.font_weight(FontWeight::SEMIBOLD))
            .child(format!("{}.", step.number))
            .when(done, |head| {
                head.child(ui::glyph(IconName::Check).mt(px(2.)))
            })
            .child(div().flex_1().min_w_0().child(ui::go(text, cx)))
            .on_click(Self::act(cx, move |t| t.show_step(q, &id)));
        let reset = step.manual.then(|| {
            let choice = choice.clone();
            link(("step-reset", n), t!("marker.reset"), cx)
                .on_click(Self::act(cx, move |t| t.choose(&choice, None)))
        });
        let mark = move |label, value: u8, button: fn(Button) -> Button, cx: &mut Context<Self>| {
            let choice = choice.clone();
            button(Button::new(("step-mark", n)))
                .label(label)
                .h(px(27.))
                .px(px(9.))
                .text_size(px(13.))
                .on_click(Self::act(cx, move |t| t.mark_step(&choice, value)))
        };
        let mark = if open {
            Some(mark(t!("quest.mark"), 1, |b| b, cx).bg(background))
        } else if done && !step.manual {
            Some(mark(t!("quest.unmark"), 0, |b| b.ghost(), cx).ml(px(-9.)))
        } else if selected && !done {
            Some(mark(t!("quest.mark"), 1, |b| b.ghost(), cx).ml(px(-9.)))
        } else {
            None
        };
        let hint = (open || step.progress == Progress::Later) && !step.hint.is_empty();
        let optional = open && step.optional && !step.fork;
        let place = step.region.into_iter();
        let place: Vec<_> = place
            .chain(optional.then(|| t!("quest.optional")))
            .collect();
        row.child(head)
            .when(!place.is_empty(), |row| {
                row.child(small(place.join(" · "), cx))
            })
            .children(trouble.map(|text| div().text_color(danger).child(text)))
            .when_some(peace, |row, church| {
                let text = t!("quest.forgive");
                row.child(match church {
                    Some(j) => Self::jump(("peace", n), j, text, cx).into_any_element(),
                    None => div().child(text).into_any_element(),
                })
            })
            .children(step.until.map(ui::until))
            .when(hint, |row| row.child(step.hint))
            .children(
                step.from
                    .map(|(j, text)| Self::jump(("step-from", n), j, text, cx)),
            )
            .children(next.into_iter().map(|(j, name)| {
                let text = t!("quest.next", step = name);
                Self::jump(("step-next", j), j, text, cx)
            }))
            .when(mark.is_some() || reset.is_some(), |row| {
                let buttons = div().flex().items_center().gap(px(6.)).mt(px(3.));
                row.child(buttons.children(mark).children(reset))
            })
    }
}
