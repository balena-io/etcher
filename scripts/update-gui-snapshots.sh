#!/usr/bin/env bash
# Generates/updates the GUI pixel-snapshot references in
# apps/etcher-cli/tests/snapshots/ (see apps/etcher-cli/src/gui/pixel_tests.rs
# for what these are and why they need a real GPU, which this script can't
# provide if run in the Claude Code sandbox — run it from a real desktop).
#
# With no reference .png committed yet (the common first-pass case), the
# test harness fails each test on purpose — `egui_kittest` has nothing to
# diff against — but still writes `<name>.new.png` for review; once a
# reference exists, a real mismatch behaves the same way. So a nonzero
# cargo-test exit here is expected, not this script's own failure: it's
# --no-fail-fast'd so every screen gets its .new.png written even if an
# earlier one failed first, and this script checks for those files
# afterwards instead of cargo's exit code.
#
# Review each `.new.png` against a real Etcher screenshot at the same
# 800x480 window size before accepting anything. This script never
# auto-accepts.
set -uo pipefail
cd "$(dirname "$0")/.."

# --no-fail-fast is a `cargo test` flag: it must come before the `--`
# separator, not after it with the libtest flags that follow.
cargo test -p etcher-cli --features gui --bin etcher --no-fail-fast \
    -- --ignored gui::pixel_tests
cargo_status=$?

shopt -s nullglob
new_files=(apps/etcher-cli/tests/snapshots/*.new.png)
if [ ${#new_files[@]} -eq 0 ]; then
  if [ "$cargo_status" -eq 0 ]; then
    echo "No *.new.png produced — every snapshot already matched."
  else
    echo "cargo test failed (exit $cargo_status) and produced no *.new.png either —"
    echo "look at the test output above, this isn't a snapshot mismatch."
  fi
  exit 0
fi

echo
echo "Generated, not yet accepted:"
for f in "${new_files[@]}"; do
  echo "  $f"
done
echo
echo "Review each one against a real Etcher screenshot, then for each you accept:"
echo "  mv apps/etcher-cli/tests/snapshots/<name>.new.png apps/etcher-cli/tests/snapshots/<name>.png"
echo "  git add apps/etcher-cli/tests/snapshots/<name>.png"
echo "Never move/accept one you haven't looked at."
