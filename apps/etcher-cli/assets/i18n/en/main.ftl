## Shared across modals.
common-cancel = Cancel
common-skip = Skip
common-ok = OK
common-privacy-policy = Privacy policy

## Confirm flash / confirm clone modals (`render_confirm_flash`/`render_confirm_clone`).
confirm-warning = WARNING!
confirm-change-target = Change target
confirm-yes-sure = Yes, I'm sure
confirm-large-drive-title = You are about to erase an unusually large drive
confirm-large-drive-cta = Are you sure the selected drive is not a storage drive?
confirm-clone-body = Clone { $source } ({ $size }) to { $dest }?
confirm-clone-erases-body = This erases everything currently on { $dest }.

## Confirm URL fetch modal (`render_confirm_url_fetch`), shown for a URL
## handed in from outside Etcher (the CLI's --image, or an etcher:// deep
## link) before it is fetched.
confirm-url-fetch-body = Etcher was asked to open a link to this address, with an { $method } request: { $url } Continue?
confirm-url-fetch-continue = Continue

## Update banner (`header`).
update-updating = Updating… { $status }
update-download-manually = Download manually
update-restart = Restart to update (v{ $version })
update-available = Update available (v{ $version })
update-failed = Update failed: { $message }

## Front screen step buttons.
step-flash-from-file = Flash from file
step-flash-from-url = Flash from URL
step-clone-drive = Clone drive
step-select-target = Select target
step-flash-now = Flash!
step-waiting-admin-approval = Waiting for administrator approval…
step-change = Change
step-drives-count = { $count } drives

## Flash-result screen.
result-flash-failed = Flash Failed.
result-flash-completed = Flash Completed!
result-clone-failed = Clone Failed.
result-clone-completed = Clone Completed!
result-successful-target = { $count ->
    [one] Successful target
   *[other] Successful targets
}
result-failed-target = { $count ->
    [one] Failed target
   *[other] Failed targets
}
result-flash-another = Flash another
result-clone-another = Clone another
result-effective-speed = Effective speed: { $speed } MB/s
result-effective-speed-unknown = Effective speed: — MB/s
result-eta = ETA: { $eta }

## "Use Image URL" modal.
url-modal-title = Use Image URL
url-hint-enter-valid-url = Enter a valid URL
url-authentication = Authentication
url-hint-username = Enter username
url-hint-password = Enter password
url-invalid = That's not a URL.


## Drive-picker modal (flash target / clone source / clone destination).
picker-select-target-title = Select target
picker-plug-target = Plug a target drive
picker-select-source-title = Select source
picker-plug-source = Plug a drive to clone from
picker-select-destination-title = Select destination
picker-plug-destination = Plug a destination drive
picker-system-drive-warning = Selecting your system drive is dangerous and will erase your drive!
picker-column-name = Name
picker-column-size = Size
picker-column-location = Location
picker-usbboot-mode = USB boot ROM mode
picker-usbboot-unsupported = Unsupported
picker-usbboot-boot = Boot
picker-save-to-file = Save to a file…
picker-hide-system-drives = Hide system drives
picker-show-hidden = Show { $count } hidden
picker-next = Next
picker-select-n = Select { $count }
picker-select-all = Select all
picker-select-drive = Select drive
picker-disk-images-filter = Disk images

## Settings modal.
settings-title = Settings
settings-error-reporting = Report crashes and anonymous usage to balena.io
settings-auto-update = Automatically check for updates
settings-trim-ext-partitions = Trim unallocated space on raw images (in ext-type partitions)
settings-trim-hover = Etcher always trims unallocated space on raw images; this isn't optional here.

## Error modal.
error-title = Error
error-generic = Something went wrong

## Telemetry consent modal.
telemetry-heading = Help improve Etcher?
telemetry-body = Etcher can send crash reports and anonymous usage counts (which front end, whether a flash succeeded) to balena.io. Off unless you say yes — change this anytime in Settings.
telemetry-no-thanks = No thanks
telemetry-enable = Enable

## Flash-progress phase labels.
phase-starting = Starting…
phase-decompressing = Decompressing…
phase-flashing = Flashing…
phase-verifying = Validating…
phase-finishing = Finishing…
phase-booting = Booting…
phase-checking = Checking…
phase-reading = Reading…

# The right-hand "efp.balena.io" promo panel (`EFP_CONTENT`, a compile-time
# `const` in gui/mod.rs) is deliberately left English-only in every locale:
# it's marketing copy this project added (real Etcher's own i18n never
# covered it — it's a live webview there, not translatable strings at all),
# and there is no human translation to convert the way there is for
# everything above. See docs/I18N.md.
