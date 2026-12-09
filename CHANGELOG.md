# Changelog

## 0.1.3 (2026-12-08)

- **Game mode and Hibernation mode.** With Secure Boot on, Linux locks itself down, which anti-cheat that requires Secure Boot checks for, and a locked-down kernel refuses to hibernate. The new switch on the System page (or `tailwind-g14 mode game|hibernation`) picks one at the next restart:
  - Game mode: full Secure Boot; games that require it start, hibernation is unavailable.
  - Hibernation mode: Secure Boot stays on in the BIOS but the boot loader stops checking signatures (`mokutil --disable-validation`); hibernation works, those games refuse to start.
  - The restart shows a blue confirmation screen; the app lists the steps (the password is 11111111, so every character it asks for is 1). Picking the current mode again cancels a pending switch. Switching asks for the admin password.
- **Shutdown instead of hibernation in Game mode.** Asleep on battery for 2 hours (adjustable, or never), the laptop shuts down cleanly instead of hibernating, after saving the Plasma session so apps reopen at the next login. It goes back to sleep and checks again later while updates are installing, a virtual machine is running or an app holds a sleep/shutdown inhibitor (a download, a call). With the battery at 6 %, the tray warns and it shuts down a minute later unless plugged in or cancelled.
- Status checks no longer fill the kernel log with "Lockdown: hibernation is restricted" every 2 seconds.
- **Fan curves can go lower:** at least 20 % from 85 °C and 30 % at the last point (was 45 % and 60 %), and curves can start at 20 °C.
- **Fan curve editor:**
  - Dragging a point up or down no longer snaps it back halfway: the page took vertical drags over to scroll, which cancelled the drag.
  - A drag works from the curve as it was when the point was pressed, so dragging a point down and back up restores the neighbours it pushed along. The point keeps its offset from the pointer and moves in whole degrees and percent.
  - Click a point to select it, then set it exactly with the °C and % fields under the chart or the arrow keys (Shift: 5 at a time). The speeds the hot zone doesn't allow are shaded.
  - Fan speed shows the reading ("0 RPM now") instead of "Stopped": the GPU fan can report 0 while spinning.
- **Power limits below the firmware minimum are opt-in:** the sliders stop at the firmware's minimum unless "Allow limits below the firmware minimum" is on. Sliding Peak all the way left used to pull Boost and Sustained down to 5 W with it; very low limits now show a warning.
- **Custom limits below the firmware minimum with Secure Boot:** lockdown blocks RyzenAdj's direct hardware access ("Operation not permitted"), and the failure ended Custom altogether. Installing the `ryzen_smu` kernel driver through DKMS (signed with the DKMS key, which must be enrolled with `mokutil --import /var/lib/dkms/mok.pub`) lets RyzenAdj set them through the kernel.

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
