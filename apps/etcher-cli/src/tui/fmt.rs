//! Wording shared by the screens.

use etcher_image::{BalenaImage, ConfigSummary, Provisioning};

/// Decimal units, as drives are marketed (and as Etcher shows them).
pub fn bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `4m 05s left`, or nothing when unknown.
pub fn eta(seconds: Option<f64>) -> String {
    match seconds {
        Some(s) if s.is_finite() => {
            let s = s.max(0.0).round() as u64;
            format!("{}m {:02}s left", s / 60, s % 60)
        }
        _ => String::new(),
    }
}

/// One line about a config.json: which fleet, and how the device authenticates.
pub fn config(config: Option<&ConfigSummary>) -> String {
    let Some(c) = config else {
        return "none".into();
    };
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
    format!("{fleet}, {key}")
}

/// Device type and balenaOS version of an image, e.g. `raspberrypi5 · 2026.7.2`.
pub fn balena(image: &BalenaImage) -> String {
    [
        Some(
            image
                .device_type
                .as_deref()
                .unwrap_or("unknown device type"),
        ),
        image.os_version.as_deref(),
        image.is_flasher.then_some("flasher"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(31_914_983_424), "31.9 GB");
        assert_eq!(eta(Some(245.4)), "4m 05s left");
        assert_eq!(eta(None), "");
    }
}
