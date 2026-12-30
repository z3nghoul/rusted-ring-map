//! The program's look: colors of both themes, missing icons and small shared elements.

use std::{borrow::Cow, time::Duration};

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IndexPath, Selectable as _, Theme, ThemeMode,
    button::{Button, ButtonVariants as _},
    select::{SelectEvent, SelectState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n;

/// Section rail on the left.
pub const RAIL: f32 = 74.;
/// Section panel.
pub const PANEL: f32 = 270.;
/// Card on the right.
pub const CARD: f32 = 340.;
/// Our own window title bar.
pub const TITLE: f32 = 26.;
/// Gap between floating things and the map edges.
pub const GAP: f32 = 12.;
/// Top of the card: under the layer buttons.
pub const CARD_TOP: f32 = 58.;

/// bg, raised, hover, line, text, muted, danger, field. Primary button: text color as background.
type Palette = [u32; 8];
const DARK: Palette = [
    0x16171a, 0x202226, 0x2a2d32, 0x33363c, 0xeceae4, 0xa09d95, 0xff7d6e, 0x101114,
];
const LIGHT: Palette = [
    0xf7f6f3, 0xecebe6, 0xe1dfd8, 0xcfccc3, 0x1d1e20, 0x64625b, 0xb3261e, 0xffffff,
];

fn palette(mode: ThemeMode) -> [Hsla; 8] {
    let colors = if mode.is_dark() { DARK } else { LIGHT };
    colors.map(|color| rgb(color).into())
}

pub fn translation_notice(cx: &App) -> Option<Div> {
    (!matches!(i18n::current().as_str(), "ru" | "en")).then(|| {
        small(
            format!(
                "AI translation. Corrections welcome!\n{}",
                i18n::t!("language.ai")
            ),
            cx,
        )
    })
}

fn font_family() -> &'static str {
    if cfg!(target_os = "macos") {
        // The system font finds the letters of every language by itself.
        return ".SystemUIFont";
    }
    match i18n::current().as_str() {
        "zh-CN" => "Microsoft YaHei UI",
        "zh-TW" => "Microsoft JhengHei UI",
        "ja" => "Yu Gothic UI",
        "ko" => "Malgun Gothic",
        "th" => "Leelawadee UI",
        _ => "Segoe UI",
    }
}

pub fn apply_language(code: &str, cx: &mut App) {
    i18n::set_language(code);
    Theme::update(cx, |theme| theme.font_family = font_family().into());
}

pub fn set_theme(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    let [bg, raised, hover, line, text, muted, danger, _] = palette(mode);
    Theme::update(cx, |theme| {
        theme.font_family = font_family().into();
        theme.font_size = px(14.);
        theme.radius = px(6.);
        theme.radius_lg = px(10.);
        theme.shadow = false;
        // A focused field already shows by its light border, a second ring is noise.
        theme.focus_ring = false;
        let c = &mut theme.colors;
        (c.background, c.foreground) = (bg, text);
        (c.popover, c.popover_foreground) = (bg, text);
        (c.border, c.input, c.window_border) = (line, line, line);
        (c.muted, c.muted_foreground) = (raised, muted);
        (c.accent, c.accent_foreground) = (hover, text);
        (c.ring, c.caret) = (text, text);
        c.selection = text.opacity(0.25);
        (c.primary, c.primary_foreground) = (text, bg);
        (c.primary_hover, c.primary_active) = (text.opacity(0.9), text.opacity(0.8));
        (c.button_primary, c.button_primary_foreground) = (text, bg);
        c.button_primary_hover = text.opacity(0.9);
        c.button_primary_active = text.opacity(0.8);
        (c.secondary, c.secondary_foreground) = (raised, text);
        (c.secondary_hover, c.secondary_active) = (hover, hover);
        (c.button, c.button_foreground) = (raised, text);
        (c.button_hover, c.button_active) = (hover, hover);
        (c.button_secondary, c.button_secondary_foreground) = (raised, text);
        (c.button_secondary_hover, c.button_secondary_active) = (hover, hover);
        (c.danger, c.danger_foreground) = (danger, bg);
        (c.link, c.link_hover, c.link_active) = (text, text, text);
        (c.list, c.list_hover, c.list_active) = (bg, raised, hover);
        c.list_active_border = line;
        (c.switch, c.switch_thumb) = (hover, muted);
        c.scrollbar = transparent_black();
        (c.scrollbar_thumb, c.scrollbar_thumb_hover) = (line, muted);
        (c.title_bar, c.title_bar_border) = (bg, line);
        c.overlay = black().opacity(0.6);
        c.progress_bar = text;
    });
}

