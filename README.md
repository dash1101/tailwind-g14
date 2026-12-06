# Tailwind G14

**A control center for the ASUS ROG Zephyrus G14 2023 (GA402X) on Linux.** It does
the job Armoury Crate does on Windows, and adds the fixes this laptop needs on Debian:
NVIDIA GPU modes without rebooting, power profiles with your own fan curves and power
limits, sleep-then-hibernate, speaker tuning, keyboard RGB, face unlock with the IR
camera, and a battery that lasts.

<p align="center">
  <img src="docs/screenshots/overview.png" width="24%" alt="Overview">
  <img src="docs/screenshots/graphics.png" width="24%" alt="Graphics">
  <img src="docs/screenshots/performance.png" width="24%" alt="Performance">
  <img src="docs/screenshots/system.png" width="24%" alt="System">
</p>

The app opens with the **ROG (M4) key**, there's a tray icon with quick actions, and
`tailwind-g14` does everything from a terminal.

## Features

| | |
|---|---|
| **NVIDIA GPU modes** | **Auto**: the GPU powers fully down (D3cold, 0 W) when nothing uses it and wakes for games. **Eco**: apps can't open it at all, live, no reboot. **Integrated**: switched off in firmware. **Ultimate**: the MUX wires the screen straight to the NVIDIA GPU. There's a boot-menu rescue entry in case the screen stays black. |
| **Power profiles** | Quiet / Balanced / Performance (shared with KDE's battery applet and Fn+F5), plus **Custom**: CPU and GPU fan curves (8 points, with safety floors), PL1/PL2/PL3 power limits, the NVIDIA temperature target, and optionally limits **below the firmware's 15 W minimum** (down to 5 W, through RyzenAdj, re-applied as the firmware resets them). |
| **Battery** | Signed charge/discharge rate, processor-vs-rest power breakdown, charger details, health and wear, charge limit, a 5-minute power graph. |
| **Sleep** | Suspend, then **hibernate** after a while on battery (0 W instead of ~1 W). Hibernates at 6 % battery with a 60 s warning. Closes apps that block hibernation (Bitwarden desktop's memfd_secret) only right before. |
| **Display** | Refresh rate (60–165 Hz, plus in-between rates on VRR panels), 60 Hz on battery automatically, adaptive sync, panel overdrive per power source. |
| **Sound** | Tuning profiles for the built-in speakers (Speakers, Bass, Voice, Flat, Custom 10-band EQ) as a PipeWire filter: about 1 % of one core while audio plays, nothing when silent. Headphones stay flat unless you choose otherwise. |
| **Keyboard** | Backlight level and RGB effects: static, breathe, pulse, colour cycle, rainbow wave. |
| **Touchpad (Plasma)** | Three-finger swipe for volume (no click sound), three-finger tap to mute. |
| **Face unlock** | Howdy with the IR camera, for the lock screen (Plasma), sudo and admin prompts, managed in the app: strictness, faces, failed-attempt snapshots. Every change asks for admin authentication. |
| **Updates** | After every package update, a check tells you when something needs attention (the KWin plugin needs updating, a kernel without the NVIDIA module, a restart). |

## Supported hardware and software

- **Laptop**: ASUS ROG Zephyrus G14 2023, **GA402X** (GA402XI, GA402XV, GA402XY, GA402XZ). Developed and tested on a GA402XI (RTX 4070). `tailwind-g14 setup` refuses other models unless you pass `--force`.
- **Distribution**: **Debian 13 (trixie)**. Debian-based distributions with the same or newer Qt 6.8 / KDE Frameworks 6 should work, but are untested.
- **Kernel**: a recent kernel with the `asus-armoury` firmware-attributes driver (tested with 7.3 from trixie-backports).
- **NVIDIA**: the proprietary driver (tested with 620.70.10). Without it, everything except the GPU modes still works.

### Desktop support

| Feature | Plasma 6 (Wayland) | Plasma (X11) | GNOME | wlroots (Sway, Hyprland…) | other X11 |
|---|---|---|---|---|---|
| Daemon, GPU modes, power, sleep, battery, keyboard, sound, face unlock (sudo/admin), app, CLI | ✓ | ✓ | ✓ | ✓ | ✓ |
| Tray icon | ✓ | ✓ | with the AppIndicator extension | ✓ (waybar etc.) | ✓ |
| Refresh rate | ✓ | ✓ (+ extra rates) | — | ✓ (wlr-randr) | ✓ (xrandr) |
| Adaptive sync toggle | ✓ | — | — | — | — |
| ROG key opens the app | ✓ | ✓ | bind `tailwind-g14-app` to XF86Launch1 | bind it yourself | bind it yourself |
| Touchpad gestures | ✓ (tailwind-g14-kwin) | — | — | — | — |
| Face unlock on the lock screen | ✓ | ✓ | — | — | — |
| Compositor kept off the NVIDIA GPU in Eco | ✓ | n/a | — | — | n/a |

## Install

Download the packages from the [latest release](https://github.com/dash1101/tailwind-g14/releases/latest), then:

```sh
sudo apt install ./tailwind-g14_*_amd64.deb
sudo apt install ./tailwind-g14-kwin_*_amd64.deb   # Plasma 6 only: touchpad gestures
sudo tailwind-g14 setup
```

`tailwind-g14 setup` shows what it will do, applies the recommended fixes and asks about
the optional ones. Restart once afterwards. Log out and in (or restart) to get the tray
icon and gestures.

The KWin plugin package is built for one exact KWin version (KWin refuses plugins built
for another). If Plasma updates first, the app tells you; install the matching
`tailwind-g14-kwin` from the newest release, or build it yourself (see below).

## What `tailwind-g14 setup` does

Each step checks before changing anything, backs up the files it touches
(`/var/lib/tailwind-g14/setup-backup`), logs to `/var/log/tailwind-g14-setup.log`, and can
be undone with `sudo tailwind-g14 setup --undo STEP`. `--dry-run` shows everything
without changing anything; `--status` shows what's applied.

| Step | | What it does |
|---|---|---|
| `nvidia` | recommended | NVIDIA options for runtime D3 and for Eco mode's device lock (`/etc/modprobe.d`, initramfs), and a **"Switch GPU back to Hybrid"** boot entry (`/etc/grub.d`). The package also ships a boot-time fix for NVIDIA 620.70 on Linux 7.x, where runtime D3 isn't enabled at boot; it does nothing on drivers without the bug. |
| `power` | recommended | NMI watchdog off, batched disk writes (`/etc/sysctl.d`). |
| `kde` | recommended | Plasma Wayland: in Eco/Integrated the compositor uses only the Radeon, so it can't hold the NVIDIA GPU awake. Costs the HDMI and the dGPU's USB-C video output in that session; Auto mode keeps them. |
| `hibernate` | optional | A swapfile on `/` (¾ of RAM) and the kernel's resume settings, through `/etc/default/grub.d`. Skips anything already set up. |
| `display` | optional | `amdgpu.dcdebugmask=0x610 amdgpu.sg_display=0 amdgpu.freesync_video=1`, which cured panel flicker and freezes on some units. Only use it if your panel misbehaves. |
| `ryzenadj` | optional | Builds RyzenAdj (pinned release and commit) for power limits below the firmware minimum. |
| `face` | optional | Installs Howdy 3.0.2 and linux-enable-ir-emitter 7.0.0 (downloads checked by SHA-256) and adds face unlock to the lock screen, sudo and admin prompts, never to the login screen. Then you run `linux-enable-ir-emitter configure` and `sudo howdy add` yourself. |

## Using it

```sh
tailwind-g14                      # status
tailwind-g14 gpu eco              # keep the NVIDIA GPU off (live)
tailwind-g14 gpu auto
tailwind-g14 measure --secs 120   # average battery draw
tailwind-g14 setup --status
```

## Safety

- **The panel is never cut off from a GPU.** Integrated is refused while the MUX routes the screen to the NVIDIA GPU, and GPU changes that need a reboot are applied at shutdown, after the display manager has stopped.
- **Ultimate mode:** if the screen ever stays black, open the boot menu (hold Shift or tap Esc at power-on if it's hidden) and pick **"Switch GPU back to Hybrid"**. `tailwind-g14 setup nvidia` adds that entry; on other boot loaders, boot once with the kernel parameter `tailwind.mux=hybrid`.
- **Fan curves** can't go below safety floors (45 % from 85 °C, 60 % at the last point). Power limits have a 5 W floor.
- **Face unlock** is weaker than a password (no liveness check; the IR camera does stop photos on screens). Changes to it always need admin authentication, so a program in your session can't quietly enrol another face.

## Uninstall

```sh
sudo tailwind-g14 setup --undo nvidia power kde hibernate display ryzenadj face   # the steps you applied
sudo apt purge tailwind-g14 tailwind-g14-kwin
```

## Building

On Debian 13:

```sh
sudo apt install cargo rustc cmake extra-cmake-modules pkg-config dpkg-dev \
  qt6-base-dev qt6-declarative-dev libkf6dbusaddons-dev kwin-dev
cargo test                       # runs against real sysfs snapshots, no hardware needed
packaging/build-deb.sh           # -> dist/*.deb
```

The workspace: `crates/tailwind-hw` (hardware access, with validated and guarded writes), `crates/tailwind-ipc` (shared types and D-Bus names), `crates/tailwind-g14d` (root daemon), `crates/tailwind-g14` (CLI), `crates/tailwind-g14-tray`, `gui/` (Qt 6 / Kirigami app), `kwin-gestures/` (KWin plugin) and `packaging/`. Findings about this laptop's hardware, including the workarounds and why they exist, are in [docs/HARDWARE.md](docs/HARDWARE.md).

## Credits

- [asusctl and supergfxctl](https://gitlab.com/asus-linux) (asus-linux.org), for years of reverse engineering and the reference for the keyboard (Aura) protocol and GPU switching.
- [G-Helper](https://github.com/seerge/g-helper), the lightweight Armoury Crate replacement on Windows, and the inspiration for the custom power limits.
- [RyzenAdj](https://github.com/FlyGoat/RyzenAdj), [Howdy](https://github.com/boltgolt/howdy) and [linux-enable-ir-emitter](https://github.com/EmixamPP/linux-enable-ir-emitter), which setup downloads and uses.

Tailwind G14 isn't affiliated with ASUS. ASUS, ROG, Zephyrus and Armoury Crate are trademarks of ASUSTeK Computer Inc.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
