Etcher User Documentation
=========================

This document contains how-tos and FAQs oriented to Etcher users.

Config
------

The native GUI persists one setting — whether it checks for updates on startup — to a small `config.json`: `~/Library/Application Support/Etcher/config.json` on macOS, `%APPDATA%\Etcher\config.json` on Windows, `$XDG_CONFIG_HOME/etcher/config.json` (or `~/.config/etcher/config.json`) on Linux. Toggle it from the GUI's Settings panel (gear icon), or edit the file directly. There is no other persisted configuration: the terminal UI and the one-shot CLI commands have no settings file of their own, and the `ETCHER_DISABLE_UPDATE_CHECK` environment variable overrides this setting on every front end without touching the file.

Why is my drive not bootable?
-----------------------------

Etcher copies images to drives byte by byte, without doing any transformation to the final device, which means images that require special treatment to be made bootable, like Windows images, will not work out of the box. In these cases, the general advice is to use software specific to those kind of images, usually available from the image publishers themselves.

Images known to require special treatment:

- Microsoft Windows (use [Windows USB/DVD Download Tool][windows-usb-tool], [Rufus][rufus], or [WoeUSB][woeusb]).

- Windows 10 IoT (use the [Windows 10 IoT Core Dashboard][windows-iot-dashboard])

How can I configure persistent storage?
---------------------------------------

Some programs, usually oriented at making GNU/Linux live USB drives, include an option to set persistent storage. This is currently not supported by Etcher, so if you require this functionality, we advise to fallback to [UNetbootin][unetbootin].

Deactivate desktop shortcut prompt on GNU/Linux
-----------------------------------------------

This is a feature provided by [AppImages][appimage], where the application prompts the user to automatically register a desktop shortcut to easily access the application.

To deactivate this feature, `touch` any of the files listed below:

- `$HOME/.local/share/appimagekit/no_desktopintegration`
- `/usr/share/appimagekit/no_desktopintegration`
- `/etc/appimagekit/no_desktopintegration`

Alternatively, set the `SKIP` environment variable before executing the AppImage:

```sh
SKIP=1 ./Etcher-<version>-x64.AppImage
```

Flashing Ubuntu ISOs
--------------------

Ubuntu images (and potentially some other related GNU/Linux distributions) have a peculiar format that allows the image to boot without any further modification from both CDs and USB drives.

A consequence of this enhancement is that some programs, like `parted` get confused about the drive's format and partition table, printing warnings such as:

> /dev/xxx contains GPT signatures, indicating that it has a GPT table. However, it does not have a valid fake msdos partition table, as it should. Perhaps it was corrupted -- possibly by a program that doesn't understand GPT partition tables. Or perhaps you deleted the GPT table, and are now using an msdos partition table. Is this a GPT partition table? Both the primary and backup GPT tables are corrupt. Try making a fresh table, and using Parted's rescue feature to recover partitions.

***

> Warning: The driver descriptor says the physical block size is 2048 bytes, but Linux says it is 512 bytes.

All these warnings are **safe to ignore**, and your drive should be able to boot without any problems.

