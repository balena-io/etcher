# Container checks

Build and test Carver on Linux, and cross-check the Windows build, from any
machine with Docker. Each script runs inside a `rust:1-bookworm` container,
with the repository mounted read-only at `/src` and this folder at `/check`:

```sh
repo=$(pwd)   # the repository root
docker run --rm -v "$repo:/src:ro" -v "$repo/scripts/container-checks:/check:ro" \
    rust:1-bookworm /check/check.sh
```

| Script | What it does |
|---|---|
| `check.sh` | Linux: fmt, clippy (with and without the terminal UI), tests, real `lsblk`, a network scan, the Rust 1.88 minimum; Windows (MinGW cross): clippy and linking the test binaries |
| `check-windows.sh` | Windows-only cross clippy for every crate, with and without the terminal UI |
| `e2e.sh` | Real `etcher flash`/`etcher clone` against a `losetup`-backed loop device (`apps/etcher-cli/tests/e2e_linux_flash.rs`) — needs `--privileged`, see below |

`e2e.sh` needs `CAP_SYS_ADMIN` for `losetup`/`/dev/loop-control`, so run it
`--privileged` instead of the plain `docker run` above:

```sh
docker run --rm --privileged -v "$repo:/src:ro" -v "$repo/scripts/container-checks:/check:ro" \
    rust:1-bookworm /check/e2e.sh
```

A loop device is virtual, the same tier as the macOS e2e tests'
`hdiutil`-attached images (`apps/etcher-cli/tests/e2e_macos_flash.rs`): this
proves the privileged Linux code path works, not that a real USB stick does
— that still needs a real machine or a VM with USB passthrough.

**Loop devices are host-kernel state, not container state.** `losetup
--find`/`-d` inside the container attach and detach loop devices on the
*host* kernel (`--privileged` shares it), so if a run is killed before its
test's `Drop` can run `losetup -d`, the loop device stays attached on your
host afterwards, not just in the now-gone container. Check for leftovers
with `losetup -l` and detach any stray one from this run with `losetup -d
/dev/loopN`. **Never run `losetup -D`** ("detach all") to clean up — on a
host that also uses loop devices for other things (Ubuntu snaps commonly
do), it detaches those too.
