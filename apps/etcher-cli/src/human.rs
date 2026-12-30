//! Human-readable output: metadata summaries and a progress bar on stderr.

use etcher_core::{Event, EventSink, FlashPhase};
use etcher_drives::AssessedDrive;
use etcher_flash::FlashOutcome;
use etcher_image::{BalenaImage, PartitionType, Provisioning, SourceMetadata};
use indicatif::{ProgressBar, ProgressStyle};

/// The balenaOS details of an image (`etcher image inspect`).
pub fn print_balena(b: &BalenaImage) {
    println!(
        "balenaOS:    {}{}{}",
        b.device_type.as_deref().unwrap_or("unknown device type"),
        b.os_version
            .as_deref()
            .map(|v| format!(", {v}"))
            .unwrap_or_default(),
        if b.is_flasher { " (flasher)" } else { "" }
    );
    match &b.config {
        None => println!("config.json: none (supply one to migrate)"),
        Some(c) => {
            let fleet = match (c.fleet_name.as_deref(), c.fleet_id) {
                (Some(name), _) => format!("fleet {name}"),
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
    println!("Name:        {}", meta.name);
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
            let name = p.name.as_deref().unwrap_or("");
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
        println!("Version:     {v}");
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
            d.drive.description,
            statuses.join(", ")
        );
    }
    if hidden > 0 {
        println!("({hidden} system drive(s) hidden; use --all to show them.)");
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
