//! The "Settings" section: language, theme, map, save, profile, game data.

use gpui_kit::component::{ActiveTheme, ThemeMode, select::Select};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::LeftPanel;
use crate::{
    i18n::t,
    tracker::Tracker,
    ui::{self, seg, seg_button, small},
    workspace::PrepareMap,
};

/// Name, label, is it on, what toggles it.
type Toggle = (&'static str, SharedString, bool, fn(&mut Tracker, bool));

/// A row with a label on the left.
fn line(label: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(38.))
        .child(div().flex_1().min_w_0().child(label))
}

pub(super) fn block(title: SharedString, cx: &App) -> Div {
    let title = div()
        .mb(px(4.))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title);
    div()
        .mt(px(14.))
        .pt(px(12.))
        .border_t_1()
        .border_color(cx.theme().border)
        .child(title)
}

impl LeftPanel {
    pub(super) fn settings_section(&self, cx: &mut Context<Self>) -> Div {
        let light = !cx.theme().is_dark();
        let theme = |id, label, mode: ThemeMode, on, cx: &mut Context<Self>| {
            seg_button(id, label, on, cx).on_click(cx.listener(move |this, _, _, cx| {
                ui::set_theme(mode, cx);
                let name = if mode.is_dark() { "dark" } else { "light" };
                this.change(cx, |tracker| tracker.set_setting("theme", name));
                cx.refresh_windows();
            }))
        };
        let themes = seg(cx)
            .child(theme("dark", t!("set.dark"), ThemeMode::Dark, !light, cx))
            .child(theme("light", t!("set.light"), ThemeMode::Light, light, cx));
        // The list stretches to fill its space, the wrapper sets its width.
        let language = div()
            .w(px(150.))
            .flex_none()
            .child(Select::new(&self.language));
        let on = self.tracker.read(cx).updates == Some(true);
        let updates = ui::switch("updates", t!("set.updates"), on, cx)
            .on_click(Self::act(cx, move |tracker| tracker.set_updates(!on)));
        div()
            .child(line(t!("set.lang")).child(language))
            .children(ui::translation_notice(cx))
            .child(line(t!("set.theme")).child(themes))
            .child(line(t!("set.updates")).child(updates))
            .child(small(t!("updates.hint"), cx))
            .child(self.map_block(cx))
            .child(self.profile_block(cx))
            .child(self.data_block(cx))
    }

    fn map_block(&self, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let view = tracker.view();
        let rows: [Toggle; 3] = [
            (
                "spoilers",
                t!("filter.show_spoilers"),
                view.show_spoilers,
                |t, on| t.change_view(|view| view.show_spoilers = on),
            ),
            (
                "inertia",
                t!("map.inertia"),
                tracker.screen.inertia,
                Tracker::set_inertia,
            ),
            (
                "readout",
                t!("set.readout"),
                tracker.screen.readout,
                Tracker::set_readout,
            ),
        ];
        let rows = rows.map(|(id, label, on, set)| {
            let switch = ui::switch(id, label.clone(), on, cx)
                .on_click(Self::act(cx, move |tracker| set(tracker, !on)));
            line(label).child(switch)
        });
        block(t!("set.map"), cx).children(rows)
    }

    fn data_block(&self, cx: &mut Context<Self>) -> Div {
        let title = match &self.game_version {
            Some(version) => format!("{} {version}", t!("set.data")).into(),
            None => t!("set.data"),
        };
        let prepare = ui::button("prepare-map")
            .label(t!("set.prepare"))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(PrepareMap), cx));
        block(title, cx)
            .child(small(t!("set.prepare_hint"), cx))
            .child(div().flex().mt(px(8.)).child(prepare))
    }

    pub(super) fn set_language(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        ui::apply_language(code, cx);
        self.change(cx, |tracker| tracker.change_language(code));
        self.search.update(cx, |input, cx| {
            input.set_placeholder(super::search_hint(), window, cx);
        });
        cx.refresh_windows();
    }
}
