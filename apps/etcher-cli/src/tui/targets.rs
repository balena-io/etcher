//! Step 2: pick one or more USB drives to flash. Drives are polled in the
//! background, as Etcher does.

use std::time::Duration;

use etcher_core::EtcherError;
use etcher_drives::{AssessedDrive, Drive, ImageRequirements, Severity};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState};

use super::{Msg, Tx, fmt, theme};

// Etcher polls drivelist every second; two is plenty for a picker.
const DRIVE_POLL: Duration = Duration::from_secs(2);

/// What step 2 selected: one or more drives to flash (checked with Space).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Drives(Vec<String>),
}

/// A row of the list.
enum Row {
    Text(Line<'static>),
    Drive(usize),
}

impl Row {
    fn selectable(&self) -> bool {
        !matches!(self, Row::Text(_))
    }
}

pub enum Action {
    None,
    Select(Target),
    /// Space on a drive: flip its membership in the current drive selection,
    /// without advancing to the next step.
    ToggleDrive(String),
    Status(String),
}

pub struct Targets {
    drives: Option<Result<Vec<Drive>, String>>,
    assessed: Vec<AssessedDrive>,
    image: Option<ImageRequirements>,
    show_system: bool,
    /// Index into the selectable rows.
    cursor: usize,
}

impl Targets {
    pub fn new(tx: &Tx) -> Self {
        let tx = tx.clone();
        std::thread::spawn(move || {
            loop {
                if tx.send(Msg::Drives(etcher_drives::list())).is_err() {
                    return;
                }
                std::thread::sleep(DRIVE_POLL);
            }
        });
        Self {
            drives: None,
            assessed: Vec::new(),
            image: None,
            show_system: false,
            cursor: 0,
        }
    }

    /// Kept so `App::goto` doesn't need to special-case step 2: there is no
    /// background scan to kick off here (drives are already polled from
    /// `new`).
    pub fn start_scan(&mut self, _tx: &Tx) {}

    pub fn set_image(&mut self, image: Option<ImageRequirements>) {
        self.image = image;
        self.reassess();
    }

    pub fn on_drives(&mut self, drives: Result<Vec<Drive>, EtcherError>) {
        self.drives = Some(drives.map_err(|e| e.message));
        self.reassess();
    }

    fn reassess(&mut self) {
        let drives = match &self.drives {
            Some(Ok(drives)) => drives.clone(),
            _ => Vec::new(),
        };
        self.assessed = etcher_drives::assess(drives, self.image.as_ref());
    }

    pub fn drive(&self, device: &str) -> Option<&AssessedDrive> {
        self.assessed.iter().find(|d| d.drive.device == device)
    }

    /// Drops a selected drive that was unplugged or no longer suits the
    /// image. Like Etcher, picks the drive when nothing is selected and
    /// exactly one obviously safe drive is plugged in.
    pub fn reconcile(&self, target: &mut Option<Target>) {
        if self.drives.is_none() {
            return;
        }
        match target {
            Some(Target::Drives(devices)) => {
                devices.retain(|device| self.drive(device).is_some_and(|d| d.selectable));
                if devices.is_empty() {
                    *target = None;
                }
            }
            None => {
                let candidates: Vec<&AssessedDrive> = self
                    .assessed
                    .iter()
                    .filter(|d| !d.drive.is_system)
                    .collect();
                if let [only] = candidates.as_slice()
                    && only.selectable
                    && only.statuses.is_empty()
                {
                    *target = Some(Target::Drives(vec![only.drive.device.clone()]));
                }
            }
        }
    }

    /// Kept so `App`'s hint text doesn't need to special-case step 2: there
    /// is no text field here to be editing.
    pub fn editing(&self) -> bool {
        false
    }

    fn rows(&self, selected: Option<&Target>) -> Vec<Row> {
        let mut rows = Vec::new();
        let is_selected_drive = |d: &AssessedDrive| matches!(selected, Some(Target::Drives(devices)) if devices.contains(&d.drive.device));
        rows.push(Row::Text(Line::from(vec![
            "Drives".bold(),
            Span::styled("   space: select several · enter: continue", theme::MUTED),
        ])));
        match &self.drives {
            None => rows.push(Row::Text(Line::styled(
                "   Looking for drives…",
                theme::MUTED,
            ))),
            Some(Err(e)) => rows.push(Row::Text(Line::styled(format!("   {e}"), theme::ERROR))),
            Some(Ok(_)) => {
                let mut shown = 0;
                for (i, d) in self.assessed.iter().enumerate() {
                    if !d.drive.is_system || self.show_system || is_selected_drive(d) {
                        rows.push(Row::Drive(i));
                        shown += 1;
                    }
                }
                let hidden = self
                    .assessed
                    .iter()
                    .filter(|d| d.drive.is_system && !is_selected_drive(d))
                    .count();
                if shown == 0 {
                    rows.push(Row::Text(Line::styled(
                        "   No drives found. Plug in a target drive.",
                        theme::MUTED,
                    )));
                }
                if hidden > 0 {
                    rows.push(Row::Text(Line::styled(
                        if self.show_system {
                            "   s: hide system drives".to_string()
                        } else {
                            format!("   {hidden} system drive(s) hidden · s: show")
                        },
                        theme::MUTED,
                    )));
                }
            }
        }
        rows
    }

