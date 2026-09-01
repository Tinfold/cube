//! A tiny software rasterizer that draws into a half-block "pixel" grid.
//!
//! Terminal cells are roughly twice as tall as they are wide, so each cell is
//! split into two stacked pixels drawn with `▀` (upper half block): the top
//! pixel becomes the foreground colour, the bottom pixel the background. That
//! buys double the vertical resolution and near-square pixels.
//!
//! When only the *bottom* pixel is painted, the cell flips to `▄` instead, so
//! the unpainted half is the (untouched) background rather than a glyph in the
//! terminal's default foreground.

pub const UPPER_HALF_BLOCK: char = '▀';
pub const LOWER_HALF_BLOCK: char = '▄';

/// How far, in pixels, an outline stroke reaches from its centreline.
const LINE_RADIUS: f32 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Scale a colour by a light intensity, with a soft shoulder so bright
    /// highlights roll off toward white instead of clipping to a flat channel.
    pub fn shade(self, intensity: f32) -> Rgb {
        let i = intensity.max(0.0);
        // Light past full brightness pushes the colour toward white on a
        // curve instead of clipping one channel at a time (which would drag
        // a hot red face toward orange, then yellow).
        let over = (i - 1.0).max(0.0);
        let towards_white = over / (over + 1.0);
        let f = |c: u8| {
            let lit = c as f32 * i.min(1.0);
            (lit + (255.0 - lit) * towards_white)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Rgb(f(self.0), f(self.1), f(self.2))
    }
}

/// A screen-space vertex: pixel position plus inverse depth (bigger = nearer).
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub inv_z: f32,
}

/// Colour + depth buffer over a pixel grid.
pub struct Framebuffer {
    width: usize,
    height: usize,
    color: Vec<Option<Rgb>>,
    depth: Vec<f32>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            color: vec![None; width * height],
            depth: vec![f32::NEG_INFINITY; width * height],
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        if width != self.width || height != self.height {
            *self = Framebuffer::new(width, height);
        }
    }

    pub fn clear(&mut self) {
        self.color.fill(None);
        self.depth.fill(f32::NEG_INFINITY);
    }

    pub fn get(&self, x: usize, y: usize) -> Option<Rgb> {
        self.color[y * self.width + x]
    }

    /// Depth-tested write. `inv_z` is inverse depth, so greater wins.
    fn plot(&mut self, x: usize, y: usize, inv_z: f32, color: Rgb) {
        let i = y * self.width + x;
        if inv_z > self.depth[i] {
            self.depth[i] = inv_z;
            self.color[i] = Some(color);
        }
    }

    /// Fill a triangle, interpolating depth across it. Winding-agnostic.
    pub fn triangle(&mut self, a: Vertex, b: Vertex, c: Vertex, color: Rgb) {
        // Signed area; flip the winding so the edge tests share one sign.
        let area = edge(a, b, c.x, c.y);
        let (b, c, area) = if area < 0.0 {
            (c, b, -area)
        } else {
            (b, c, area)
        };
        if area <= f32::EPSILON {
            return; // degenerate / edge-on
        }

        let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
        let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
        let max_x = (a.x.max(b.x).max(c.x).ceil() as isize).min(self.width as isize - 1);
        let max_y = (a.y.max(b.y).max(c.y).ceil() as isize).min(self.height as isize - 1);
        if max_x < min_x as isize || max_y < min_y as isize {
            return;
        }

        let inv_area = 1.0 / area;
        for y in min_y..=max_y as usize {
            let py = y as f32 + 0.5;
            for x in min_x..=max_x as usize {
                let px = x as f32 + 0.5;
                let w0 = edge(b, c, px, py);
                let w1 = edge(c, a, px, py);
                let w2 = edge(a, b, px, py);
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let inv_z = (w0 * a.inv_z + w1 * b.inv_z + w2 * c.inv_z) * inv_area;
                self.plot(x, y, inv_z, color);
            }
        }
    }

    /// Depth-tested stroke along `a`-`b`, biased slightly toward the camera so
    /// it sits on top of the faces it outlines instead of z-fighting them.
    ///
    /// Every pixel whose centre falls within `LINE_RADIUS` of the segment is
    /// painted -- the same centre-in-the-shape rule `triangle` fills by, which
    /// is what keeps an outline aligned with the fill it borders. A Bresenham
    /// walk instead picks the single pixel *nearest* the line per step, and on
    /// a diagonal edge that lands inside the face often enough to leave the
    /// fill's outermost pixels bare, spilling colour past the outline.
    pub fn line(&mut self, a: Vertex, b: Vertex, color: Rgb, depth_bias: f32) {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        let r = LINE_RADIUS;

        let min_x = (a.x.min(b.x) - r).floor().max(0.0) as usize;
        let min_y = (a.y.min(b.y) - r).floor().max(0.0) as usize;
        let max_x = ((a.x.max(b.x) + r).ceil() as isize).min(self.width as isize - 1);
        let max_y = ((a.y.max(b.y) + r).ceil() as isize).min(self.height as isize - 1);
        if max_x < min_x as isize || max_y < min_y as isize {
            return;
        }

        for y in min_y..=max_y as usize {
            let py = y as f32 + 0.5;
            for x in min_x..=max_x as usize {
                let px = x as f32 + 0.5;
                // Nearest point on the segment, clamped to it so the ends cap
                // round instead of running on forever.
                let t = if len2 <= f32::EPSILON {
                    0.0
                } else {
                    (((px - a.x) * dx + (py - a.y) * dy) / len2).clamp(0.0, 1.0)
                };
                let (nx, ny) = (px - (a.x + dx * t), py - (a.y + dy * t));
                if nx * nx + ny * ny > r * r {
                    continue;
                }
                let inv_z = a.inv_z + (b.inv_z - a.inv_z) * t + depth_bias;
                self.plot(x, y, inv_z, color);
            }
        }
    }
}

