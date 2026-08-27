//! A tiny software rasterizer that draws into a half-block "pixel" grid.
//!
//! Terminal cells are roughly twice as tall as they are wide, so each cell is
//! split into two stacked pixels drawn with `▀` (upper half block): the top
//! pixel becomes the foreground colour, the bottom pixel the background. That
//! buys double the vertical resolution and near-square pixels.

pub const UPPER_HALF_BLOCK: char = '▀';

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

    /// Depth-tested Bresenham line, biased slightly toward the camera so it
    /// sits on top of the faces it outlines instead of z-fighting them.
    pub fn line(&mut self, a: Vertex, b: Vertex, color: Rgb, depth_bias: f32) {
        let (x0, y0) = (a.x.round() as isize, a.y.round() as isize);
        let (x1, y1) = (b.x.round() as isize, b.y.round() as isize);
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let steps = dx.max(-dy).max(1) as f32;

        let (mut x, mut y) = (x0, y0);
        let mut err = dx + dy;
        let mut step = 0.0f32;
        loop {
            if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
                let t = step / steps;
                let inv_z = a.inv_z + (b.inv_z - a.inv_z) * t + depth_bias;
                self.plot(x as usize, y as usize, inv_z, color);
            }
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
            step += 1.0;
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
