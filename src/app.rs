//! Application state: rotation integration, input handling, and the widget
//! that blits the framebuffer into ratatui's cell buffer.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

use crate::cube::{self, Camera, PALETTES, RenderOptions};
use crate::math::{Mat3, Vec3, vec3};
use crate::raster::{Framebuffer, LOWER_HALF_BLOCK, Rgb, UPPER_HALF_BLOCK};

/// Idle tumble, in radians per second, about each axis.
const IDLE_SPIN: Vec3 = vec3(0.35, 0.62, 0.14);
/// How fast a drag turns pixels into radians.
const DRAG_SENSITIVITY: f32 = 0.012;
/// Per-second fraction of drag momentum retained after release.
const DRAG_DAMPING: f32 = 0.06;
/// Below this angular speed a flick is considered spent.
const MOMENTUM_CUTOFF: f32 = 0.05;

pub struct App {
    pub running: bool,
    rotation: Mat3,
    /// Angular velocity about the *screen's* x/y/z axes, radians per second.
    velocity: Vec3,
    /// Momentum left over from a mouse flick; decays into the idle spin.
    drag_velocity: Vec3,
    dragging: Option<(u16, u16)>,
    pub paused: bool,
    speed: f32,
    zoom: f32,
    palette: usize,
    wireframe: bool,
    edges: bool,
    camera: Camera,
    fb: Framebuffer,
    pub fps: f32,
}

impl Default for App {
    fn default() -> Self {
        Self {
            running: true,
            rotation: Mat3::IDENTITY,
            velocity: IDLE_SPIN,
            drag_velocity: Vec3::default(),
            dragging: None,
            paused: false,
            speed: 1.0,
            zoom: 1.0,
            palette: 0,
            wireframe: false,
            edges: true,
            camera: Camera::default(),
            fb: Framebuffer::new(0, 0),
            fps: 0.0,
        }
    }
}

impl App {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn palette_name(&self) -> &'static str {
        PALETTES[self.palette % PALETTES.len()].name
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn wireframe(&self) -> bool {
        self.wireframe
    }

    /// Advance the tumble by `dt` seconds.
    pub fn tick(&mut self, dt: Duration) {
        let dt = dt.as_secs_f32().min(0.1); // clamp so a stalled frame can't fling it
        if self.dragging.is_some() {
            return; // the pointer owns the orientation while held
        }

        // Exponential decay, framerate-independent.
        let decay = DRAG_DAMPING.powf(dt);
        self.drag_velocity = self.drag_velocity * decay;
        if self.drag_velocity.length() < MOMENTUM_CUTOFF {
            self.drag_velocity = Vec3::default();
        }

        if self.paused {
            self.spin(self.drag_velocity * dt);
            return;
        }
        self.spin((self.velocity * self.speed + self.drag_velocity) * dt);
    }

