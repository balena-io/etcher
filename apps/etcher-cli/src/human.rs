//! Human-readable output: metadata summaries and a progress bar on stderr.

use etcher_core::{Event, EventSink, FlashPhase, LogLevel, StageState};
use etcher_drives::AssessedDrive;
use etcher_flash::FlashOutcome;
use etcher_image::{BalenaImage, PartitionType, Provisioning, SourceMetadata};
use indicatif::{ProgressBar, ProgressStyle};

use crate::sanitize::sanitize;

/// The balenaOS details of an image (`etcher image inspect`).
pub fn print_balena(b: &BalenaImage) {
    println!(
        "balenaOS:    {}{}{}",
        b.device_type
            .as_deref()
            .map(sanitize)
            .unwrap_or("unknown device type".into()),
        b.os_version
            .as_deref()
            .map(|v| format!(", {}", sanitize(v)))
            .unwrap_or_default(),
        if b.is_flasher { " (flasher)" } else { "" }
    );
    match &b.config {
        None => println!("config.json: none"),
        Some(c) => {
            let fleet = match (c.fleet_name.as_deref(), c.fleet_id) {
                (Some(name), _) => format!("fleet {}", sanitize(name)),
                (None, Some(id)) => format!("fleet {id}"),
                (None, None) => "no fleet".into(),
            };
            let key = match c.provisioning {
                Provisioning::ProvisioningKey => "provisioning key",
                Provisioning::DeviceKey => "pre-registered device",
                Provisioning::None => "no key",
            };
            println!("config.json: {fleet}, {key}");
        }
    }
}

pub fn print_metadata(meta: &SourceMetadata) {
    println!("Name:        {}", sanitize(&meta.name));
    match meta.size {
        Some(size) => println!(
            "Size:        {}{}",
            indicatif::HumanBytes(size),
            if meta.is_size_estimated {
                " (estimated)"
            } else {
                ""
            }
        ),
        None => println!("Size:        unknown"),
    }
    if meta.is_compressed {
        let formats: Vec<String> = meta
            .formats
            .iter()
            .map(|f| format!("{f:?}").to_lowercase())
            .collect();
        println!("Format:      {}", formats.join(" > "));
        if let Some(c) = meta.compressed_size {
            println!("Compressed:  {}", indicatif::HumanBytes(c));
        }
    } else {
        println!("Format:      raw");
    }
    if let Some(table) = &meta.partition_table {
        println!("Partitions:  {:?}", table.kind);
        for p in &table.partitions {
            let kind = match &p.kind {
                PartitionType::Mbr(t) => format!("0x{t:02x}"),
                PartitionType::Gpt(guid) => guid.clone(),
            };
            let name = p.name.as_deref().map(sanitize).unwrap_or_default();
            println!(
                "  {:>2}  offset {:>12}  size {:>10}  {kind} {name}",
                p.index,
                p.offset,
                indicatif::HumanBytes(p.size).to_string()
            );
        }
    }
    if let Some(m) = &meta.manifest
        && let Some(v) = &m.version
    {
        println!("Version:     {}", sanitize(v));
    }
    if let Some(mapped) = meta.blockmapped_size {
        println!("Mapped:      {} (bmap)", indicatif::HumanBytes(mapped));
    }
}

pub fn print_drives(drives: &[AssessedDrive], hidden: usize) {
    if drives.is_empty() {
        println!("No drives found. Plug a target drive.");
    }
    for d in drives {
        let statuses: Vec<&str> = d.statuses.iter().map(|s| s.label.as_str()).collect();
        println!(
            "{:<14} {:>10}  {:<32} {}",
            d.drive.device,
            indicatif::HumanBytes(d.drive.size).to_string(),
            sanitize(&d.drive.description),
            statuses.join(", ")
        );
    }
    if hidden > 0 {
        println!("({hidden} system drive(s) hidden; use --all to show them.)");
    }
}

#[cfg(feature = "usbboot")]
pub fn print_usbboot_entries(entries: &[crate::usbboot::UsbbootEntry]) {
    for e in entries {
        let note = if e.supported {
            ""
        } else {
            " (detected, but not supported by usbboot yet)"
        };
        println!("{:<24} {}{}", e.id, e.soc, note);
    }
}

