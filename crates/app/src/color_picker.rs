//! Color picker: saturation/value square, hue strip, channels and hex. Channel letters can be
//! dragged with the mouse; next to them is the color before editing, and clicking it restores that.

use gpui_kit::component::{
    ActiveTheme as _,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::{
    i18n::t,
    ui::{self, small},
};

const SQUARE: Size<Pixels> = size(px(220.), px(176.));
const HUE: f32 = 20.;
const CHANNELS: [&str; 3] = ["R", "G", "B"];

/// Hue, saturation and value from 0 to 1. These are stored instead of RGB: grey has no hue, and it
/// would be lost as soon as saturation was dragged to zero.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv([f32; 3]);

impl Hsv {
    fn from_rgb(color: u32) -> Self {
        let [_, r, g, b] = color.to_be_bytes();
        let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let range = max - min;
        let hue = if range == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / range).rem_euclid(6.0)
        } else if max == g {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        };
        let saturation = if max == 0.0 { 0.0 } else { range / max };
        Self([hue / 6.0, saturation, max])
    }

    fn rgb(self) -> u32 {
        let [h, s, v] = self.0;
        let channel = |shift: f32| {
            let k = (shift + h * 6.0).rem_euclid(6.0);
            let value = v - v * s * k.min(4.0 - k).clamp(0.0, 1.0);
            (value * 255.0).round() as u32
        };
        channel(5.0) << 16 | channel(3.0) << 8 | channel(1.0)
    }
}

/// `#4C8BF5`, `4c8bf5` or the short `#48f`.
fn parse_hex(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches('#');
    if !text.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(text, 16).ok()?;
    match text.len() {
        6 => Some(value),
        3 => Some(
            [8, 4, 0]
                .map(|at| (value >> at & 15) * 17)
                .iter()
                .fold(0, |all, v| all << 8 | v),
        ),
        _ => None,
    }
}

fn channel(color: u32, i: usize) -> u32 {
    color >> (16 - 8 * i) & 255
}

fn with_channel(color: u32, i: usize, value: u32) -> u32 {
    let at = 16 - 8 * i;
    color & !(255 << at) | value.min(255) << at
}

/// What the mouse is dragging.
#[derive(Clone, Copy, PartialEq)]
enum Drag {
    Square,
    Hue,
    /// Channel, mouse position and its value at the start.
    Channel(usize, Pixels, u32),
}

