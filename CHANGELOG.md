# Changelog

## 0.1.1 (2026-12-06)

- **The app opens instantly.** The tray loads it hidden shortly after login, and the ROG key and the tray icon show that window through D-Bus activation: about one frame (~17 ms) instead of ~750 ms. Closing the window hides it. Set `"preload_app": false` in `~/.config/tailwind-g14/tray.json` to load it on demand instead (about 40-70 MB of memory while hidden, no CPU).
- Status calls are about 4x faster: the scan for apps blocking hibernation only runs when hibernation is disabled, and the scan for dGPU users is shared between callers for 2 s.
- The tray no longer leaves exited app processes behind (zombies).

## 0.1.0 (2026-12-06)

First public release, for the ASUS ROG Zephyrus G14 2023 (GA402X) on Debian 13.

- **GPU modes:** Auto (D3cold when idle), Eco (apps locked out of the NVIDIA GPU, live), Integrated (firmware off), Ultimate (MUX to NVIDIA) with a boot-menu rescue entry; fix for NVIDIA 620.70's missing runtime D3 on Linux 7.x.
- **Power:** profiles through power-profiles-daemon, and a Custom profile with CPU/GPU fan curves, PL1/PL2/PL3, NVIDIA temperature target, and limits below the firmware minimum (RyzenAdj).
- **Sleep:** suspend-then-hibernate with an RTC wake alarm, low-battery hibernate with a 60 s warning, closing memfd_secret holders first.
- **Battery:** signed charge/discharge rate, processor power breakdown, charger and health details.
- **Display:** refresh rate (kscreen, wlr-randr, xrandr), automatic 60 Hz on battery, adaptive sync (Plasma Wayland), panel overdrive.
- **Sound:** speaker tuning profiles and a 10-band EQ as a PipeWire smart filter.
- **Keyboard:** brightness and Aura RGB effects.
- **Touchpad (Plasma):** three-finger swipe volume and tap to mute (tailwind-g14-kwin).
- **Face unlock:** Howdy + IR camera for the lock screen, sudo and admin prompts, managed in the app behind admin authentication.
- **`tailwind-g14 setup`:** nvidia, power, kde, hibernate, display, ryzenadj and face steps with dry-run, backups and undo.
- **Update check:** notices after package updates (KWin plugin mismatch, missing NVIDIA module, restart needed).
