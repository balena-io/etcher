#!/usr/bin/env bash
# Builds a Etcher release here and publishes it on GitHub with the gh CLI:
# the static Linux agents, the one-line migration script filled in for this
# release (scripts/migrate-to-balena.sh) and SHA256SUMS.
#
#   ./create_releases.sh [tag] [--no-build] [--dry-run] [--clobber]
#
#   tag         defaults to v<version> from Cargo.toml, e.g. v0.1.0
#   --no-build  reuse the agents already in dist/agents
#   --dry-run   build and fill in the files under dist/release; publish nothing
#   --clobber   replace the files of an existing release (its tag must be at
#               the current commit)
#
# The release is tagged at the current commit, which must be committed and
# pushed, so the published files match their tag. Needs Docker (for
# scripts/build-agents.sh) and gh logged in with write access to the repo.
set -euo pipefail
cd "$(dirname "$0")"

say() { printf '%s\n' "$*" >&2; }
die() {
    say "error: $*"
    exit 1
}
need() { command -v "$1" >/dev/null 2>&1 || die "this needs $1"; }

tag=
build=1
dry_run=
clobber=
for arg in "$@"; do
    case "$arg" in
        --no-build) build= ;;
        --dry-run) dry_run=1 ;;
        --clobber) clobber=1 ;;
        -h | --help)
            sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        -*) die "unknown option $arg (see --help)" ;;
        *)
            [ -z "$tag" ] || die "give one tag only"
            tag=$arg
            ;;
    esac
done
if [ -z "$tag" ]; then
    version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
    [ -n "$version" ] || die "cannot read the version from Cargo.toml"
    tag=v$version
fi

need git
exists=
if [ -n "$dry_run" ]; then
    repo=$(git remote get-url origin | sed -E 's#^(https://github\.com/|git@github\.com:)##; s#\.git$##')
else
    need gh
    [ -z "$(git status --porcelain)" ] ||
        die "there are uncommitted changes: commit them first, so the release matches its tag"
    gh auth status >/dev/null 2>&1 || die "gh is not logged in: run 'gh auth login'"
    repo=$(gh repo view --json nameWithOwner --jq .nameWithOwner)
    commit=$(git rev-parse HEAD)
    git fetch --quiet origin
    [ -n "$(git branch -r --contains "$commit")" ] ||
        die "commit ${commit:0:12} is not on GitHub yet: push it first"
    if gh release view "$tag" >/dev/null 2>&1; then
        [ -n "$clobber" ] ||
            die "release $tag already exists: pass --clobber to replace its files, or use a new tag"
        tagged=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}" | tail -n1 | cut -f1)
        [ "$tagged" = "$commit" ] ||
            die "tag $tag is at ${tagged:0:12}, not the current commit ${commit:0:12}: use a new tag"
        exists=1
    fi
fi

if [ -n "$build" ]; then
    say "Building the agents (Docker)…"
    scripts/build-agents.sh
fi
rm -rf dist/release
scripts/render-migrate-script.sh "$repo" "$tag" dist/agents dist/release

if [ -n "$dry_run" ]; then
    say "Dry run: release $tag for $repo is in dist/release; nothing was published."
    exit 0
fi

if [ -n "$exists" ]; then
    gh release upload "$tag" dist/release/* --clobber
else
    gh release create "$tag" --target "$commit" --title "Etcher $tag" --generate-notes dist/release/*
fi
say ""
say "Published https://github.com/$repo/releases/tag/$tag"
say "On the device:"
say "  curl -fsSL https://github.com/$repo/releases/latest/download/migrate-to-balena.sh \\"
say "    | sudo bash -s -- <balenaCloud user name> <API token> <fleet> --prepare-only"
