//! Opening or writing a file at a path a local attacker might have been
//! able to predict — a fixed or timestamp-derived name in a shared
//! directory such the OS temp directory — without ever being tricked into
//! following a symlink planted there first. Every Etcher front end that
//! touches such a path (a log, a cache file, a settings file, a
//! flash-to-file destination) goes through this module instead of a plain
//! `std::fs`/`OpenOptions` call, so the same guard applies everywhere
//! rather than being reimplemented, and possibly forgotten, at each call
//! site.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

/// Opens `path` for appending (as a log is), creating it if it doesn't
/// exist yet, but refusing to follow an existing symlink there: a local
/// attacker who plants one ahead of time gets an error instead of making
/// this process write through it to an arbitrary target.
pub fn open_append_no_follow(path: &Path) -> io::Result<File> {
    open_no_follow(path, OpenOptions::new().append(true).create(true))
}

/// Creates or truncates `path` for writing (a flash-to-file destination),
/// refusing to follow an existing symlink there.
pub fn create_truncate_no_follow(path: &Path) -> io::Result<File> {
    open_no_follow(
        path,
        OpenOptions::new()
            .read(true)
            .write(true)
            .truncate(true)
            .create(true),
    )
}

#[cfg(unix)]
fn open_no_follow(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    options.custom_flags(libc::O_NOFOLLOW).open(path)
}

#[cfg(windows)]
fn open_no_follow(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    // `std` has no `O_NOFOLLOW`-equivalent open flag on Windows, so this is
    // best-effort: reject a pre-existing reparse point (symlink or
    // junction) by name right before opening, which still leaves a narrow
    // window between the check and the open. Creating a filesystem symlink
    // on Windows normally needs an elevated/Developer-Mode privilege a
    // same-level local attacker (this module's whole threat model) doesn't
    // have, unlike Unix, which is why the remaining race is accepted here.
    if is_symlink(path) {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            "refusing to follow a symlink",
        ));
    }
    options.open(path)
}

#[cfg(windows)]
fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Reads `path` as a UTF-8 string, refusing to follow an existing symlink
/// there (same guard as [`open_append_no_follow`], read-only).
pub fn read_to_string_no_follow(path: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut file = open_no_follow(path, OpenOptions::new().read(true))?;
    let mut data = String::new();
    file.read_to_string(&mut data)?;
    Ok(data)
}

/// Writes `data` to `path` without ever writing through a symlink planted
/// there: creates a randomly-named sibling file in the same directory
/// (exclusively, so two concurrent writers can't collide), writes `data`
/// to it, and atomically renames it into place. `rename` replaces whatever
/// was at `path` — including a symlink — as a single directory-entry swap;
/// it is never opened, so a planted symlink is simply discarded, not
/// followed. `path`'s parent directory must already exist.
pub fn write_atomic_no_follow(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    let tmp = dir.join(format!(".{name}.{}.tmp", random_hex(8)?));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    match result {
        Ok(()) => fs::rename(&tmp, path).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        }),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn random_hex(bytes: usize) -> io::Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf)
        .map_err(|e| io::Error::other(format!("no secure random numbers: {e}")))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// An 8-byte random hex string, for a caller building an unguessable
/// filename component (not itself a secret — the actual protection against
/// a planted symlink is still [`open_append_no_follow`]/
/// [`create_truncate_no_follow`]'s `O_NOFOLLOW`; this just keeps an
/// attacker from pre-planting one at the exact path in the first place).
/// Falls back to a process-id/time-based value on the practically-never
/// case that a secure random source is unavailable, rather than making a
/// log path fail to open at all over it.
pub fn random_file_suffix() -> String {
    random_hex(8).unwrap_or_else(|_| {
        format!(
            "{:x}-{:x}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_then_read_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.json");
        write_atomic_no_follow(&path, b"hello").unwrap();
        assert_eq!(read_to_string_no_follow(&path).unwrap(), "hello");
        // Overwriting an existing file works too.
        write_atomic_no_follow(&path, b"world").unwrap();
        assert_eq!(read_to_string_no_follow(&path).unwrap(), "world");
    }

    #[test]
    fn append_creates_and_appends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.txt");
        {
            use std::io::Write;
            open_append_no_follow(&path)
                .unwrap()
                .write_all(b"a")
                .unwrap();
        }
        {
            use std::io::Write;
            open_append_no_follow(&path)
                .unwrap()
                .write_all(b"b")
                .unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ab");
    }

    #[test]
    fn create_truncate_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.bin");
        std::fs::write(&path, b"old contents").unwrap();
        {
            use std::io::Write;
            create_truncate_no_follow(&path)
                .unwrap()
                .write_all(b"new")
                .unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_to_follow_a_planted_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real_target = dir.path().join("attacker-owned");
        let planted = dir.path().join("predictable-name");
        std::os::unix::fs::symlink(&real_target, &planted).unwrap();

        assert!(open_append_no_follow(&planted).is_err());
        assert!(create_truncate_no_follow(&planted).is_err());
        assert!(read_to_string_no_follow(&planted).is_err());
        assert!(!real_target.exists());

        // write_atomic_no_follow never opens `path` at all: it replaces the
        // symlink itself via `rename`, so it succeeds without ever
        // touching `real_target`.
        write_atomic_no_follow(&planted, b"data").unwrap();
        assert!(!real_target.exists());
        assert_eq!(std::fs::read_to_string(&planted).unwrap(), "data");
    }
}
