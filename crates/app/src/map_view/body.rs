//! The body of a moving drop. Its shape differs every frame, so the silhouette is made in advance
//! and the GPU rotates, stretches and tints it: drawing thousands of drops as paths is slow.

use std::cell::OnceCell;

use gpui_kit::*;
use tracker_core::fans::NEAR;

use super::marks::paint_ring;
use crate::icons::{Drop, OUTLINE, hsla_of};

/// Silhouettes differ only in radius to length ratio; this many steps is enough for the eye.
const STEPS: usize = 100;
/// Head radius in the silhouette, screen pixels: about the size it's drawn at.
const RADIUS: f32 = 18.0;

/// Share of the head radius under the face, as in ready-made icons.
const FACE: f32 = 0.83;
/// Outline width as a share of a normal drop's radius.
const RIM: f32 = 1.25 / 15.0;

/// What is cut out in the silhouette.
#[derive(Clone, Copy)]
enum Cut {
    Whole,
    /// Body without the space under the face.
    Body,
    /// Outline only.
    Rim,
}

struct Mask {
    name: SharedString,
    svg: String,
    side: f32,
    /// From head centre to tip.
    length: f32,
}

pub(super) struct Bodies {
    /// By cut kind.
    masks: [[OnceCell<Mask>; STEPS]; 3],
    outline: Hsla,
}

impl Default for Bodies {
    fn default() -> Self {
        Self {
            masks: [const { [const { OnceCell::new() }; STEPS] }; 3],
            outline: hsla_of(OUTLINE),
        }
    }
}

impl Bodies {
    /// A drop with a dark outline, no face. Length is greater than radius. `faint`: the drop is
    /// semi-transparent, so its parts must not show through each other and don't overlap.
    pub fn paint(
        &self,
        head: Point<Pixels>,
        drop: Drop,
        color: Hsla,
        faint: bool,
        window: &mut Window,
        cx: &App,
    ) {
        let outline = if drop.radius > NEAR as f32 { 1.25 } else { 1.0 };
        let step = (drop.radius / drop.length * STEPS as f32).round() as usize;
        let scale = window.scale_factor();
        let dark = self.outline.opacity(color.a);
        // An opaque drop uses one silhouette for outline and body: different ones
        // could land in different textures, and then order isn't kept within a layer.
        let parts = if faint {
            [(Cut::Rim, 0.0, dark), (Cut::Body, 0.0, color)]
        } else {
            [(Cut::Whole, outline, dark), (Cut::Whole, 0.0, color)]
        };
        for (cut, extra, color) in parts {
            let Some(mask) = self.masks[cut as usize].get(step) else {
                // Nearly a circle: the tail doesn't show.
                let (radius, width) = match cut {
                    Cut::Whole => (drop.radius + extra, drop.radius + extra),
                    Cut::Body => (drop.radius, drop.radius * (1.0 - FACE)),
                    Cut::Rim => (drop.radius + outline, outline),
                };
                paint_ring(head, radius, width, color, window);
                continue;
            };
            let mask = mask.get_or_init(|| Mask::new(step.max(1), cut));
            let side = px(mask.side / scale);
            let painted = window.paint_svg(
                Bounds::new(Point::default(), size(side, side)),
                mask.name.clone(),
                Some(mask.svg.as_bytes()),
                mask.turned(head.map(|v| f32::from(v) * scale), drop, [extra, scale]),
                color,
                cx,
            );
            debug_assert!(painted.is_ok(), "{painted:?}");
        }
    }
}

impl Mask {
    /// `step`: radius as a share of length. Image centre at the head centre, tip at the bottom.
    fn new(step: usize, cut: Cut) -> Self {
        let length = RADIUS * STEPS as f32 / step as f32;
        let shape = |extra: f32| {
            let (radius, length) = (RADIUS + extra, length + extra);
            let near = radius / length;
            // Points where the tail touches the circle.
            let (x, y) = (radius * (1.0 - near * near).sqrt(), radius * near);
            format!("M0 {length}L{x} {y}A{radius} {radius} 0 1 0 -{x} {y}Z")
        };
        let rim = RADIUS * RIM;
        let path = match cut {
            Cut::Whole => shape(0.0),
            Cut::Body => {
                let r = RADIUS * FACE;
                shape(0.0) + &format!("M0 -{r}A{r} {r} 0 1 0 0 {r}A{r} {r} 0 1 0 0 -{r}Z")
            }
            Cut::Rim => shape(rim) + &shape(0.0),
        };
        // Margin at the edge so neighbours don't bleed in when stretched.
        let half = (length + rim + 2.0).ceil();
        let side = 2.0 * half;
        Self {
            length,
            name: format!("drop:{step}:{}", cut as usize).into(),
            svg: format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-{half} -{half} {side} {side}"><path fill-rule="evenodd" d="{path}"/></svg>"#
            ),
            side,
        }
    }

    /// Puts the head at `head`, screen pixels, and rotates around it. `extra`: how
    /// many screen points the silhouette is wider than the drop on every side.
    fn turned(
        &self,
        head: Point<f32>,
        drop: Drop,
        [extra, scale]: [f32; 2],
    ) -> TransformationMatrix {
        let radius = (drop.radius + extra) * scale;
        let length = (drop.length + extra) * scale;
        let wide = radius / RADIUS;
        let tall = (radius + length) / (RADIUS + self.length);
        // The top of the head and the tip land exactly in place.
        let down = tall * RADIUS - radius;
        let (sin, cos) = drop.angle.sin_cos();
        let half = self.side / 2.0;
        let (x, y) = (-wide * half, down - tall * half);
        TransformationMatrix {
            rotation_scale: [[cos * wide, -sin * tall], [sin * wide, cos * tall]],
            translation: [head.x + cos * x - sin * y, head.y + sin * x + cos * y],
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui exports its own `test` macro.
    use super::{Cut, Drop, Mask, RADIUS, point};

    /// The silhouette's centre and tip land where the rest of the map expects them.
    #[test]
    fn mask_lands_on_the_drop() {
        let drop = Drop {
            angle: 0.7,
            length: 30.0,
            radius: 15.0,
        };
        let mask = Mask::new(50, Cut::Whole);
        let [x, y] = drop.head();
        let turned = mask.turned(point(x, y), drop, [0.0, 1.0]);
        let half = mask.side / 2.0;
        let place = |[x, y]: [f32; 2]| {
            let [a, b] = turned.rotation_scale;
            let [dx, dy] = turned.translation;
            [a[0] * x + a[1] * y + dx, b[0] * x + b[1] * y + dy]
        };
        let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3;
        assert!(close(place([half, half]), [x, y]));
        let tip = half + RADIUS * drop.length / drop.radius;
        assert!(close(place([half, tip]), [0.0; 2]));
    }
}