/// Input field background.
pub fn field(cx: &App) -> Hsla {
    palette(cx.theme().mode)[7]
}

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [Pencil, ScrollText, Sword, SlidersHorizontal, SquareCheck]
);

/// The program icon among embedded images.
pub const APP_ICON: &str = "app-icon.svg";

/// The standard icon set plus the ones missing from it.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == APP_ICON {
            let icon = include_bytes!("../../../assets/icon.svg");
            return Ok(Some(Cow::Borrowed(icon)));
        }
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = ExtraIcons.list(path)?;
        all.extend(gpui_kit::assets::Assets.list(path)?);
        all.sort();
        all.dedup();
        Ok(all)
    }
}

pub fn glyph(name: gpui_kit::assets::IconName) -> Icon {
    Icon::new(name).size(px(16.))
}

/// The missable dot.
pub const MISSABLE: u32 = 0xff3b30;

/// Ordinary button.
pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).h(px(33.)).px(px(12.)).text_size(px(14.))
}

/// Small dimmed link.
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Button {
    Button::new(id)
        .ghost()
        .label(label)
        .h(px(23.))
        .px(px(6.))
        .rounded(px(5.))
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
}

/// Small outlined button; filled when on.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Button {
    chip_box(id, on, cx).label(label)
}

/// The same without a label: the caller puts in the content.
pub fn chip_box(id: impl Into<ElementId>, on: bool, cx: &App) -> Button {
    let line = cx.theme().border;
    Button::new(id)
        .when(on, |chip| chip.primary())
        .when(!on, |chip| chip.ghost().border_color(line))
        .border_1()
        .h(px(27.))
        .px(px(7.))
        .text_size(px(13.))
        .toggled(on)
}

pub fn disabled(button: Button, off: bool, cx: &App) -> Button {
    let muted = cx.theme().muted_foreground;
    button
        .disabled(off)
        .when(off, |button| button.text_color(muted).opacity(0.6))
}