    /// Apply an incremental rotation expressed in screen-axis radians.
    ///
    /// Pre-multiplying keeps the axes fixed to the screen, so dragging right
    /// always spins the cube rightward no matter how it is already turned.
    fn spin(&mut self, delta: Vec3) {
        if delta == Vec3::default() {
            return;
        }
        let step =
            Mat3::rotation_x(delta.x) * Mat3::rotation_y(delta.y) * Mat3::rotation_z(delta.z);
        self.rotation = step * self.rotation;
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.running = false,
            KeyCode::Char('c') if ctrl => self.running = false,
            KeyCode::Char(' ') => self.paused = !self.paused,
            KeyCode::Char('w') => self.wireframe = !self.wireframe,
            KeyCode::Char('e') => self.edges = !self.edges,
            KeyCode::Char('c') => self.palette = (self.palette + 1) % PALETTES.len(),
            KeyCode::Char('r') => {
                let fps = self.fps;
                let fb = std::mem::replace(&mut self.fb, Framebuffer::new(0, 0));
                *self = App {
                    fb,
                    fps,
                    ..App::new()
                };
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.speed = (self.speed + 0.25).min(8.0);
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                self.speed = (self.speed - 0.25).max(0.0);
            }
            // Arrows nudge the cube by hand; shift+up/down dollies the camera.
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.zoom = (self.zoom * 1.1).min(2.5);
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.zoom = (self.zoom / 1.1).max(0.3);
            }
            KeyCode::Left => self.spin(vec3(0.0, -0.12, 0.0)),
            KeyCode::Right => self.spin(vec3(0.0, 0.12, 0.0)),
            KeyCode::Up => self.spin(vec3(-0.12, 0.0, 0.0)),
            KeyCode::Down => self.spin(vec3(0.12, 0.0, 0.0)),
            _ => {}
        }
    }

    pub fn on_mouse(&mut self, ev: MouseEvent) {
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.dragging = Some((ev.column, ev.row));
                self.drag_velocity = Vec3::default();
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some((px, py)) = self.dragging {
                    // Cells are ~2x taller than wide; halve the vertical gain
                    // so a diagonal drag feels diagonal.
                    let dx = (ev.column as f32 - px as f32) * DRAG_SENSITIVITY;
                    let dy = (ev.row as f32 - py as f32) * DRAG_SENSITIVITY * 2.0;
                    self.spin(vec3(dy, dx, 0.0));
                    // Remember the flick so releasing keeps it coasting.
                    self.drag_velocity = vec3(dy, dx, 0.0) * 30.0;
                    self.dragging = Some((ev.column, ev.row));
                }
            }
            MouseEventKind::Up(MouseButton::Left) => self.dragging = None,
            MouseEventKind::ScrollUp => self.zoom = (self.zoom * 1.08).min(2.5),
            MouseEventKind::ScrollDown => self.zoom = (self.zoom / 1.08).max(0.3),
            _ => {}
        }
    }
}

/// Blits the cube into a ratatui buffer using half-block cells.
impl Widget for &mut App {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        // Two pixels stacked per cell row.
        self.fb
            .resize(area.width as usize, area.height as usize * 2);
        self.fb.clear();

        cube::render(
            &mut self.fb,
            self.rotation,
            &self.camera,
            &RenderOptions {
                palette: self.palette,
                wireframe_only: self.wireframe,
                show_edges: self.edges,
                zoom: self.zoom,
            },
        );

        for row in 0..area.height {
            for col in 0..area.width {
                let top = self.fb.get(col as usize, row as usize * 2);
                let bottom = self.fb.get(col as usize, row as usize * 2 + 1);
                let Some((ch, fg, bg)) = blit(top, bottom) else {
                    continue; // let the background show through
                };
                if let Some(cell) = buf.cell_mut((area.x + col, area.y + row)) {
                    cell.set_char(ch).set_fg(fg).set_bg(bg);
                }
            }
        }
    }
}

/// Choose the glyph and colours for one cell from its two stacked pixels.
///
/// Whichever half is painted supplies the *foreground*: leaving a half
/// block's foreground unset would draw it in the terminal's default
/// foreground -- a white fringe along the cube's silhouette on a dark
/// terminal -- so a lone bottom pixel flips the cell to `▄` rather than
/// asking `▀` to stand in for it. The empty half is left as plain background
/// so whatever is behind the cube shows through.
fn blit(top: Option<Rgb>, bottom: Option<Rgb>) -> Option<(char, Color, Color)> {
    match (top, bottom) {
        (Some(t), Some(b)) => Some((UPPER_HALF_BLOCK, to_color(t), to_color(b))),
        (Some(t), None) => Some((UPPER_HALF_BLOCK, to_color(t), Color::Reset)),
        (None, Some(b)) => Some((LOWER_HALF_BLOCK, to_color(b), Color::Reset)),
        (None, None) => None,
    }
}

