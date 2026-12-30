//! Strips control characters from a string that ultimately came from
//! outside Etcher's control — image metadata (`config.json` fields, a
//! partition name, the image's own file name), or a drive's self-reported
//! vendor/model string — before it reaches a terminal (the CLI's plain
//! `println!` output, or a TUI widget's text). Without this, such a string
//! could carry ANSI/VT100 escape sequences, or embedded newlines, letting
//! it spoof or garble what the user is told on exactly the screens (image
//! metadata, drive descriptions) whose job is to help them confirm they're
//! about to overwrite the right target.
use std::borrow::Cow;

pub fn sanitize(s: &str) -> Cow<'_, str> {
    if s.chars().any(char::is_control) {
        Cow::Owned(s.chars().filter(|c| !c.is_control()).collect())
    } else {
        Cow::Borrowed(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_plain_text_untouched() {
        assert_eq!(sanitize("Kingston DataTraveler"), "Kingston DataTraveler");
    }

    #[test]
    fn strips_escape_and_other_control_characters() {
        // The ESC byte itself is removed, which is what actually matters:
        // a terminal only interprets the rest of the sequence (ordinary,
        // printable characters) as an escape command when it's introduced
        // by a literal ESC byte. Left as plain text, it's ugly but inert.
        assert_eq!(
            sanitize("safe-looking\x1b[2J\x1b[Hdrive\r\n"),
            "safe-looking[2J[Hdrive"
        );
        assert_eq!(sanitize("a\0b"), "ab");
    }
}
