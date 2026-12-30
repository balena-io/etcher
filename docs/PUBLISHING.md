# Publishing Etcher

For the actual release pipeline — building, signing, notarizing, and publishing to GitHub Releases on every merge — see [MAINTAINERS.md](MAINTAINERS.md). This document covers the handful of things that happen _around_ that pipeline, outside this repository.

## WinGet

[`winget.yml`](../.github/workflows/winget.yml) fires automatically when a GitHub release is published and submits the new `.msi` to the `Balena.Etcher` WinGet manifest ([`vedantmgoyal2009/winget-releaser`](https://github.com/vedantmgoyal2009/winget-releaser)). Nothing to do by hand for a normal release; see MAINTAINERS.md's "Dealing with a problematic release" if a bad release already reached it.