pub struct ColorPicker {
    hsv: Hsv,
    before: u32,
    drag: Option<Drag>,
    /// Where the square and the strip were drawn.
    square: Bounds<Pixels>,
    hue: Bounds<Pixels>,
    channels: [Entity<InputState>; 3],
    hex: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl ColorPicker {
    pub fn new(color: u32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |text: String, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(text))
        };
        let channels = [0, 1, 2].map(|i| field(channel(color, i).to_string(), cx));
        let hex = field(format!("#{color:06X}"), cx);
        let mut subscriptions = vec![];
        for (i, input) in channels.iter().enumerate() {
            let read = move |this: &Self, text: &str| {
                let value = text.trim().parse::<u32>().ok()?;
                Some(with_channel(this.color(), i, value))
            };
            subscriptions.push(Self::follow(input, read, window, cx));
        }
        let read = |_: &Self, text: &str| parse_hex(text);
        subscriptions.push(Self::follow(&hex, read, window, cx));
        Self {
            hsv: Hsv::from_rgb(color),
            before: color,
            drag: None,
            square: Bounds::default(),
            hue: Bounds::default(),
            channels,
            hex,
            _subscriptions: subscriptions,
        }
    }

    pub fn color(&self) -> u32 {
        self.hsv.rgb()
    }

    /// Typing in a field changes the color at once, unfinished
    /// input waits. After input the field text is normalized.
    fn follow(
        input: &Entity<InputState>,
        read: impl Fn(&Self, &str) -> Option<u32> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(input, window, move |this, input, event, window, cx| {
            let done = match event {
                InputEvent::Change => false,
                InputEvent::Blur | InputEvent::PressEnter { .. } => true,
                _ => return,
            };
            let color = read(this, &input.read(cx).value());
            if let Some(color) = color.filter(|&color| color != this.color()) {
                this.hsv = this.keep_hue(color);
            }
            let typing = (!done).then(|| input.entity_id());
            this.show(typing, window, cx);
        })
    }

    /// Grey and black have no defined hue, so the old one stays.
    fn keep_hue(&self, color: u32) -> Hsv {
        let (Hsv([hue, saturation, _]), Hsv(mut new)) = (self.hsv, Hsv::from_rgb(color));
        if new[2] == 0.0 {
            new[1] = saturation;
        }
        if new[1] == 0.0 || new[2] == 0.0 {
            new[0] = hue;
        }
        Hsv(new)
    }

    fn set(&mut self, color: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.hsv = self.keep_hue(color);
        self.show(None, window, cx);
    }

    /// Updates the fields except the one being typed in.
    fn show(&mut self, typing: Option<EntityId>, window: &mut Window, cx: &mut Context<Self>) {
        let color = self.color();
        let texts = [0, 1, 2].map(|i| channel(color, i).to_string());
        let fields = self.channels.iter().zip(texts);
        let fields = fields.chain([(&self.hex, format!("#{color:06X}"))]);
        for (input, text) in fields {
            if typing != Some(input.entity_id()) && *input.read(cx).value() != *text {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        cx.notify();
    }

    fn start(
        &mut self,
        drag: Drag,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag = Some(drag);
        self.pull(at, window, cx);
    }

    fn pull(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let part = |value: Pixels, from: Pixels, whole: Pixels| {
            (f32::from(value - from) / f32::from(whole).max(1.0)).clamp(0.0, 1.0)
        };
        let Hsv(hsv) = &mut self.hsv;
        match self.drag {
            None => return,
            Some(Drag::Square) => {
                let area = self.square;
                hsv[1] = part(at.x, area.left(), area.size.width);
                hsv[2] = 1.0 - part(at.y, area.top(), area.size.height);
            }
            Some(Drag::Hue) => {
                // The bottom of the strip is the same red as the top: stop short of one so the
                // handle doesn't jump
                // to the top.
                hsv[0] = part(at.y, self.hue.top(), self.hue.size.height).min(0.9999);
            }
            Some(Drag::Channel(i, from, value)) => {
                let moved = f32::from(at.x - from).round() as i32;
                let value = (value as i32 + moved).clamp(0, 255) as u32;
                self.hsv = self.keep_hue(with_channel(self.color(), i, value));
            }
        }
        self.show(None, window, cx);
    }

    /// Remembers where the element is and, while it's dragged, follows the mouse outside it too.
    fn track(cx: &Context<Self>, mine: fn(&mut Self, Bounds<Pixels>)) -> impl IntoElement {
        let this = cx.entity();
        let place = this.clone();
        canvas(
            move |bounds, _, cx| place.update(cx, |this, _| mine(this, bounds)),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() && this.read(cx).drag.is_some() {
                        this.update(cx, |this, cx| {
                            if event.dragging() {
                                this.pull(event.position, window, cx);
                            } else {
                                // The button was released outside the window.
                                this.drag = None;
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn square(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Hsv([hue, saturation, value]) = self.hsv;
        let pure = rgb(Hsv([hue, 1.0, 1.0]).rgb());
        let fade = |angle, from: Hsla, to: Hsla| {
            let stops = [linear_color_stop(from, 0.), linear_color_stop(to, 1.)];
            div()
                .absolute()
                .size_full()
                .bg(linear_gradient(angle, stops[0], stops[1]))
        };
        div()
            .id("square")
            .relative()
            .flex_none()
            .w(SQUARE.width)
            .h(SQUARE.height)
            .bg(pure)
            .cursor(CursorStyle::Crosshair)
            .child(fade(90., white(), white().opacity(0.)))
            .child(fade(180., black().opacity(0.), black()))
            .child(corners(cx))
            .child(Self::track(cx, |this, bounds| this.square = bounds))
            .child(
                div()
                    .absolute()
                    .left(SQUARE.width * saturation - px(6.))
                    .top(SQUARE.height * (1.0 - value) - px(6.))
                    .size(px(12.))
                    .rounded_full()
                    .border_2()
                    // A white ring is invisible on light colors.
                    .border_color(if value > 0.6 && saturation < 0.5 {
                        black()
                    } else {
                        white()
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.start(Drag::Square, event.position, window, cx);
                }),
            )
    }

    fn hue_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // A gradient takes only two colors, so the strip is six pieces.
        let parts = (0..6).map(|n| {
            let color = |n: i32| rgb(Hsv([n as f32 / 6.0, 1.0, 1.0]).rgb());
            div().flex_1().bg(linear_gradient(
                180.,
                linear_color_stop(color(n), 0.),
                linear_color_stop(color(n + 1), 1.),
            ))
        });
        div()
            .id("hue")
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(HUE))
            .h(SQUARE.height)
            .cursor(CursorStyle::ResizeUpDown)
            .children(parts)
            .child(corners(cx))
            .child(Self::track(cx, |this, bounds| this.hue = bounds))
            .child(
                div()
                    .absolute()
                    .left(px(-3.))
                    .top(SQUARE.height * self.hsv.0[0] - px(3.))
                    .w(px(HUE + 6.))
                    .h(px(6.))
                    .rounded(px(2.))
                    .border_2()
                    .border_color(cx.theme().foreground),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.start(Drag::Hue, event.position, window, cx);
                }),
            )
    }

    fn fields(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let color = self.color();
        let preview =
            |id: &'static str, color: u32| div().id(id).flex_1().h(px(28.)).bg(rgb(color));
        let before = self.before;
        let preview = div()
            .flex()
            .gap(px(1.))
            .child(preview("now", color).rounded_l(px(4.)))
            .child(
                preview("before", before)
                    .rounded_r(px(4.))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(t!("color.before"))
                    .on_click(cx.listener(move |this, _, window, cx| this.set(before, window, cx))),
            );
        let line = |label: AnyElement, input: &Entity<InputState>, cx: &App| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(label)
                .child(Input::new(input).h(px(28.)).bg(ui::field(cx)))
        };
        let channels: Vec<_> = (0..3)
            .map(|i| {
                let label = small(CHANNELS[i], cx)
                    .w(px(28.))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            let value = channel(this.color(), i);
                            let drag = Drag::Channel(i, event.position.x, value);
                            this.start(drag, event.position, window, cx);
                        }),
                    );
                line(label.into_any_element(), &self.channels[i], cx)
            })
            .collect();
        let hex = small("Hex", cx).w(px(28.)).into_any_element();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .justify_between()
            .child(preview)
            .children(channels)
            .child(line(hex, &self.hex, cx))
    }
}

