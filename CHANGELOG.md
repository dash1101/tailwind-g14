# Changelog

## 0.1.2 (2026-12-06)

- **Sleep-then-hibernate can no longer drain the battery when hibernation fails.** A hibernation that failed (here: not enough memory for the image) used to leave the laptop awake, and the aborted hibernation could make the NVIDIA driver refuse every later sleep. Now:
  - zram swap is switched off for the hibernation (its pages go to the disk swapfile) and back on afterwards: zram keeps swapped memory in RAM, which is what made the image too big;
  - the result of each hibernation is checked; on failure the laptop goes back to sleep (without another hibernate timer), and the low-battery hibernate powers off cleanly instead;
  - if sleep is refused too, on battery with the lid closed, it powers off cleanly rather than running flat.
- Faster boot: the NVIDIA runtime-D3 fix waits only for the NVIDIA driver instead of for every device (`systemd-udev-settle`), which brought the login screen up about 2.5 s later.
- **Custom no longer switches itself off when you plug in or unplug.** Plasma's power settings switch the power profile per power source (also at login and after sleep), and Custom took that for a profile change by hand and ended, dropping the fan curves and power limits. A switch within a few seconds of plugging in or unplugging, logging in or waking up now leaves Custom on (it switches back to its base profile); Fn+F5 and picking a profile still end it.
- **Fan curves:** after dragging a point, the editor stopped following the CPU/GPU switch, Revert and saved changes, so the GPU fan could show (and save) the CPU curve. Each fan's curve now always shows. New "Copy to GPU/CPU fan" button.
- **Performance page:** Revert/Apply sit in a bar at the bottom of the window that is always visible, marked "Unsaved changes"; unapplied edits survive switching tabs.
- **Power limits stay in order:** raising Sustained (PL1) past Boost (PL2) raises Boost with it, lowering Boost below Sustained lowers Sustained, and the same between Boost and Peak (PL3). The daemon rejects out-of-order limits, so Apply used to fail.
- The app no longer scrolls sideways with two-finger touchpad swipes: Kirigami sized each page's scroll area to the one-line width of its longest wrapped text, and the desktop style's wheel handler scrolls sideways whenever that is wider than the window.
- **Gesture settings apply right away.** The KWin plugin only re-reads its settings on KConfig's change broadcast, which the tray never sent, so speed, step and the on/off switches only took effect after KWin restarted (logging out and in).
- **Smoother 3-finger volume:** steps that arrive while the volume is being set are added up and set in one go, with the popup updated first, instead of three `wpctl` runs per step queued behind the fingers. The finger travel per percent stays the same at any step size, so 1 % and 2 % steps (new: 1 %) update more often at the same speed; new Speed setting (Slower / Normal / Faster). Steps land on multiples of the step size, like Windows.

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
