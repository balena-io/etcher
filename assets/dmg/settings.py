# dmgbuild (https://dmgbuild.readthedocs.io/) settings for Etcher's
# installer .dmg, used by .github/actions/publish/action.yml. dmgbuild
# writes the Finder window state (icon positions, background, window size)
# straight into a .DS_Store file instead of driving Finder over AppleScript
# — the same reason the old Electron pipeline's `electron-forge`
# `MakerDMG` (backed by `appdmg`) could run unattended on a CI runner with
# no one logged into the GUI, and why this can too.
#
# `app`, `icon` and `background` come from -D on the dmgbuild command line
# (see the action), not hardcoded here: the same settings file builds both
# architectures' dmgs in one job, each pointed at its own arch's
# "Etcher.app" (kept apart by parent directory, not by the bundle's own
# name — see the action's "Assemble Etcher.app" step), only the app path
# differs between them.
#
# Icon positions, window geometry and icon size are ported as-is from the
# old Electron MakerDMG config (forge.config.ts's `MakerDMG` options,
# before the Electron tree was removed):
#   background: './assets/dmg/background.png'
#   icon: './assets/icon.icns'
#   iconSize: 110
#   contents: [
#     { x: 140, y: 250, type: 'file', path: appPath },
#     { x: 404, y: 250, type: 'link', path: '/Applications' },
#   ]
#   additionalDMGOptions.window: { size: { width: 540, height: 425 },
#                                  position: { x: 400, y: 500 } }

import os.path

application = defines["app"]
appname = os.path.basename(application)

format = "UDZO"
files = [application]
symlinks = {"Applications": "/Applications"}

icon = defines["icon"]
background = defines["background"]
icon_size = 110

# ((x, y), (width, height)): the Finder window's own position and size on
# screen, same values as the old additionalDMGOptions.window.
window_rect = ((400, 500), (540, 425))

icon_locations = {
    appname: (140, 250),
    "Applications": (404, 250),
}