/// Secondary text.
pub fn small(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Frame for a row of buttons with one pressed.
pub fn seg(cx: &App) -> Div {
    div()
        .flex()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(8.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
}

pub fn seg_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    Button::new(id)
        .ghost()
        .label(label)
        .toggled(on)
        .selected(on)
        .h(px(28.))
        .px(px(11.))
        .rounded(px(5.))
        .text_size(px(14.))
        .when(!on, |button| button.text_color(muted))
}

/// A floating plate over the map.
pub fn float(cx: &App) -> Div {
    div()
        .occlude()
        .rounded(px(8.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
}

/// Toggle switch. Our own: the stock one has a knob of one color in both states, and it blends in.
pub fn switch(id: &'static str, label: SharedString, on: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (track, line, thumb) = if on {
        (theme.primary, theme.primary, theme.primary_foreground)
    } else {
        let muted = theme.muted_foreground;
        (theme.accent, muted, muted)
    };
    let thumb = div().size(px(14.)).rounded_full().bg(thumb);
    let slide = Animation::new(Duration::from_millis(120));
    // The animation id depends on the state, so it replays on every toggle.
    let thumb = thumb.with_animation((id, usize::from(on)), slide, move |thumb, t| {
        thumb.ml(px(14.0 * if on { t } else { 1.0 - t }))
    });
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(label)
        .aria_toggled(if on {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        })
        .flex()
        .flex_none()
        .items_center()
        .w(px(34.))
        .h(px(20.))
        .px(px(2.))
        .rounded_full()
        .border_1()
        .border_color(line)
        .bg(track)
        .cursor_pointer()
        .child(thumb)
}

/// List row: sticks out into the margins so the highlight is wider than the text.
pub fn row(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let raised = cx.theme().secondary;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(9.))
        .min_h(px(31.))
        .mx(px(-8.))
        .px(px(8.))
        .py(px(2.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(move |row| row.bg(raised))
}

/// Small heading of a card section.
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    small(text, cx).mt(px(14.)).mb(px(4.))
}

/// Underlined text that jumps to the map.
pub fn go(text: impl Into<SharedString>, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    div()
        .underline()
        .text_decoration_1()
        .text_decoration_color(muted)
        .child(text.into())
}

/// Dashed border along an element's edge. The stock one has no dash length setting.
pub fn dashed(color: Hsla) -> impl IntoElement {
    const RADIUS: Pixels = px(6.);
    let paint = move |bounds: Bounds<Pixels>, _, window: &mut Window, _: &mut App| {
        // A one-point line lands crisply on pixels only when it runs through their centres.
        let edge = bounds.inset(px(0.5));
        let (r, corner) = (RADIUS, point(RADIUS, RADIUS));
        let turn = |path: &mut PathBuilder, to| path.arc_to(corner, px(0.), false, true, to);
        let mut path = PathBuilder::stroke(px(1.)).dash_array(&[px(6.), px(5.)]);
        path.move_to(point(edge.left() + r, edge.top()));
        path.line_to(point(edge.right() - r, edge.top()));
        turn(&mut path, point(edge.right(), edge.top() + r));
        path.line_to(point(edge.right(), edge.bottom() - r));
        turn(&mut path, point(edge.right() - r, edge.bottom()));
        path.line_to(point(edge.left() + r, edge.bottom()));
        turn(&mut path, point(edge.left(), edge.bottom() - r));
        path.line_to(point(edge.left(), edge.top() + r));
        turn(&mut path, point(edge.left() + r, edge.top()));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    canvas(|_, _, _| (), paint).absolute().inset_0()
}

pub type LanguageList = SelectState<Vec<SharedString>>;

/// Language dropdown: languages are added as files, so their number is unknown.
/// `chosen` gets the picked code.
pub fn language_list<T: 'static>(
    chosen: impl Fn(&mut T, &str, &mut Window, &mut Context<T>) + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) -> (Entity<LanguageList>, Subscription) {
    let languages = i18n::languages();
    let current = i18n::current();
    let at = languages.iter().position(|(code, _)| *code == current);
    let names: Vec<SharedString> = languages.into_iter().map(|(_, name)| name).collect();
    let list = cx.new(|cx| SelectState::new(names, at.map(IndexPath::new), window, cx));
    let follow = move |this: &mut T,
                       _: &Entity<LanguageList>,
                       event: &SelectEvent<Vec<SharedString>>,
                       window: &mut Window,
                       cx: &mut Context<T>| {
        let SelectEvent::Confirm(Some(name)) = event else {
            return;
        };
        let mut languages = i18n::languages().into_iter();
        if let Some((code, _)) = languages.find(|(_, n)| n == name) {
            chosen(this, &code, window, cx);
        }
    };
    let subscription = cx.subscribe_in(&list, window, follow);
    (list, subscription)
}

/// A deadline with a red dot, as on a missable marker.
pub fn until(text: impl Into<SharedString>) -> Div {
    let mark = div().rounded_full().bg(rgb(MISSABLE));
    div()
        .flex()
        .gap(px(9.))
        .child(mark.size(px(8.)).mt(px(6.)).flex_none())
        .child(div().flex_1().min_w_0().child(text.into()))
}
