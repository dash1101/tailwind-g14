# Plasma (Wayland) only, read at login: which GPUs the compositor may use.
#  - GPU mode Auto: both, so HDMI and the dGPU's USB-C DisplayPort work.
#  - Eco / Integrated: the Radeon only, so the compositor never holds the NVIDIA GPU awake
#    (it opens GPUs through logind, which the Eco lock can't stop).
# Changing the GPU mode applies to this at the next login. Ignored by X11.
# Never while the MUX routes the panel to the NVIDIA GPU (Ultimate): the Radeon has no screen then.
if [ "$(cat /sys/class/firmware-attributes/asus-armoury/attributes/gpu_mux_mode/current_value 2>/dev/null)" = 0 ]; then
  unset KWIN_DRM_DEVICES
else
case "$(sed -n 's/.*"gpu_mode": *"\([a-z]*\)".*/\1/p' /var/lib/tailwind-g14/settings.json 2>/dev/null)" in
  eco|integrated) [ -e /dev/dri/tailwind-igpu ] && export KWIN_DRM_DEVICES=/dev/dri/tailwind-igpu ;;
  *) unset KWIN_DRM_DEVICES ;;
esac
fi
