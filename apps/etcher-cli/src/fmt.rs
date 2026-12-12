//! Wording shared across front ends, regardless of which are built in.

/// Decimal units, as drives are marketed (and as Etcher shows them).
#[cfg_attr(not(any(feature = "tui", feature = "gui")), allow(dead_code))]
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