/// Twice the signed area of the triangle (a, b, p).
fn edge(a: Vertex, b: Vertex, px: f32, py: f32) -> f32 {
    (b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vertex {
        Vertex { x, y, inv_z: 1.0 }
    }

    #[test]
    fn shade_dims_scales_and_rolls_off_to_white() {
        let red = Rgb(200, 40, 40);
        assert_eq!(red.shade(0.0), Rgb(0, 0, 0));
        assert_eq!(red.shade(1.0), red);
        assert_eq!(red.shade(0.5), Rgb(100, 20, 20));
        let hot = red.shade(3.0);
        assert!(
            hot.0 > 200 && hot.1 > 100,
            "overbright should desaturate toward white: {hot:?}"
        );
        assert!(hot.0 >= hot.1, "hue should not invert while rolling off");
        let blown = red.shade(1e6);
        assert_eq!(
            blown,
            Rgb(255, 255, 255),
            "infinite light saturates to white, never wraps"
        );
        assert_eq!(
            red.shade(-5.0),
            Rgb(0, 0, 0),
            "negative light clamps to black"
        );
    }

    #[test]
    fn triangle_fills_interior_both_windings() {
        for winding in [true, false] {
            let mut fb = Framebuffer::new(8, 8);
            let (a, b, c) = (v(0.0, 0.0), v(8.0, 0.0), v(0.0, 8.0));
            if winding {
                fb.triangle(a, b, c, Rgb(255, 0, 0));
            } else {
                fb.triangle(a, c, b, Rgb(255, 0, 0));
            }
            assert_eq!(fb.get(1, 1), Some(Rgb(255, 0, 0)), "interior filled");
            assert_eq!(fb.get(7, 7), None, "outside untouched");
        }
    }

    #[test]
    fn nearer_fragments_win_the_depth_test() {
        let mut fb = Framebuffer::new(4, 4);
        let far = |x: f32, y: f32| Vertex { x, y, inv_z: 0.1 };
        let near = |x: f32, y: f32| Vertex { x, y, inv_z: 0.9 };
        fb.triangle(
            near(0.0, 0.0),
            near(4.0, 0.0),
            near(0.0, 4.0),
            Rgb(0, 255, 0),
        );
        fb.triangle(far(0.0, 0.0), far(4.0, 0.0), far(0.0, 4.0), Rgb(255, 0, 0));
        assert_eq!(
            fb.get(0, 0),
            Some(Rgb(0, 255, 0)),
            "far triangle must not overwrite near"
        );
    }

    #[test]
    fn degenerate_triangle_is_skipped() {
        let mut fb = Framebuffer::new(4, 4);
        fb.triangle(v(0.0, 0.0), v(2.0, 0.0), v(4.0, 0.0), Rgb(1, 2, 3));
        assert!((0..4).all(|y| (0..4).all(|x| fb.get(x, y).is_none())));
    }

    #[test]
    fn triangle_clips_to_buffer_bounds() {
        let mut fb = Framebuffer::new(4, 4);
        // Extends well past every edge; must not panic and must fill the view.
        fb.triangle(v(-50.0, -50.0), v(50.0, -50.0), v(0.0, 90.0), Rgb(9, 9, 9));
        assert_eq!(fb.get(2, 2), Some(Rgb(9, 9, 9)));
    }

    #[test]
    fn line_draws_endpoints_and_ignores_offscreen() {
        let mut fb = Framebuffer::new(8, 8);
        fb.line(v(0.0, 0.0), v(7.0, 7.0), Rgb(4, 5, 6), 0.0);
        assert_eq!(fb.get(0, 0), Some(Rgb(4, 5, 6)));
        assert_eq!(fb.get(7, 7), Some(Rgb(4, 5, 6)));
        fb.line(v(-20.0, -20.0), v(-5.0, -5.0), Rgb(1, 1, 1), 0.0); // fully offscreen
    }

    /// A stroke laid along a fill's edge must cover every pixel the fill put
    /// there -- not just the pixels nearest the ideal line.
    #[test]
    fn line_covers_the_fill_pixels_along_the_edge_it_traces() {
        let mut fb = Framebuffer::new(32, 24);
        // A shallow diagonal: the case where nearest-pixel stepping and
        // centre-in-the-triangle coverage disagree most.
        let (top_l, top_r, bottom) = (v(2.0, 2.5), v(29.0, 10.5), v(2.0, 21.0));
        fb.triangle(top_l, top_r, bottom, Rgb(200, 80, 80));
        fb.line(top_l, top_r, Rgb(0, 0, 0), 0.01);

        for x in 3..28 {
            let top = (0..fb.height()).find(|&y| fb.get(x, y).is_some());
            let y = top.unwrap_or_else(|| panic!("column {x} is empty"));
            assert_eq!(
                fb.get(x, y),
                Some(Rgb(0, 0, 0)),
                "fill reaches past the stroke at column {x}, row {y}"
            );
        }
    }

    #[test]
    fn line_stays_a_thin_stroke() {
        let mut fb = Framebuffer::new(16, 16);
        fb.line(v(1.0, 8.5), v(14.0, 8.5), Rgb(7, 7, 7), 0.0);
        for x in 2..14 {
            let painted = (0..16).filter(|&y| fb.get(x, y).is_some()).count();
            assert_eq!(painted, 1, "column {x} is {painted} pixels thick");
        }
    }

    #[test]
    fn clear_resets_colour_and_depth() {
        let mut fb = Framebuffer::new(4, 4);
        fb.triangle(v(0.0, 0.0), v(4.0, 0.0), v(0.0, 4.0), Rgb(1, 1, 1));
        fb.clear();
        assert_eq!(fb.get(0, 0), None);
        // A far triangle now draws, proving depth was reset too.
        fb.triangle(
            Vertex {
                x: 0.0,
                y: 0.0,
                inv_z: -5.0,
            },
            Vertex {
                x: 4.0,
                y: 0.0,
                inv_z: -5.0,
            },
            Vertex {
                x: 0.0,
                y: 4.0,
                inv_z: -5.0,
            },
            Rgb(2, 2, 2),
        );
        assert_eq!(fb.get(0, 0), Some(Rgb(2, 2, 2)));
    }

    #[test]
    fn resize_only_reallocates_on_change() {
        let mut fb = Framebuffer::new(4, 4);
        fb.triangle(v(0.0, 0.0), v(4.0, 0.0), v(0.0, 4.0), Rgb(1, 1, 1));
        fb.resize(4, 4);
        assert_eq!(fb.get(0, 0), Some(Rgb(1, 1, 1)), "same size keeps contents");
        fb.resize(6, 2);
        assert_eq!((fb.width(), fb.height()), (6, 2));
        assert_eq!(fb.get(0, 0), None, "new size starts clear");
    }
}