Refer to [the following message from Ubuntu's mailing list](https://lists.ubuntu.com/archives/ubuntu-devel/2011-June/033495.html) if you want to learn more.

Running on Wayland
------------------

The native GUI (`egui`/`eframe`, built with both the `wayland` and `x11` windowing backends) runs natively on Wayland — there's no XWayland or X11 compatibility layer involved, unlike the old Electron/Gtk2-based app, which could only run as an X11 client. This works out of the box on mainstream GNU/Linux distributions that properly support Wayland; if a particular compositor somehow fails to show the window, running under XWayland is still a reasonable fallback, but it shouldn't be necessary on a properly configured Wayland session.

Runtime GNU/Linux dependencies
------------------------------

This entry aims to provide an up to date list of runtime dependencies needed to run Etcher on a GNU/Linux system. These apply to the native GUI only — the terminal UI and the one-shot CLI commands need nothing beyond a C library.

### GUI windowing/GL stack

Dynamically loaded (`dlopen`'d by `winit`/`glutin`) at runtime, not linked at build time:

- libgl1
- libegl1
- libxkbcommon0
- libx11-6
- libxcursor1
- libxrandr2
- libxi6
- libwayland-client0

### Also needed

- util-linux (provides `lsblk`, used for drive listing)
- policykit-1 (provides `pkexec`, the GUI's elevation path on Linux)

Note that Etcher does **not** depend on a system `liblzma` package the way the old Electron app did: xz decompression is a statically vendored Rust dependency, compiled directly into the binary, not a shared library Etcher links against at runtime.

Recovering broken drives
------------------------

Sometimes, things might go wrong, and you end up with a half-flashed drive that is unusable by your operating systems, and common graphical tools might even refuse to get it back to a normal state.

To solve these kinds of problems, we've collected a list of fail-proof methods to completely erase your drive in major operating systems.

### Windows

In Windows, we'll use [diskpart], a command line utility tool that comes pre-installed in all modern Windows versions.

- Open `cmd.exe` from either the list of all installed applications, or from the "Run..." dialog usually accessible by pressing Ctrl+X.

- Type `diskpart.exe` and press "Enter". You'll be asked to provide administrator permissions, and a new prompt window will appear. The following commands should be run **in the new window**.

- Run `list disk` to list the available drives. Take note of the number id that identifies the drive you want to clean.

- Run `select disk N`, where `N` corresponds to the id from the previous step.

- Run `clean`. This command will completely clean your drive by erasing any existent filesystem.

- Run `create partition primary`. This command will create a new partition.

- Run  `active`. This command will active the partition.

- Run  `list partition`. This command will show available partition.

- Run  `select partition N`, where `N` corresponds to the id of the newly available partition.

- Run `format override quick`. This command will format the partition. You can choose a specific formatting by adding `FS=xx` where `xx` could be `NTFS or FAT or FAT32` after `format`. Example : `format FS=NTFS override quick`

- Run `exit` to quit diskpart.

### OS X

Run the following command in `Terminal.app`, replacing `N` by the corresponding disk number, which you can find by running `diskutil list`:

```sh
diskutil eraseDisk FAT32 UNTITLED MBRFormat /dev/diskN
```

### GNU/Linux

Make sure the drive is unmounted (`umount /dev/xxx`), and run the following command as `root`, replacing `xxx` by your actual device path:

```sh
dd if=/dev/zero of=/dev/xxx bs=512 count=1 conv=notrunc
```

"No polkit authentication agent found" error in GNU/Linux
----------------------------------------------------------

Etcher requires an available [polkit authentication agent](https://wiki.archlinux.org/index.php/Polkit#Authentication_agents) in your system in order to show a secure password prompt dialog to perform elevation. Make sure you have one installed for the desktop environment of your choice.

Running in older macOS versions
-------------------------------

Etcher's native GUI (`egui`/`eframe`, not Electron) requires macOS 11 (Big Sur) or newer — the packaged `.app`'s `LSMinimumSystemVersion`. The CLI and terminal UI have no such floor baked into packaging, but in practice need whatever version of macOS the Rust toolchain they were built with still supports.

[balena.io]: https://balena.io
[appimage]: http://appimage.org
[diskpart]: https://technet.microsoft.com/en-us/library/cc770877(v=ws.11).aspx
[publishing]: https://github.com/balena-io/etcher/blob/master/docs/PUBLISHING.md
[windows-usb-tool]: https://www.microsoft.com/en-us/download/windows-usb-dvd-download-tool
[rufus]: https://rufus.akeo.ie
[unetbootin]: https://unetbootin.github.io
[windows-iot-dashboard]: https://developer.microsoft.com/en-us/windows/iot/downloads
[woeusb]: https://github.com/slacka/WoeUSB

See [PUBLISHING](/docs/PUBLISHING.md) for more details about release types.