fn to_color(px: Rgb) -> Color {
    let Rgb(r, g, b) = px;
    Color::Rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::Vertex;
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn rotation_of(app: &App) -> [[f32; 3]; 3] {
        app.rotation.0
    }

    #[test]
    fn q_and_esc_quit() {
        for code in [KeyCode::Char('q'), KeyCode::Esc] {
            let mut app = App::new();
            app.on_key(key(code));
            assert!(!app.running);
        }
        let mut app = App::new();
        app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!app.running, "ctrl-c should quit");
    }

    #[test]
    fn plain_c_cycles_palettes_without_quitting() {
        let mut app = App::new();
        let first = app.palette_name();
        app.on_key(key(KeyCode::Char('c')));
        assert!(app.running);
        assert_ne!(first, app.palette_name());
        for _ in 1..PALETTES.len() {
            app.on_key(key(KeyCode::Char('c')));
        }
        assert_eq!(first, app.palette_name(), "palette cycle should wrap");
    }

    #[test]
    fn pause_freezes_the_tumble() {
        let mut app = App::new();
        app.on_key(key(KeyCode::Char(' ')));
        assert!(app.paused);
        let before = rotation_of(&app);
        app.tick(Duration::from_millis(100));
        assert_eq!(before, rotation_of(&app));
        app.on_key(key(KeyCode::Char(' ')));
        app.tick(Duration::from_millis(100));
        assert_ne!(before, rotation_of(&app));
    }

    #[test]
    fn arrows_turn_the_cube_even_while_paused() {
        let mut app = App::new();
        app.on_key(key(KeyCode::Char(' ')));
        let before = rotation_of(&app);
        app.on_key(key(KeyCode::Left));
        assert_ne!(before, rotation_of(&app));
    }

    #[test]
    fn speed_is_clamped_to_a_sane_range() {
        let mut app = App::new();
        for _ in 0..100 {
            app.on_key(key(KeyCode::Char('-')));
        }
        assert_eq!(app.speed(), 0.0, "speed must not go negative");
        for _ in 0..100 {
            app.on_key(key(KeyCode::Char('+')));
        }
        assert_eq!(app.speed(), 8.0);
    }

    #[test]
    fn zero_speed_stops_the_idle_spin() {
        let mut app = App::new();
        for _ in 0..4 {
            app.on_key(key(KeyCode::Char('-')));
        }
        let before = rotation_of(&app);
        app.tick(Duration::from_millis(200));
        assert_eq!(before, rotation_of(&app));
    }

    #[test]
    fn reset_restores_defaults_but_keeps_running() {
        let mut app = App::new();
        app.on_key(key(KeyCode::Char('w')));
        app.on_key(key(KeyCode::Char('c')));
        app.on_key(key(KeyCode::Char('+')));
        app.tick(Duration::from_millis(250));
        app.on_key(key(KeyCode::Char('r')));
        assert!(app.running);
        assert!(!app.wireframe());
        assert_eq!(app.speed(), 1.0);
        assert_eq!(app.palette_name(), PALETTES[0].name);
        assert_eq!(rotation_of(&app), Mat3::IDENTITY.0);
    }

    #[test]
    fn drag_rotates_and_then_coasts_to_a_stop() {
        let mut app = App::new();
        app.on_key(key(KeyCode::Char(' '))); // pause, so only the drag moves it
        app.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 10, 10));
        let before = rotation_of(&app);
        app.on_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), 30, 10));
        assert_ne!(before, rotation_of(&app), "drag should rotate the cube");

        // Held: ticks must not move it further.
        let held = rotation_of(&app);
        app.tick(Duration::from_millis(50));
        assert_eq!(
            held,
            rotation_of(&app),
            "orientation is pointer-owned while held"
        );

        // Released: momentum carries, then decays away.
        app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 30, 10));
        app.tick(Duration::from_millis(16));
        assert_ne!(held, rotation_of(&app), "flick should coast");
        for _ in 0..120 {
            app.tick(Duration::from_millis(16));
        }
        let settled = rotation_of(&app);
        app.tick(Duration::from_millis(16));
        assert_eq!(settled, rotation_of(&app), "momentum should decay to zero");
    }

    #[test]
    fn a_long_stall_cannot_fling_the_cube() {
        let mut a = App::new();
        let mut b = App::new();
        a.tick(Duration::from_secs(30));
        b.tick(Duration::from_millis(100));
        assert_eq!(rotation_of(&a), rotation_of(&b), "dt should be clamped");
    }

    #[test]
    fn scroll_and_shift_arrows_clamp_the_zoom() {
        let mut app = App::new();
        for _ in 0..200 {
            app.on_mouse(mouse(MouseEventKind::ScrollUp, 0, 0));
        }
        assert_eq!(app.zoom, 2.5);
        for _ in 0..400 {
            app.on_mouse(mouse(MouseEventKind::ScrollDown, 0, 0));
        }
        assert_eq!(app.zoom, 0.3);
        app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT));
        assert!(app.zoom > 0.3);
    }

    #[test]
    fn widget_paints_cells_and_survives_a_tiny_area() {
        let mut app = App::new();
        app.tick(Duration::from_millis(120));

        let area = Rect::new(0, 0, 40, 20);
        let mut buf = Buffer::empty(area);
        (&mut app).render(area, &mut buf);
        let painted = buf.content().iter().filter(|c| c.symbol() == "▀").count();
        assert!(painted > 100, "expected a drawn cube, got {painted} cells");

        // Zero-sized and 1x1 areas must not panic.
        let tiny = Rect::new(0, 0, 1, 1);
        (&mut app).render(tiny, &mut Buffer::empty(tiny));
        let empty = Rect::new(0, 0, 0, 0);
        (&mut app).render(empty, &mut Buffer::empty(empty));
    }

    /// A half block whose foreground is unset renders in the terminal's
    /// default foreground -- a white fringe along the silhouette on a dark
    /// terminal. Every painted cell must carry an explicit colour.
    #[test]
    fn painted_cells_never_leave_the_glyph_colour_to_the_terminal() {
        let mut app = App::new();
        let area = Rect::new(0, 0, 60, 30);
        for step in 0..24 {
            app.tick(Duration::from_millis(90));
            let mut buf = Buffer::empty(area);
            (&mut app).render(area, &mut buf);
            for cell in buf.content() {
                if cell.symbol() == " " {
                    continue;
                }
                assert!(
                    matches!(cell.fg, Color::Rgb(..)),
                    "step {step}: {:?} painted with fg {:?}",
                    cell.symbol(),
                    cell.fg
                );
            }
        }
    }

    #[test]
    fn a_lone_bottom_pixel_uses_the_lower_half_block() {
        let mut app = App::new();
        let area = Rect::new(0, 0, 4, 2);
        let mut buf = Buffer::empty(area);
        (&mut app).render(area, &mut buf); // sizes the framebuffer to the area

        // Paint one pixel on the bottom half of cell (1, 0) and nothing else.
        app.fb.clear();
        app.fb.triangle(
            Vertex {
                x: 1.0,
                y: 1.0,
                inv_z: 1.0,
            },
            Vertex {
                x: 2.0,
                y: 1.0,
                inv_z: 1.0,
            },
            Vertex {
                x: 1.0,
                y: 2.0,
                inv_z: 1.0,
            },
            Rgb(10, 20, 30),
        );
        let (top, bottom) = (app.fb.get(1, 0), app.fb.get(1, 1));
        assert!(
            top.is_none() && bottom == Some(Rgb(10, 20, 30)),
            "probe setup"
        );

        let cell = &mut buf[(1, 0)];
        let (ch, fg, bg) = blit(top, bottom).expect("cell should be painted");
        cell.set_char(ch).set_fg(fg).set_bg(bg);
        assert_eq!(cell.symbol(), "\u{2584}");
        assert_eq!(cell.fg, Color::Rgb(10, 20, 30));
        assert_eq!(cell.bg, Color::Reset, "the empty half stays background");
    }

    #[test]
    fn widget_renders_into_an_offset_area_only() {
        let mut app = App::new();
        let full = Rect::new(0, 0, 30, 12);
        let mut buf = Buffer::empty(full);
        let inner = Rect::new(5, 2, 20, 8);
        (&mut app).render(inner, &mut buf);
        for x in 0..full.width {
            assert_eq!(buf[(x, 0)].symbol(), " ", "row above the area was painted");
            assert_eq!(buf[(x, 11)].symbol(), " ", "row below the area was painted");
        }
    }
}