pub struct ProgressSink {
    bar: ProgressBar,
}

impl ProgressSink {
    pub fn new(name: String) -> Self {
        let bar = ProgressBar::new(0);
        bar.set_style(
            ProgressStyle::with_template(
                "{msg:12} [{bar:40}] {percent:>3}% {bytes}/{total_bytes} {bytes_per_sec} eta {eta}",
            )
            .expect("valid template")
            .progress_chars("=> "),
        );
        bar.set_message("Flashing");
        bar.println(format!("Writing {name}"));
        Self { bar }
    }

    pub fn finish(&self, outcome: &FlashOutcome) {
        self.bar.finish_and_clear();
        for name in &outcome.successful {
            eprintln!("✔ {name}");
        }
        for (name, err) in &outcome.failed {
            eprintln!("✘ {name}: {}", err.message);
        }
        eprintln!(
            "{} written, checksum xxh3:{}",
            indicatif::HumanBytes(outcome.bytes_written),
            outcome.checksum
        );
    }
}

impl EventSink for ProgressSink {
    fn emit(&self, event: Event) {
        match event {
            Event::Progress(p) => {
                let total = p.size.unwrap_or(p.position.max(1));
                if self.bar.length() != Some(total) {
                    self.bar.set_length(total);
                }
                if p.phase == FlashPhase::Verifying && self.bar.message() != "Verifying" {
                    self.bar.set_message("Verifying");
                    self.bar.reset_eta();
                }
                self.bar.set_position(p.position);
            }
            Event::DestinationFailed { destination, error } => {
                self.bar
                    .println(format!("✘ {destination}: {}", error.message));
            }
            Event::Log { message, .. } => self.bar.println(message),
            _ => {}
        }
    }
}

/// Human output: one line per stage, a progress bar while uploading. Used by
/// `run_flash`'s URL-download path.
pub(crate) struct StagePrinter {
    bar: ProgressBar,
    last: std::sync::Mutex<Option<(String, StageState)>>,
}

impl StagePrinter {
    pub(crate) fn new() -> Self {
        let bar = ProgressBar::hidden();
        bar.set_style(
            ProgressStyle::with_template(
                "  {bar:30} {bytes}/{total_bytes} {bytes_per_sec} eta {eta}",
            )
            .expect("valid template")
            .progress_chars("=> "),
        );
        Self {
            bar,
            last: std::sync::Mutex::new(None),
        }
    }
}

impl EventSink for StagePrinter {
    fn emit(&self, event: Event) {
        let stage = match event {
            Event::StageChanged(stage) => stage,
            Event::Log {
                level: LogLevel::Warn | LogLevel::Error,
                message,
            } => {
                self.bar.suspend(|| eprintln!("⚠ {message}"));
                return;
            }
            _ => return,
        };
        if let (Some(done), Some(total)) = (stage.bytes_done, stage.bytes_total) {
            if self.bar.is_hidden() {
                self.bar
                    .set_draw_target(indicatif::ProgressDrawTarget::stderr());
            }
            self.bar.set_length(total);
            self.bar.set_position(done);
            return;
        }
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() == Some(&(stage.title.clone(), stage.state)) {
            return;
        }
        *last = Some((stage.title.clone(), stage.state));
        let mark = match stage.state {
            StageState::Active => "…",
            StageState::Done => "✔",
            StageState::Failed => "✘",
            StageState::Stalled => "⚠",
            StageState::ExpectedDisconnect => "⇢",
            _ => "·",
        };
        if self.bar.is_hidden() {
            eprintln!("{mark} {}", stage.title);
            return;
        }
        if matches!(stage.state, StageState::Done | StageState::Failed) {
            // The upload is over: put the bar away so later lines print plainly.
            self.bar.finish_and_clear();
            self.bar
                .set_draw_target(indicatif::ProgressDrawTarget::hidden());
            eprintln!("{mark} {}", stage.title);
        } else {
            self.bar.println(format!("{mark} {}", stage.title));
        }
    }
}
