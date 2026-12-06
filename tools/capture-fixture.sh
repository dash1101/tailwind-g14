#!/bin/bash
# Copy the sysfs/procfs files tailwind-hw reads into a fixture tree for tests:
#   tools/capture-fixture.sh <name>     -> crates/tailwind-hw/tests/fixtures/<name>/
# Only reads (never writes) and skips identifying files such as serial numbers.
# Never reads the dGPU's PCI config space or nvidia-smi (that would wake the GPU).
set -u
name=${1:?usage: $0 <fixture-name>}
out="$(cd "$(dirname "$0")/.." && pwd)/crates/tailwind-hw/tests/fixtures/$name"
rm -rf "$out"; mkdir -p "$out"
copy() { for f in "$@"; do [ -f "$f" ] && [ -r "$f" ] || continue; mkdir -p "$out$(dirname "$f")"; cat "$f" > "$out$f" 2>/dev/null || rm -f "$out$f"; done; }
copy /sys/class/power_supply/*/{type,online,status,capacity,power_now,energy_now,energy_full,energy_full_design,cycle_count,charge_control_end_threshold,current_now,voltage_now}
copy /sys/firmware/acpi/platform_profile /sys/firmware/acpi/platform_profile_choices
copy /sys/devices/system/cpu/cpu[0-9]*/cpufreq/{boost,energy_performance_preference,energy_performance_available_preferences,scaling_governor,cpuinfo_max_freq}
copy /sys/devices/system/cpu/cpufreq/boost /sys/devices/system/cpu/amd_pstate/status
copy /sys/class/firmware-attributes/asus-armoury/attributes/*/{current_value,default_value,min_value,max_value,possible_values,type}
copy /sys/bus/pci/devices/*/{vendor,device,class} /sys/bus/pci/devices/*/power/runtime_status
for d in /sys/bus/pci/devices/*; do [ -L "$d/driver" ] && ln -s "drivers/$(basename "$(readlink "$d/driver")")" "$out$d/driver"; done
copy /proc/driver/nvidia/gpus/*/power
copy /sys/class/backlight/*/{brightness,max_brightness,actual_brightness,type}
copy /sys/class/leds/*kbd_backlight*/{brightness,max_brightness}
copy /sys/class/hwmon/hwmon*/{name,temp1_input,fan1_input,fan2_input,fan1_label,fan2_label}
copy /sys/class/hwmon/hwmon*/pwm[12]_{enable,auto_point[1-8]_temp,auto_point[1-8]_pwm}
echo "captured $(find "$out" -type f | wc -l) files into $out"
