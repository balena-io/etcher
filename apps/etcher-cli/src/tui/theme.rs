//! Colours and small layout helpers shared by the screens.

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};

pub const ACCENT: Style = Style::new().fg(Color::Cyan);
pub const MUTED: Style = Style::new().fg(Color::DarkGray);
pub const OK: Style = Style::new().fg(Color::Green);
pub const WARN: Style = Style::new().fg(Color::Yellow);
pub const ERROR: Style = Style::new().fg(Color::Red);
pub const SELECTED: Style = Style::new().add_modifier(Modifier::REVERSED);
/// The row under the cursor in a list.
pub const HIGHLIGHT: Style = Style::new().bg(Color::DarkGray);

/// A rectangle `percent_x` by `percent_y` of `area`, centred.
pub fn centered(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let [area] = Layout::vertical([Constraint::Percentage(percent_y)])
        .flex(Flex::Center)
        .areas(area);
    let [area] = Layout::horizontal([Constraint::Percentage(percent_x)])
        .flex(Flex::Center)
        .areas(area);
    area
}

/// A confirmation box over the screen: `lines`, then `keys` at the bottom.
pub fn dialog(frame: &mut Frame, title: &str, lines: Vec<Line>, keys: &str, danger: bool) {
    let area = frame.area();
    let width = area.width.saturating_sub(4).min(76);
    // Wrapped height, roughly: enough for most dialogs, capped by the screen.
    let text_width = width.saturating_sub(4).max(1) as usize;
    let height = lines
        .iter()
        .map(|l| l.width().div_ceil(text_width).max(1) as u16)
        .sum::<u16>()
        + 4;
    let [area] = Layout::vertical([Constraint::Length(height.min(area.height))])
        .flex(Flex::Center)
        .areas(area);
    let [area] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(area);
    let border = if danger { ERROR } else { ACCENT };
    let block = Block::bordered()
        .border_style(border)
        .title(format!(" {title} ").bold())
        .title_bottom(Line::from(format!(" {keys} ").dark_gray()));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block.padding(ratatui::widgets::Padding::horizontal(1))),
        area,
    );
}
