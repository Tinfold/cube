//! A 3D spinning cube for the terminal.
//!
//! Software-rasterised with a z-buffer and per-face lighting, drawn into
//! half-block cells for double vertical resolution.

mod app;
mod cube;
mod math;
mod raster;

use std::io;
use std::time::{Duration, Instant};

use app::App;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::Alignment;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding};
use ratatui::{DefaultTerminal, Frame};

/// Frame budget; the render loop paces itself against this.
const FRAME_TIME: Duration = Duration::from_micros(16_667); // ~60 fps

fn main() -> io::Result<()> {
    let mut terminal = ratatui::init();
    // Mouse drag lets you throw the cube around; not fatal if unsupported.
    let mouse = execute!(io::stdout(), EnableMouseCapture).is_ok();

    let result = run(&mut terminal);

    if mouse {
        let _ = execute!(io::stdout(), DisableMouseCapture);
    }
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal) -> io::Result<()> {
    let mut app = App::new();
    let mut last = Instant::now();
    let mut fps = FpsMeter::default();

    while app.running {
        terminal.draw(|frame| draw(frame, &mut app))?;

        // Spend whatever is left of the frame budget waiting on input.
        let deadline = Instant::now() + FRAME_TIME;
        loop {
            let timeout = deadline.saturating_duration_since(Instant::now());
            if timeout.is_zero() || !event::poll(timeout)? {
                break;
            }
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => app.on_key(key),
                Event::Mouse(m) => app.on_mouse(m),
                _ => {}
            }
        }

        let now = Instant::now();
        app.tick(now - last);
        app.fps = fps.sample(now - last);
        last = now;
    }
    Ok(())
}

fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let title = Line::from(vec![
        Span::styled(" ◱ ", Style::new().fg(Color::Rgb(120, 200, 255))),
        Span::styled(
            "cube",
            Style::new().fg(Color::White).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "  {:>4.0} fps  ×{:.2}  {} ",
                app.fps,
                app.speed(),
                app.palette_name()
            ),
            Style::new().fg(Color::Rgb(110, 118, 140)),
        ),
    ]);

    let dim = Style::new().fg(Color::Rgb(90, 98, 118));
    let accent = Style::new().fg(Color::Rgb(150, 160, 190));
    let mut hints = vec![
        Span::styled(" drag", accent),
        Span::styled(" spin ", dim),
        Span::styled("space", accent),
        Span::styled(if app.paused { " resume " } else { " pause " }, dim),
        Span::styled("+/-", accent),
        Span::styled(" speed ", dim),
        Span::styled("w", accent),
        Span::styled(if app.wireframe() { " solid " } else { " wire " }, dim),
        Span::styled("c", accent),
        Span::styled(" colors ", dim),
        Span::styled("r", accent),
        Span::styled(" reset ", dim),
        Span::styled("q", accent),
        Span::styled(" quit ", dim),
    ];
    // Drop hints from the right rather than let ratatui truncate mid-word.
    while hints
        .iter()
        .map(|s| s.content.chars().count())
        .sum::<usize>()
        + 4
        > area.width as usize
        && hints.len() > 2
    {
        hints.truncate(hints.len() - 2);
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::Rgb(58, 64, 82)))
        .title(title)
        .title_bottom(Line::from(hints).alignment(Alignment::Center))
        .padding(Padding::ZERO);

    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width > 0 && inner.height > 0 {
        frame.render_widget(app, inner);
    }
}

/// Smoothed frames-per-second readout, so the number stays readable.
#[derive(Default)]
struct FpsMeter {
    value: f32,
}

impl FpsMeter {
    fn sample(&mut self, dt: Duration) -> f32 {
        let secs = dt.as_secs_f32();
        if secs <= 0.0 {
            return self.value;
        }
        let instant = 1.0 / secs;
        // Exponential moving average.
        self.value = if self.value == 0.0 {
            instant
        } else {
            self.value * 0.9 + instant * 0.1
        };
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fps_meter_converges_and_ignores_zero_gaps() {
        let mut m = FpsMeter::default();
        assert_eq!(m.sample(Duration::ZERO), 0.0);
        for _ in 0..200 {
            m.sample(Duration::from_millis(20));
        }
        assert!(
            (m.value - 50.0).abs() < 1.0,
            "expected ~50 fps, got {}",
            m.value
        );
        let held = m.value;
        assert_eq!(
            m.sample(Duration::ZERO),
            held,
            "a zero gap must not divide by zero"
        );
    }

    #[test]
    fn draw_fits_a_range_of_terminal_sizes() {
        for (w, h) in [(20u16, 6u16), (80, 24), (200, 60), (3, 3), (1, 1)] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            let mut app = App::new();
            app.tick(Duration::from_millis(100));
            terminal.draw(|f| draw(f, &mut app)).unwrap();
        }
    }

    #[test]
    fn narrow_terminals_drop_hints_instead_of_overflowing() {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(24, 10)).unwrap();
        let mut app = App::new();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let buf = terminal.backend().buffer();
        let bottom: String = (0..24)
            .map(|x| buf[(x, 9)].symbol().to_string())
            .collect::<Vec<_>>()
            .join("");
        assert!(
            bottom.starts_with('╰') && bottom.ends_with('╯'),
            "border corners lost: {bottom}"
        );
    }
}
