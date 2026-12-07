# GA402X hardware notes

What was found while making Tailwind G14 work on the ROG Zephyrus G14 2023 (GA402XI,
Ryzen 9 7940HS + Radeon 780M, RTX 4070) with Debian 13, Linux 7.3 and NVIDIA 620.70.
Useful whether or not you use the app.

## GPUs

- **Layout:** Radeon 780M iGPU at `0000:65:00.0` drives the internal panel in hybrid mode; RTX 4070 at `0000:01:00.0` (+ HDMI audio `01:00.1`). **The HDMI port and one USB-C port's video are wired to the NVIDIA GPU**: external monitors on them wake it.
- **Firmware switches** (`/sys/class/firmware-attributes/asus-armoury/attributes/`): `dgpu_disable` (stored in firmware, survives reboots), `gpu_mux_mode` (0 = NVIDIA drives the panel, 1 = hybrid; takes effect at the next boot). Never disable the dGPU while the MUX routes the panel to it.
- **Runtime D3 bug (NVIDIA 620.70 + Linux 7.x):** the driver probes the GPU from a kernel thread during module init, can't read its PCI config from there, and reports `Runtime D3 status: Not supported` in `/proc/driver/nvidia/gpus/*/power`: the idle GPU then draws several watts. An unbind + bind of the device from userspace before the display manager starts fixes it (`/usr/libexec/tailwind-g14/nvidia-reprobe`). Use `rmmod` for the modules on top of `nvidia`; `modprobe -r` also unloads `nvidia` itself when nothing holds it, and reloading it repeats the bug. NVIDIA 620.85.02 fixes this upstream.
- **With runtime D3 working**, the dGPU and its root port reach D3cold at idle (0 W) even while Xorg holds the device open.
- **Keeping apps off the dGPU ("Eco") without a reboot:** lock the device nodes (`/dev/nvidia*`, the dGPU's `/dev/dri` nodes) to root. The setuid `nvidia-modprobe` resets the nodes to the driver's `NVreg_DeviceFileMode` whenever something loads the driver, so set that to `0660` (root:root) and grant access with an ACL in Auto mode. logind's per-seat ACLs on DRM nodes need a udev rule removing the `uaccess` tag.
- **KWin (Wayland) opens every GPU through logind**, which bypasses file permissions, so in Eco mode use `KWIN_DRM_DEVICES` to restrict it to the Radeon (via a stable udev symlink, since card numbers can swap).

## Power limits and fans

- **Platform profiles:** quiet / balanced / performance (`/sys/firmware/acpi/platform_profile`), owned by power-profiles-daemon. Fn+F5 cycles them in the kernel.
- **PPT limits** (`ppt_pl1_spl`, `ppt_pl2_sppt`, `ppt_pl3_fppt`, `nv_temp_target`) **can only be written while a custom fan curve is active**: otherwise the write fails with EBUSY and `asus_armoury: PPT change requires an active fan curve on this model`.
- **Ranges depend on the power source:** on battery PL1 15-35 W, PL2 25-35 W, PL3 35-65 W; plugged in up to 80 W.
- **Every profile switch turns custom fan curves off** (`pwmN_enable` back to 2) and resets the firmware limits, but `asus-armoury` keeps reporting the last written PPT values: re-write them rather than comparing.
- **Fan curves:** hwmon `asus_custom_fan_curve`, 8 points for pwm1 (CPU) and pwm2 (GPU); with `pwmN_enable = 2` the points read back the current profile's built-in curve.
- **Below the firmware minimum** (e.g. 7 W) works through the CPU's SMU with RyzenAdj (STAPM = PL1, slow = PL2, fast = PL3), measured at 7.0-7.8 W package power under full load. But:
  - firmware limit or fan-curve writes make the firmware push its own limits again 10-25 s later, undoing them: don't write firmware limits for values handled by the SMU, and re-send the SMU limits every ~10 s;
  - the firmware's listed "default" PPT values aren't the limits Quiet really applies: writing them through the SMU raised the CPU to 33 W where Quiet runs at 15-21 W. Only a real profile switch restores the firmware's limits.

## Display

- 2560x1600 panel, 60/165 Hz, variable refresh range 58-165 Hz. With `amdgpu.freesync_video=1` the driver adds 72/96/120 Hz modes (fixed rates made by stretching the vertical blanking, which works on X11 and Wayland).
- On some units the panel flickered or froze; `amdgpu.dcdebugmask=0x610` (PSR, PSR-SU and Panel Replay off) with `amdgpu.sg_display=0` fixed it. Booting at 60 Hz (`video=eDP-1:2560x1600@60`) avoided a cold-start problem at 165 Hz.
- Backlight: `nvidia_wmi_ec_backlight` when the dGPU is enabled at boot, `amdgpu_bl0` when it's disabled in firmware.

## Sleep and hibernate

- s2idle only (no S3). Asleep, the laptop draws about 1 W (about a third of the battery per day).
- **Hibernation:** a swapfile works, but not under `/home`: systemd-logind runs with `ProtectHome=yes`, can't see the file and reports `CanHibernate` as an ENOENT error. Put it at `/swapfile`.
- **Apps holding `memfd_secret` memory disable hibernation** (`/sys/power/disk` shows `[disabled]`) while they run. Bitwarden desktop does this for its vault key ([bitwarden/clients#21661](https://github.com/bitwarden/clients/issues/21661)); `SECURE_KEY_CONTAINER_BACKEND=mlock` turns it off at the cost of that protection. Tailwind G14 closes such apps right before a timed hibernate instead.
- **zram swap makes hibernation fail with ENOMEM** (`PM: hibernation: Normal pages needed: … available pages: …`, `Error -12 creating image`): the image must fit in the half of RAM left free, and zram keeps swapped pages in RAM; as the higher-priority swap it also takes what the kernel pushes out while preparing the image. Switch zram off before hibernating (its pages move to the disk swapfile) and back on afterwards.
- **A failed hibernation can jam the NVIDIA driver** (620.70, `NVreg_UseKernelSuspendNotifiers=1`): every later suspend or hibernate is refused (`NVRM: PM suspend notifier failed: 0x11`, `Failed to put system to sleep … Operation not permitted`) until the driver is reloaded or the laptop restarts. A laptop left with the lid closed then stays awake.
- systemd's suspend-then-hibernate refuses the whole mode when hibernation is unavailable at the moment of suspending, which is why Tailwind G14 uses its own RTC wake alarm.

## Keyboard

- The N-KEY controller (USB `0b05:19b6`, hidraw) takes Aura packets on report `0x5d`: effect `5d b3 zone mode r g b speed direction 00 r2 g2 b2`, then SET `5d b5` and APPLY `5d b4`, each padded to 64 bytes. Modes on the GA402X: static (0), breathe (1), rainbow cycle (2), rainbow wave (3), pulse (10); speed 0xe1 / 0xeb / 0xf5.
- The ROG (M4) key sends `KEY_PROG1` (X keysym XF86Launch1, KDE "Launch (1)").

## IR camera (face unlock)

- Sonix `3277:0018`: RGB on `/dev/video0`, IR (GREY 640x360 @ 30 fps) on `/dev/video2`.
- **On the GA402XI the IR emitter is off** and doesn't react to motion (unlike ASUS Vivobook/ProArt units with the same chip, where it's proximity-triggered). `linux-enable-ir-emitter configure` found the control: UVC extension unit 4, selector 6, value `[1, 3, 2, 0, 0, 0, 0, 0, 0]` (the third byte switches the emitter). The emitter resets after a reboot or sleep, so run `linux-enable-ir-emitter run` before each face check (a `pam_exec` line).
- On kscreenlocker (Plasma 6) put Howdy in the `kde-fingerprint` PAM stack, which runs next to the password field: a match then unlocks directly, without pressing Enter first. Keep the lock-screen stack's auth module intact: a stack without one always succeeds.

## Audio

- Realtek ALC285 with two Cirrus CS35L41 speaker amplifiers (firmware and calibration load correctly on Linux 7.3). Without the Windows Dolby tuning the speakers sound thin; Tailwind G14's speaker profiles cut below ~100 Hz, add upper bass, presence and air, with a preamp so boosts can't clip.

## Power measurements

Battery, 20 % brightness, dGPU in D3cold, Plasma Wayland, 60 Hz: **idle about 7.4 W**, 1080p YouTube (VA-API on the Radeon's VCN) **about 8.9 W**, asleep **about 1 W**. 165 Hz costs about 0.6 W over 60 Hz. VA-API decode load doesn't show in `vcn_busy_percent` on this APU; the `vcn_unified_0` fence counter in `amdgpu_fence_info` does.
