//! Window place between runs: monitor, position, size, maximized or not.

use gpui_kit::*;

use crate::tracker::Tracker;

const SETTING: &str = "window";
const DEFAULT: Size<Pixels> = size(px(1280.), px(800.));
/// Nobody uses a smaller window: such numbers mean the record is corrupt.
const SMALLEST: Size<Pixels> = size(px(320.), px(240.));

#[derive(Debug, PartialEq)]
struct Saved {
    display: String,
    maximized: bool,
    bounds: Bounds<Pixels>,
}

impl Saved {
    fn parse(text: &str) -> Option<Self> {
        let mut words = text.split(' ');
        let display = words.next()?.to_string();
        let maximized = words.next()? == "max";
        let mut number = || words.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
        let bounds = Bounds {
            origin: point(px(number()?), px(number()?)),
            size: size(px(number()?), px(number()?)),
        };
        let fits = bounds.size.width >= SMALLEST.width && bounds.size.height >= SMALLEST.height;
        fits.then_some(Self {
            display,
            maximized,
            bounds,
        })
    }

    fn text(&self) -> String {
        let state = if self.maximized { "max" } else { "window" };
        let Bounds { origin, size } = self.bounds;
        let [x, y, w, h] = [origin.x, origin.y, size.width, size.height].map(f32::from);
        format!("{} {state} {x} {y} {w} {h}", self.display)
    }

    /// The monitor is there and the title bar is visible
    /// on it: otherwise the mouse can't reach the window.
    fn is_reachable(&self, screen: Bounds<Pixels>) -> bool {
        let title = point(self.bounds.center().x, self.bounds.origin.y);
        screen.contains(&title)
    }
}

pub fn save(tracker: &mut Tracker, window: &Window, cx: &App) {
    let state = window.window_bounds();
    let Some(display) = window.display(cx).and_then(|d| d.uuid().ok()) else {
        return;
    };
    let saved = Saved {
        display: display.to_string(),
        maximized: matches!(state, WindowBounds::Maximized(_)),
        bounds: state.get_bounds(),
    };
    tracker.set_setting(SETTING, &saved.text());
}

/// Where to open the window. Monitor disconnected: centre of the primary one.
pub fn restore(tracker: Option<&Tracker>, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let text = tracker.and_then(|t| t.setting(SETTING));
    let Some(saved) = text.as_deref().and_then(Saved::parse) else {
        return (WindowBounds::centered(None, DEFAULT, cx), None);
    };
    let display = cx.displays().into_iter().find(|d| {
        d.uuid().is_ok_and(|id| id.to_string() == saved.display)
            && saved.is_reachable(d.visible_bounds())
    });
    let bounds = match display {
        Some(_) => saved.bounds,
        None => Bounds::centered(None, saved.bounds.size, cx),
    };
    let bounds = if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    (bounds, display.map(|d| d.id()))
}

#[cfg(test)]
mod tests {
    // Not `*`: gpui has its own `test`.
    use super::{Bounds, Pixels, Saved, point, px, size};

    fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    #[test]
    fn place_survives_the_text_and_garbage_does_not() {
        let saved = Saved {
            display: "a-b".into(),
            maximized: true,
            bounds: bounds(-1900.5, 20., 900., 700.),
        };
        assert_eq!(Saved::parse(&saved.text()), Some(saved));
        for bad in [
            "",
            "a max 1 2 3",
            "a max 1 2 900 NaN",
            "a window 0 0 10 10",
            "a max x 2 900 700",
        ] {
            assert_eq!(Saved::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn window_must_be_reachable_on_its_screen() {
        let screen = bounds(0., 0., 1920., 1040.);
        let at = |x, y| Saved {
            display: String::new(),
            maximized: false,
            bounds: bounds(x, y, 800., 600.),
        };
        assert!(at(100., 100.).is_reachable(screen));
        assert!(!at(2500., 100.).is_reachable(screen));
        assert!(!at(100., 1100.).is_reachable(screen));
        assert!(!at(100., -300.).is_reachable(screen));
    }
}
