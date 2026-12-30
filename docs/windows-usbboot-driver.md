# Windows: the usbboot WinUSB driver

To boot a Raspberry Pi Compute Module over USB (`etcher usbboot`, or the
**Boot** link in the drive picker), Etcher has to talk to the module's
boot ROM directly. On Windows that needs the WinUSB driver bound to the
device. Windows has no driver for it out of the box, so the first time you
boot one, Etcher installs one. This page says exactly what that changes on
your machine, what the security trade-off is, and how to undo it.

The implementation is `crates/etcher-usbboot/src/windows_driver.rs` (the
installer) and `crates/etcher-usbboot/build.rs` (how a release build gets
a signed package to install).

Verified end-to-end on real CM4 hardware (2026-12-29, pre-release build):
no driver bound → one UAC prompt, no separate publisher-consent dialog →
booted to a mass-storage drive. An earlier design (a fresh, per-machine,
self-signed certificate — see
[below](#compared-with-the-original-self-signed-design)) was verified on
real CM4 hardware on 2026-12-28; this page describes its replacement,
which reuses balena's own release-signing certificate instead of minting
one per machine.

## When it happens

- Only when you boot a Compute Module yourself: `etcher usbboot`,
  `etcher flash`/`clone` with a `usbboot:` target, or the GUI's **Boot**
  link. Etcher first checks whether a WinUSB driver is already bound; if
  one is (for example from Zadig or an earlier Etcher), nothing is
  installed.
- Never on its own: background device scanning and `--auto-boot-usbboot`
  never install a driver. They report a missing driver as an error that
  tells you to boot the device explicitly.
- Windows shows one administrator (UAC) prompt to relaunch Etcher
  elevated. Saying no cancels the boot and changes nothing. No separate
  publisher-consent dialog appears for the package itself (confirmed on
  real hardware): the certificate chains to a public root Windows already
  trusts, and that alone was enough for a silent install, with nothing
  added to `TrustedPublisher`.

## What it changes on the machine

| Change | Where | Lasts |
| --- | --- | --- |
| A driver package, `raspberrypi_usbboot.inf` (provider "balena"), covering USB `VID_0A5C` with `PID_2763`, `2764`, `2711`, `2712` | Driver store (`oemNN.inf`) | Until removed |
| A working folder under `%ProgramData%` holding a copy of the package while it installs | `%ProgramData%\balena-etcher-usbboot-driver-<id>` | Deleted at the end of the install |

Nothing is added to any certificate store. The package contains no code:
it is one INF file that tells Windows to use its own `winusb.sys`, which
is already present and signed by Microsoft (`Include = winusb.inf`,
`Needs = WINUSB.NT`), plus a catalog (`.cat`) that signs that INF.

## Why this package needs no new trust at all

balena already code-signs `etcher.exe` and its `.msi` installer during
release, with a certificate from DigiCert (`.github/actions/publish/action.yml`,
via `smctl`/`signtool`). That certificate chains to a public root Windows
already trusts. The release pipeline now reuses it for the usbboot driver
catalog too: on every release, it builds the unsigned catalog
(`etcher_usbboot::write_unsigned_catalog`, via a small example binary),
signs it with the same certificate (timestamped, so the signature keeps
being valid after the certificate itself eventually expires), and bakes
the signed pair into the `etcher-usbboot` crate at compile time
(`ETCHER_USBBOOT_DRIVER_DIR` → `build.rs` → `include_bytes!`). A
locally-built, non-release binary has no package to install at all, and
says so plainly rather than falling back to something unsigned.

This is deliberately *not* the same trust question as signing `etcher.exe`
itself. A real, CA-issued certificate chaining to a trusted root is not,
on its own, documented as sufficient for Windows' kernel-mode
driver-catalog check: Microsoft's own guidance points to
`LocalMachine\TrustedPublisher`, a separate allowlist, for a non-WHQL
third-party driver catalog like this one. Etcher's release certificate is
**not** added to that store. The tradeoff that was chosen instead:

- **Not done:** writing balena's certificate into `TrustedPublisher` (or
  any trust store). That certificate is live, shared, and already used
  for something else (`etcher.exe`/`.msi`); `TrustedPublisher` is read by
  more than PnP driver installs (for example PowerShell's `AllSigned`
  policy), so adding it there would be a standing, broader grant for a
  certificate that isn't single-use or per-machine the way the original
  design's was.
- **Confirmed instead:** installing a catalog signed with a certificate
  that chains to a public root, but isn't in `TrustedPublisher`, succeeds
  silently — no publisher-consent dialog, no hard install failure.
  Verified from the actual elevated-and-hidden child process this runs
  from, not just a foreground test.

## Threat model

**What is protected.** Nothing new. This design adds no certificate to any
trust store, so it grants no new standing trust to anything. The only
change on the machine is the one driver package itself.

**Who could abuse it.** Nobody gains anything they didn't already have.
balena's release-signing certificate and the process that uses it
(DigiCert Signing Manager, gated by CI secrets) are unchanged by this —
they already sign `etcher.exe` and the `.msi`; this just adds one more,
narrowly-scoped kind of file (a WinUSB driver catalog covering exactly
four Raspberry Pi product ids) to what that certificate is used to sign
during release.

**What is not affected.** `winusb.sys` and the rest of Windows stay
Microsoft-signed. Secure Boot, kernel-mode code signing policy and HVCI
are unchanged. No certificate is added anywhere, so nothing this design
does changes what the machine trusts going forward.

### Residual risks

1. **The working folder's permissions.** The elevated install writes its
   copy of the (already-signed) package to a freshly created, high-entropy
   folder under `%ProgramData%`, using `create_new` on every file so a
   pre-planted symlink/junction at that exact path fails the write instead
   of being written through. This assumes `%ProgramData%`'s default ACL
   doesn't let a standard user write new entries directly under it; if
   that is ever found not to hold on some configuration, this needs a
   hand-set DACL instead of relying on inheritance (see `icacls
   %ProgramData%`).
2. **Any program can then use the device.** Once WinUSB is bound, any
   program running as any user can open the Compute Module's boot ROM.
   That is the point of the driver, and the same as with Zadig.
3. **This result could change.** No publisher-consent dialog appeared on
   the machine this was verified on; Windows' own documented rules for
   when it does show one aren't precise enough to rule out some other
   configuration (a stricter Group Policy, a different Windows edition or
   version) showing one. If that happens somewhere, it is a UAC-style
   prompt the user can accept — not a hard failure — so booting still
   works, just with one more click.

### Compared with the original self-signed design

An earlier version of this installer generated a fresh 2048-bit RSA key
and a self-signed, restricted certificate (`CA=false`, code-signing-only)
on every machine it ran on, added that one certificate to
`LocalMachine\Root` and `LocalMachine\TrustedPublisher`, signed the
catalog with it, installed the package, then destroyed the key (the same
technique Zadig/`libwdi` use). That design was verified end-to-end on real
CM4 hardware on 2026-12-28. It worked, but left a new trusted certificate
behind on every machine that ever ran it, however narrowly scoped and
however dead its key. Reusing balena's one release certificate instead
avoids that entirely, and was itself verified end-to-end on real CM4
hardware the next day (2026-12-29).

## Checking what is installed

Run in an **administrator** PowerShell:

```powershell
Get-WindowsDriver -Online | Where-Object OriginalFileName -like '*\raspberrypi_usbboot.inf' | Select-Object Driver, ProviderName, Version
```

## Removing it

Run in an **administrator** PowerShell. Removing the driver means Etcher
will ask to install it again the next time you boot a Compute Module.
Unplug the Compute Module first.

```powershell
Get-WindowsDriver -Online | Where-Object OriginalFileName -like '*\raspberrypi_usbboot.inf' | ForEach-Object { pnputil /delete-driver $_.Driver /uninstall /force }
```

If your machine still has a certificate left behind by the earlier
self-signed design (any build from before 2026-12-28), remove those too:

```powershell
Get-ChildItem Cert:\LocalMachine\Root, Cert:\LocalMachine\TrustedPublisher | Where-Object Subject -like 'CN=balena-etcher usbboot driver *' | Remove-Item
```