/// Rounds the corners of what's underneath: a window-colored frame, round on the inside. The layers
/// can't be rounded themselves: the lower one shows through the antialiased corners.
fn corners(cx: &App) -> Div {
    const RADIUS: f32 = 4.;
    div()
        .absolute()
        .inset(px(-RADIUS))
        .rounded(px(2. * RADIUS))
        .border(px(RADIUS))
        .border_color(cx.theme().background)
}

impl Render for ColorPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap(px(14.))
            .child(self.square(cx))
            .child(self.hue_bar(cx))
            .child(self.fields(cx))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Hsv, channel, parse_hex, with_channel};

    #[test]
    fn colors_survive_the_way_through_hsv() {
        for color in (0..0x100_0000u32)
            .step_by(4099)
            .chain([0xff_ffff, 0xff_0000, 0x00_00ff])
        {
            assert_eq!(Hsv::from_rgb(color).rgb(), color, "{color:06X}");
        }
    }

    #[test]
    fn hex_and_channels() {
        assert_eq!(parse_hex(" #4c8bf5 "), Some(0x4C8BF5));
        assert_eq!(parse_hex("48f"), Some(0x4488FF));
        for bad in ["", "#", "12", "12345", "1234567", "+12345", "xyzxyz"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        assert_eq!([0, 1, 2].map(|i| channel(0x4C8BF5, i)), [0x4C, 0x8B, 0xF5]);
        assert_eq!(with_channel(0x4C8BF5, 1, 0), 0x4C00F5);
        assert_eq!(with_channel(0x4C8BF5, 2, 999), 0x4C8BFF);
    }
}
