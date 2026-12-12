//! Choosing a file: images, `config.json`, SSH keys. Typing filters the
//! folder; a typed or pasted path (`~/Downloads/x.img`, `/tmp`) opens
//! directly with Enter.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph};

use super::{fmt, theme};

struct Entry {
    name: String,
    is_dir: bool,
    size: u64,
}

pub struct Browser {
    title: &'static str,
    dir: PathBuf,
    /// Files shown unless `show_all`; `None` shows every file.
    extensions: Option<&'static [&'static str]>,
    /// Whether a typed `http(s)://` or `etcher://` link is accepted here
    /// (only makes sense for picking an image, not `config.json`/a key).
    allow_url: bool,
    show_all: bool,
    entries: Vec<Entry>,
    filter: String,
    list: ListState,
    error: Option<String>,
}

pub enum Outcome {
    Open,
    Cancelled,
    Picked(PathBuf),
    /// A typed `http(s)://` or `etcher://` link, already unwrapped to its
    /// real `http(s)://` URL. Only returned when `allow_url` is set.
    PickedUrl(String),
}

impl Browser {
    pub fn new(
        title: &'static str,
        dir: PathBuf,
        extensions: Option<&'static [&'static str]>,
        allow_url: bool,
    ) -> Self {
        let mut browser = Self {
            title,
            dir: PathBuf::new(),
            extensions,
            allow_url,
            show_all: false,
            entries: Vec::new(),
            filter: String::new(),
            list: ListState::default(),
            error: None,
        };
        browser.enter(dir);
        browser
    }

    fn enter(&mut self, dir: PathBuf) {
        match std::fs::read_dir(&dir) {
            Ok(read) => {
                self.dir = dir;
                self.filter.clear();
                self.error = None;
                self.entries = read
                    .flatten()
                    .filter_map(|e| {
                        // Follow symlinks, so linked folders open.
                        let meta = std::fs::metadata(e.path()).ok()?;
                        Some(Entry {
                            name: e.file_name().to_string_lossy().into_owned(),
                            is_dir: meta.is_dir(),
                            size: meta.len(),
                        })
                    })
                    .collect();
                self.entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
                self.list.select(Some(0));
            }
            Err(e) => self.error = Some(format!("{}: {e}", dir.display())),
        }
    }

    /// Entries shown: `..`, then folders and matching files, narrowed by the filter.
    fn visible(&self) -> Vec<Option<&Entry>> {
        let typed_path = self.filter.contains(['/', '\\']) || self.filter.starts_with('~');
        let needle = self.filter.to_lowercase();
        // `..` only while not filtering, so Enter picks the first match.
        let parent = self
            .dir
            .parent()
            .filter(|_| self.filter.is_empty())
            .map(|_| None);
        parent
            .into_iter()
            .chain(
                self.entries
                    .iter()
                    .filter(|e| {
                        self.show_all || !e.name.starts_with('.') || needle.starts_with('.')
                    })
                    .filter(|e| e.is_dir || self.show_all || self.matches(&e.name))
                    .filter(|e| typed_path || e.name.to_lowercase().contains(&needle))
                    .map(Some),
            )
            .collect()
    }

    fn matches(&self, name: &str) -> bool {
        let Some(extensions) = self.extensions else {
            return true;
        };
        Path::new(name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .is_some_and(|e| extensions.contains(&e.as_str()))
    }

    /// The filter as a path, if it names something that exists.
    fn typed_path(&self) -> Option<PathBuf> {
        let typed = self.filter.trim();
        if typed.is_empty() {
            return None;
        }
        let path = match typed.strip_prefix('~') {
            Some(rest) => home()?.join(rest.trim_start_matches(['/', '\\'])),
            None => self.dir.join(typed),
        };
        path.exists().then_some(path)
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Outcome {
        let count = self.visible().len();
        let selected = self.list.selected().unwrap_or(0);
        match key.code {
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Up => self.list.select(Some(selected.saturating_sub(1))),
            KeyCode::Down => self
                .list
                .select(Some((selected + 1).min(count.saturating_sub(1)))),
            KeyCode::PageUp => self.list.select(Some(selected.saturating_sub(10))),
            KeyCode::PageDown => self
                .list
                .select(Some((selected + 10).min(count.saturating_sub(1)))),
            KeyCode::Home => self.list.select(Some(0)),
            KeyCode::End => self.list.select(Some(count.saturating_sub(1))),
            KeyCode::Tab => {
                self.show_all = !self.show_all;
                self.list.select(Some(0));
            }
            KeyCode::Left => self.up(),
            KeyCode::Backspace if self.filter.is_empty() => self.up(),
            KeyCode::Backspace => {
                self.filter.pop();
                self.list.select(Some(0));
            }
            KeyCode::Char(c) => {
                self.filter.push(c);
                self.list.select(Some(0));
            }
            KeyCode::Right | KeyCode::Enter => {
                // Not a URL (or an etcher:// link refused for not being
                // one): fall through to the path/list handling below.
                if key.code == KeyCode::Enter
                    && self.allow_url
                    && let Ok(etcher_image::SourceInput::Url(url)) =
                        etcher_image::resolve_source(self.filter.trim())
                {
                    return Outcome::PickedUrl(url);
                }
                if key.code == KeyCode::Enter
                    && let Some(path) = self.typed_path()
                {
                    if path.is_dir() {
                        self.enter(path);
                        return Outcome::Open;
                    }
                    return Outcome::Picked(path);
                }
                match self.visible().get(selected) {
                    Some(None) => self.up(),
                    Some(Some(e)) if e.is_dir => {
                        let dir = self.dir.join(&e.name);
                        self.enter(dir);
                    }
                    Some(Some(e)) if key.code == KeyCode::Enter => {
                        return Outcome::Picked(self.dir.join(&e.name));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Outcome::Open
    }

    fn up(&mut self) {
        if let Some(parent) = self.dir.parent() {
            let parent = parent.to_path_buf();
            self.enter(parent);
        }
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect) {
        let area = theme::centered(area, 80, 90);
        frame.render_widget(Clear, area);
        let block = Block::bordered()
            .title(format!(" {} ", self.title))
            .title_bottom(Line::from(
                " ↑↓ move · Enter open · ← up · Tab all files · Esc cancel ".dark_gray(),
            ));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let [path, filter, list] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Fill(1),
        ])
        .areas(inner);

        frame.render_widget(
            Paragraph::new(self.dir.display().to_string()).style(theme::MUTED),
            path,
        );
        let hint = if self.show_all {
            "all files"
        } else {
            "matching files"
        };
        let filter_line = match &self.error {
            Some(e) => Line::from(e.as_str().red()),
            None if self.filter.is_empty() => {
                Line::from(
                    format!(
                        "Type to filter or paste a path{} · showing {hint}",
                        if self.allow_url { " or URL" } else { "" }
                    )
                    .dark_gray(),
                )
            }
            None => Line::from(vec![
                Span::raw("› "),
                Span::raw(self.filter.as_str()).bold(),
            ]),
        };
        frame.render_widget(Paragraph::new(filter_line), filter);

        let items: Vec<ListItem<'static>> = self
            .visible()
            .into_iter()
            .map(|e| match e {
                None => ListItem::new("../"),
                Some(e) if e.is_dir => ListItem::new(format!("{}/", e.name)).style(theme::ACCENT),
                Some(e) => ListItem::new(Line::from(vec![
                    Span::raw(e.name.clone()),
                    Span::styled(format!("  {}", fmt::bytes(e.size)), theme::MUTED),
                ])),
            })
            .collect();
        let list_widget = List::new(items)
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
            .highlight_symbol("▸ ");
        frame.render_stateful_widget(list_widget, list, &mut self.list);
    }
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn filters_and_picks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("pi.img.xz"), b"x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.path().join(".hidden.img"), b"x").unwrap();
        let mut browser = Browser::new("t", dir.path().to_path_buf(), Some(&["img", "xz"]), true);
        let names = |b: &Browser| {
            b.visible()
                .iter()
                .map(|e| e.map_or("..".to_string(), |e| e.name.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&browser), ["..", "sub", "pi.img.xz"]);

        browser.on_key(key(KeyCode::Char('p')));
        assert_eq!(names(&browser), ["pi.img.xz"]);
        match browser.on_key(key(KeyCode::Enter)) {
            Outcome::Picked(path) => assert_eq!(path, dir.path().join("pi.img.xz")),
            _ => panic!("expected a pick"),
        }

        // A typed path opens directly.
        browser.on_key(key(KeyCode::Backspace));
        for c in "sub/".chars() {
            browser.on_key(key(KeyCode::Char(c)));
        }
        browser.on_key(key(KeyCode::Enter));
        assert_eq!(browser.dir, dir.path().join("sub"));
        browser.on_key(key(KeyCode::Backspace));
        assert_eq!(browser.dir, dir.path());
    }
}
