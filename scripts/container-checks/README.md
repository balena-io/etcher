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