    /// Handles a key; the bool is false for keys the app should handle.
    pub fn on_key(&mut self, key: KeyEvent, selected: Option<&Target>, _tx: &Tx) -> (bool, Action) {
        let rows = self.rows(selected);
        let choices: Vec<&Row> = rows.iter().filter(|r| r.selectable()).collect();
        let current = choices.get(self.cursor.min(choices.len().saturating_sub(1)));
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.cursor = (self.cursor + 1).min(choices.len().saturating_sub(1))
            }
            KeyCode::Char('s') => self.show_system = !self.show_system,
            // Space on a drive toggles it into/out of the selection without
            // leaving step 2.
            KeyCode::Char(' ') if matches!(current, Some(Row::Drive(_))) => {
                let Some(Row::Drive(i)) = current else {
                    unreachable!()
                };
                let d = &self.assessed[*i];
                if !d.selectable {
                    return (true, Action::Status(unselectable_reason(d)));
                }
                return (true, Action::ToggleDrive(d.drive.device.clone()));
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let target = match current {
                    Some(Row::Drive(i)) => {
                        let d = &self.assessed[*i];
                        if !d.selectable {
                            return (true, Action::Status(unselectable_reason(d)));
                        }
                        // Enter confirms whatever Space has already checked,
                        // regardless of which row the cursor is on now. With
                        // nothing checked yet, it means "just this one" —
                        // the plain single-select flow, unchanged.
                        match selected {
                            Some(Target::Drives(devices)) if !devices.is_empty() => {
                                Target::Drives(devices.clone())
                            }
                            _ => Target::Drives(vec![d.drive.device.clone()]),
                        }
                    }
                    _ => return (true, Action::None),
                };
                return (true, Action::Select(target));
            }
            _ => return (false, Action::None),
        }
        (true, Action::None)
    }

    /// `focused`: the panel has the keyboard, so show the cursor and highlight.
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        selected: Option<&Target>,
        focused: bool,
    ) {
        let rows = self.rows(selected);
        let choice_rows: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selectable())
            .map(|(i, _)| i)
            .collect();
        self.cursor = self.cursor.min(choice_rows.len().saturating_sub(1));
        let items: Vec<ListItem> = rows
            .iter()
            .map(|row| match row {
                Row::Text(line) => ListItem::new(line.clone()),
                Row::Drive(i) => self.drive_item(&self.assessed[*i], selected),
            })
            .collect();
        let mut state = ListState::default();
        state.select(choice_rows.get(self.cursor).copied());
        frame.render_stateful_widget(
            List::new(items).highlight_style(if focused {
                theme::HIGHLIGHT
            } else {
                ratatui::style::Style::new()
            }),
            area,
            &mut state,
        );
    }

    fn drive_item(&self, d: &AssessedDrive, selected: Option<&Target>) -> ListItem<'static> {
        let chosen =
            matches!(selected, Some(Target::Drives(devices)) if devices.contains(&d.drive.device));
        let mut first = vec![
            Span::raw(if chosen { " [x] " } else { " [ ] " }),
            Span::raw(crate::sanitize::sanitize(&d.drive.description).into_owned()).bold(),
            Span::raw(format!("  {}", fmt::bytes(d.drive.size))),
        ];
        if !d.selectable {
            first = first.into_iter().map(|s| s.style(theme::MUTED)).collect();
        }
        let mut second = vec![Span::styled(
            format!(
                "   {}{}",
                d.drive.device,
                d.drive
                    .bus_type
                    .as_deref()
                    .map(|b| format!(" · {b}"))
                    .unwrap_or_default()
            ),
            theme::MUTED,
        )];
        for s in &d.statuses {
            let style = if s.severity == Severity::Error {
                theme::ERROR
            } else {
                theme::WARN
            };
            second.push(Span::styled(format!("  [{}]", s.label), style));
        }
        ListItem::new(vec![Line::from(first), Line::from(second)])
    }
}

fn unselectable_reason(d: &AssessedDrive) -> String {
    let why: Vec<&str> = d
        .statuses
        .iter()
        .filter(|s| s.severity == Severity::Error)
        .map(|s| s.label.as_str())
        .collect();
    format!("{} can't be used: {}.", d.drive.device, why.join(", "))
}
