//! Draw layers: markers in one layer don't touch each other, touching ones keep their order.
//! Without layers gpui looks for overlaps for every image itself, which is half the frame with
//! thousands of markers.

/// Cell side, screen points.
const CELL: f32 = 8.0;

/// What is taken: the top layer in each window cell.
pub(super) struct Layers {
    width: usize,
    height: usize,
    top: Vec<u32>,
}

impl Layers {
    pub fn new([width, height]: [f64; 2]) -> Self {
        let cells = |side: f64| (side as f32 / CELL).ceil().max(1.0) as usize;
        let (width, height) = (cells(width), cells(height));
        Self {
            width,
            height,
            top: vec![0; width * height],
        }
    }

    /// Puts a rectangle over everything it touches and returns its layer, from zero.
    /// `None`: it's entirely outside the window.
    pub fn put(&mut self, [min, max]: [[f32; 2]; 2]) -> Option<usize> {
        let cells = |i: usize, count: usize| {
            let from = (min[i] / CELL).floor().max(0.0) as usize;
            // A negative value becomes zero, and the range is empty.
            let to = (max[i] / CELL).ceil() as usize;
            from..to.min(count)
        };
        let (columns, rows) = (cells(0, self.width), cells(1, self.height));
        if columns.is_empty() || rows.is_empty() {
            return None;
        }
        let row = |y: usize| y * self.width + columns.start..y * self.width + columns.end;
        let below = rows.clone().flat_map(|y| &self.top[row(y)]).max();
        let layer = below.copied().unwrap_or(0);
        for y in rows {
            self.top[row(y)].fill(layer + 1);
        }
        Some(layer as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touching_rise_and_the_rest_share_a_layer() {
        let mut layers = Layers::new([400.0, 300.0]);
        let mut put = |x: f32, y: f32| layers.put([[x, y], [x + 20.0, y + 20.0]]);
        assert_eq!(put(0.0, 0.0), Some(0));
        assert_eq!(put(100.0, 0.0), Some(0));
        assert_eq!(put(15.0, 15.0), Some(1), "on top of the first");
        assert_eq!(put(-14.0, -14.0), Some(1), "only the first");
        assert_eq!(
            put(30.0, 30.0),
            Some(2),
            "the third is already in the second layer"
        );
        assert_eq!(put(390.0, 290.0), Some(0), "partly visible at the edge");
        for (x, y) in [(-30.0, 0.0), (0.0, -30.0), (401.0, 0.0), (0.0, 304.0)] {
            assert_eq!(put(x, y), None);
        }
    }
}
