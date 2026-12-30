# Telemetry

Etcher can send crash reports and anonymous usage counts to balena.io, to help
find bugs and understand which platforms/paths actually get used. **Off by
default.** Nothing is ever sent unless you turn it on.

## Asking, once

The first time you run any of the three front ends, it asks: the CLI and
TUI print the question to the terminal (`y`/`N`); the GUI shows it as a
dialog, since it may have no console at all. Whichever one you answer
first decides it for all three — they share one setting (one config
file) — and none of them ever ask again. Exactly one exception: an
agent/script invocation (`--json`) is never asked (there's nothing to ask
over stdin/a dialog when something else is driving the process), and is
treated as accepted if nothing else already decided it, so it isn't left
undecided and nagging forever either.

## Turning it on or off

- GUI: the gear icon → Settings → "Report crashes and anonymous usage to balena.io".
- CLI/TUI (no settings screen there): `etcher telemetry on`, `etcher
  telemetry off`, `etcher telemetry status`. Any of these three front ends
  controls the same shared setting.
- `--telemetry on`/`--telemetry off` (any command, any front end): answers
  the consent question non-interactively, without waiting to be asked —
  for a first scripted run, a provisioning step, or just skipping the
  prompt.
- `ETCHER_TELEMETRY_CONSENT=on`/`=off`: the env var equivalent of
  `--telemetry`, for a script that would rather not add a flag.
- `DO_NOT_TRACK` (any value other than `0`) or `ETCHER_TELEMETRY=0` always
  forces it off for that one run, regardless of the setting above — for
  CI, scripts, or anyone who sets `DO_NOT_TRACK` globally and expects every
  tool to respect it. Unlike `--telemetry`/`ETCHER_TELEMETRY_CONSENT`, this
  doesn't answer the consent question or change the persisted setting —
  the next run without it reverts to whatever was actually decided.

A plain `cargo build` (anything that isn't an official release) never
sends anything at all, even with the setting on: both destinations below
are baked in at compile time by the release build only (see below), and
there is nothing to send without them.

**Two different destinations, not one:** crash reports go to balena's
existing Sentry project; usage counts go to balena's Amplitude proxy
instead. They were split up this way because Sentry's per-project event
quota is sized for crash volume, not one event per flash/clone/boot
attempt — Etcher's real usage volume would burn through it almost
immediately if usage counts went there too.

## What's sent, when it's on

- **Crash reports** (to Sentry): if Etcher panics, the panic message and
  its `file:line`, with every `/`- or `\`-containing path-like token
  replaced by `[PATH]`.
- **Usage counts** (to the Amplitude proxy): a small, fixed set of events —
  the app starting (which front end), a flash finishing (outcome, file vs.
  URL, how many targets, whether verification was on), a clone finishing,
  a Compute Module USB boot finishing. Nothing else is tracked. Amplitude's
  protocol requires a `device_id` on every event; this is a random id
  generated fresh each time Etcher starts and never written to disk, so it
  identifies one *run*, not one *machine* — it is not a persistent install
  id (see below).
- **Fields on every event:** OS, CPU architecture, Etcher's own version.

## What's never sent

- A file or image path/name, or a URL (not even a redacted one).
- A drive's model, serial number, or any other hardware identifier.
- The machine's hostname.
- An IP address or derived location *in the event body* — neither client
  ever sets an `ip`/location field. This is not the same as "balena never
  sees your IP": like any HTTP request, the connection itself reaches
  Sentry's and the Amplitude proxy's servers from your real IP address,
  which either one could in principle log or use to look up a rough
  location server-side, same as any other network request you make. Ask
  balena to confirm whether IP/location stripping is turned on at the
  Amplitude-project level if that distinction matters to you.
- Any human-written error message (`EtcherError`'s own text often embeds a
  path) — only a stable error-code name (e.g. `Unreachable`) ever rides
  along with a failed flash.
- Anything that identifies you across sessions beyond a single process's
  lifetime: there is no install id, account id, or similar persisted
  anywhere. This means balena can count *events* (or, for usage counts,
  *runs*), not *users* — two sessions from the same machine look
  unrelated.

## How it's sent

Two small, hand-written HTTP clients, no vendor SDK, so nothing is
attached automatically beyond what's listed above:

- `apps/etcher-cli/src/telemetry/client.rs` builds Sentry's "envelope"
  format directly and POSTs it, for crash reports only.
- `apps/etcher-cli/src/telemetry/amplitude.rs` POSTs Amplitude's "HTTP API
  V2" batch-upload shape (`{"api_key": ..., "events": [...]}`) to the
  configured proxy URL, for usage counts only.

Sending never blocks normal use: both go out on a short-lived background
thread with a short timeout, and any failure (no network, a timeout, a bad
response) is silently dropped. A short-lived command (`etcher flash`,
`etcher clone`) waits up to 2 seconds for outstanding sends to finish
before exiting, so a usage event isn't lost just because the process ends
before its background thread gets scheduled.

See balena's [privacy policy](https://www.balena.io/privacy-policy) for
how any of this is retained and handled once it reaches balena.io.

## For maintainers: enabling this in a release build

Three literal values, all reused as-is from the old Electron app, none of
them GitHub secrets:

- `ETCHER_SENTRY_DSN` — the same Sentry DSN the old app's own publish step
  hardcoded as `SENTRY_TOKEN` (a publishable client key, not something that
  needs protecting as a true secret). Reused by the user's own instruction
  (2026-12-30) rather than standing up a separate project, so Rust-rewrite
  crash reports land in the same Sentry project as the old app's — Sentry's
  own `release`/`environment` tags (this build's version, e.g. `3.x`, vs.
  the old app's) are what tells them apart there.
- `ETCHER_ANALYTICS_URL`/`ETCHER_ANALYTICS_PROJECT` — by the user's own
  instruction (2026-12-29: use the same secrets as the old Etcher) —
  `.github/actions/publish/action.yml` hardcodes
  `ETCHER_ANALYTICS_URL=https://data.balena-cloud.com/amplitude/2/httpapi`
  and `ETCHER_ANALYTICS_PROJECT=balena-etcher`, exactly matching the old
  app's own hardcoded `AMPLITUDE_TOKEN: 'balena-etcher'` and its
  `lib/gui/app/modules/analytics.ts`'s literal `endpoint:
  'data.balena-cloud.com'` — neither was ever a real secret there either.

`.github/actions/publish/action.yml` passes all three through as
build-time environment variables, which `apps/etcher-cli/src/telemetry/
mod.rs` and `amplitude.rs` read with `option_env!` at compile time. A plain
`cargo build` outside that workflow never sets any of these, so dev builds
still behave exactly like before: neither destination compiles in, and
nothing can actually send anywhere.
