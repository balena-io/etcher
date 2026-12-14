//! A step's content as a column of one-row lines: wrapped text, fields and
//! buttons. Knowing which row the focused control is on lets the step scroll
//! to it and put the terminal cursor in a text field.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::theme;

/// Width of a field's label column.
const LABEL: usize = 24;

pub struct Doc {
    width: usize,
    lines: Vec<Line<'static>>,
    /// Row of the focused control.
    focus: Option<usize>,
    /// Where the terminal cursor goes (row, column), for a focused text field.
    cursor: Option<(usize, usize)>,
}

impl Doc {
    pub fn new(width: u16) -> Self {
        Self {
            width: usize::from(width).max(10),
            lines: Vec::new(),
            focus: None,
            cursor: None,
        }
    }

    pub fn line(&mut self, line: impl Into<Line<'static>>) {
        self.lines.push(line.into());
    }

    pub fn blank(&mut self) {
        self.lines.push(Line::default());
    }

    /// `text` word-wrapped to the width, each line indented by `indent`.
    pub fn text(&mut self, text: &str, style: Style) {
        self.wrapped("", text, style);
    }

    /// Like [`Doc::text`], with `prefix` (e.g. `⚠ `) on the first line and
    /// the rest indented to match.
    pub fn wrapped(&mut self, prefix: &str, text: &str, style: Style) {
        let indent = prefix.chars().count();
        let width = self.width.saturating_sub(indent).max(10);
        for (i, row) in wrap(text, width).into_iter().enumerate() {
            let lead = if i == 0 {
                prefix.to_string()
            } else {
                " ".repeat(indent)
            };
            self.lines
                .push(Line::from(Span::styled(lead + &row, style)));
        }
    }

    /// `label  value` for read-only details.
    pub fn detail(&mut self, label: &str, value: impl Into<String>) {
        let value = value.into();
        let width = self.width.saturating_sub(LABEL).max(10);
        for (i, row) in wrap(&value, width).into_iter().enumerate() {
            let label = if i == 0 { label } else { "" };
            self.lines.push(Line::from(vec![
                Span::styled(format!("{label:LABEL$}"), theme::MUTED),
                Span::raw(row),
            ]));
        }
    }

    pub fn button(&mut self, label: &str, focused: bool, enabled: bool, danger: bool) {
        if focused {
            self.focus = Some(self.lines.len());
        }
        let text = format!("[ {label} ]");
        let style = match (enabled, danger) {
            (false, _) => theme::MUTED,
            (true, true) => theme::ERROR.bold(),
            (true, false) => theme::ACCENT.bold(),
        };
        let marker = if focused { "▸ " } else { "  " };
        let button = Span::styled(text, style);
        self.lines.push(Line::from(vec![
            Span::raw(marker),
            if focused { button.reversed() } else { button },
        ]));
    }

    /// Leaves the terminal cursor out (the panel is not focused).
    pub fn hide_cursor(&mut self) {
        self.cursor = None;
    }

    /// Draws the lines into `area`, scrolled so the focused control is
    /// visible (or, with nothing focused, so the end is).
    pub fn render(self, frame: &mut Frame, area: Rect) {
        let height = usize::from(area.height);
        let anchor = self.focus.unwrap_or(self.lines.len().saturating_sub(1));
        let offset = (anchor + 1).saturating_sub(height);
        let offset = if self.focus.is_none() {
            self.lines.len().saturating_sub(height)
        } else {
            offset
        };
        if let Some((row, column)) = self.cursor
            && row >= offset
            && row - offset < height
        {
            let column = column.min(usize::from(area.width).saturating_sub(1));
            frame.set_cursor_position(Position::new(
                area.x + column as u16,
                area.y + (row - offset) as u16,
            ));
        }
        frame.render_widget(Paragraph::new(self.lines).scroll((offset as u16, 0)), area);
    }
}

/// Splits `text` into rows of at most `width` characters, at spaces where
/// possible.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for paragraph in text.split('\n') {
        let mut row = String::new();
        for word in paragraph.split(' ') {
            let row_len = row.chars().count();
            let word_len = word.chars().count();
            if row_len > 0 && row_len + 1 + word_len > width {
                rows.push(std::mem::take(&mut row));
            }
            if !row.is_empty() {
                row.push(' ');
            }
            row.push_str(word);
            // Break words longer than a row (paths, fingerprints).
            while row.chars().count() > width {
                let head: String = row.chars().take(width).collect();
                row = row.chars().skip(width).collect();
                rows.push(head);
            }
        }
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_at_spaces_and_breaks_long_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("a\nb", 10), ["a", "b"]);
    }
}
