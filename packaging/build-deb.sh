#!/bin/bash
# Build the Debian packages into dist/:
#   tailwind-g14       daemon, CLI, tray, app, helpers, setup
#   tailwind-g14-kwin  3-finger gestures for KWin (Plasma 6, Wayland), tied to the exact
#                      KWin version it was built against
# Needs: cargo, cmake, Qt6/KF6/KWin dev packages (see README "Building"), dpkg-dev.
set -euo pipefail
umask 022
cd "$(dirname "$(readlink -f "$0")")/.."
ROOT=$PWD
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
REV=${REV:-1}
ARCH=$(dpkg --print-architecture)
MAINT="dash1101 <62864632+dash1101@users.noreply.github.com>"
OUT=$ROOT/dist
WORK=$ROOT/target/deb
rm -rf "$WORK"; mkdir -p "$OUT" "$WORK"

echo "== building ($VERSION-$REV, $ARCH)"
cargo build --release --locked
cmake -S gui -B target/gui -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr >/dev/null
cmake --build target/gui -j"$(nproc)"
BUILD_KWIN=0
if dpkg -s kwin-dev >/dev/null 2>&1; then
  cmake -S kwin-gestures -B target/kwin -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr >/dev/null
  cmake --build target/kwin -j"$(nproc)"
  BUILD_KWIN=1
else
  echo "   (kwin-dev not installed: skipping tailwind-g14-kwin)"
fi

changelog() { # changelog PKG DEST
  mkdir -p "$2"
  {
    echo "$1 ($VERSION-$REV) unstable; urgency=medium"
    echo
    echo "  * Release $VERSION. See https://github.com/dash1101/tailwind-g14/releases"
    echo
    echo " -- $MAINT  $(date -R)"
  } | gzip -9n >"$2/changelog.Debian.gz"
  install -m644 packaging/debian/copyright "$2/copyright"
}

deps() { # deps PART... -> "a, b, c" without empty parts
  local out="" p
  for p in "$@"; do [ -n "$p" ] && out="${out:+$out, }$p"; done
  echo "$out"
}

shlibs() { # shlibs FILE... -> comma-separated Depends from the binaries' libraries
  local d; d=$(mktemp -d)
  mkdir -p "$d/debian"; printf 'Source: x\n\nPackage: x\nArchitecture: any\n' >"$d/debian/control"
  (cd "$d" && dpkg-shlibdeps -O "$@" | sed -n 's/^shlibs:Depends=//p') || echo "   (dpkg-shlibdeps failed for: $*)" >&2
  rm -rf "$d"
}

# ---------- tailwind-g14 ----------
P=$WORK/tailwind-g14
L=$P/usr/libexec/tailwind-g14
install -Dm755 target/release/tailwind-g14d "$P/usr/sbin/tailwind-g14d"
install -Dm755 target/release/tailwind-g14 "$P/usr/bin/tailwind-g14"
install -Dm755 target/release/tailwind-g14-tray "$P/usr/bin/tailwind-g14-tray"
DESTDIR=$P cmake --install target/gui --strip >/dev/null
for f in gpu-apply mux-rescue nvidia-reprobe setup update-check; do install -Dm755 packaging/libexec/$f "$L/$f"; done
for u in packaging/systemd/*.service; do install -Dm644 "$u" "$P/usr/lib/systemd/system/$(basename "$u")"; done
install -Dm644 packaging/dbus/io.github.dash1101.TailwindG14.Daemon.conf "$P/usr/share/dbus-1/system.d/io.github.dash1101.TailwindG14.Daemon.conf"
install -Dm644 packaging/polkit/io.github.dash1101.tailwind-g14.policy "$P/usr/share/polkit-1/actions/io.github.dash1101.tailwind-g14.policy"
install -Dm644 packaging/udev/70-tailwind-g14-igpu.rules "$P/usr/lib/udev/rules.d/70-tailwind-g14-igpu.rules"
install -Dm644 packaging/xdg/tailwind-g14-tray.desktop "$P/etc/xdg/autostart/tailwind-g14-tray.desktop"
install -Dm644 packaging/apt/99tailwind-g14-update-check "$P/etc/apt/apt.conf.d/99tailwind-g14-update-check"
# files the setup steps install (templates)
S=$P/usr/share/tailwind-g14
install -Dm644 packaging/modprobe/tailwind-g14-nvidia.conf "$S/tailwind-g14-nvidia.conf"
install -Dm644 packaging/sysctl/91-tailwind-g14-power.conf "$S/91-tailwind-g14-power.conf"
install -Dm644 packaging/env/tailwind-g14-kwin.sh "$S/tailwind-g14-kwin.sh"
install -Dm644 packaging/pipewire/tailwind-g14-speakers.conf "$S/tailwind-g14-speakers.conf"
install -Dm755 packaging/grub/42_tailwind-g14-rescue "$S/42_tailwind-g14-rescue"
changelog tailwind-g14 "$P/usr/share/doc/tailwind-g14"
mkdir -p "$P/DEBIAN"
for s in postinst prerm postrm; do install -m755 packaging/debian/$s "$P/DEBIAN/$s"; done
printf '/etc/xdg/autostart/tailwind-g14-tray.desktop\n/etc/apt/apt.conf.d/99tailwind-g14-update-check\n' >"$P/DEBIAN/conffiles"
LIBS=$(shlibs "$P/usr/sbin/tailwind-g14d" "$P/usr/bin/tailwind-g14" "$P/usr/bin/tailwind-g14-tray" "$P/usr/bin/tailwind-g14-app")
SIZE=$(du -sk --exclude=DEBIAN "$P" | cut -f1)
cat >"$P/DEBIAN/control" <<EOF
Package: tailwind-g14
Version: $VERSION-$REV
Architecture: $ARCH
Maintainer: $MAINT
Installed-Size: $SIZE
Section: admin
Priority: optional
Homepage: https://github.com/dash1101/tailwind-g14
Depends: $(deps "$LIBS" "init-system-helpers (>= 1.54)"), polkitd | policykit-1, upower, power-profiles-daemon, dbus, qml6-module-org-kde-kirigami, qml6-module-qtquick-controls, qml6-module-qtquick-layouts, qml6-module-qtquick-shapes, qml6-module-qtquick-dialogs, qml6-module-qtquick-templates, qml6-module-qtquick-window, qml6-module-qtqml-workerscript
Recommends: pipewire-bin, wireplumber, mokutil, pulseaudio-utils, kscreen, x11-xserver-utils, v4l-utils, qml6-module-org-kde-desktop
Suggests: tailwind-g14-kwin, nvidia-driver, wlr-randr
Description: Control center for the ASUS ROG Zephyrus G14 2023 (GA402X)
 Tailwind G14 replaces Armoury Crate on Linux: NVIDIA GPU modes without
 rebooting (Auto, Eco, Integrated, Ultimate), power profiles with custom fan
 curves and power limits, sleep-then-hibernate, speaker tuning, keyboard RGB,
 refresh rate and adaptive sync, battery details and face unlock with the IR
 camera. Includes a system daemon, a tray icon, a Kirigami app (opened by the
 ROG key) and "tailwind-g14 setup", which applies the fixes this laptop needs.
EOF
dpkg-deb --root-owner-group -Zxz --build "$P" "$OUT/tailwind-g14_${VERSION}-${REV}_${ARCH}.deb" >/dev/null
echo "   dist/tailwind-g14_${VERSION}-${REV}_${ARCH}.deb"

# ---------- tailwind-g14-kwin ----------
if [ $BUILD_KWIN = 1 ]; then
  K=$WORK/tailwind-g14-kwin
  DESTDIR=$K cmake --install target/kwin --strip >/dev/null
  changelog tailwind-g14-kwin "$K/usr/share/doc/tailwind-g14-kwin"
  # KWin's version (kwin-dev and kwin-wayland come from the same source package)
  KWIN=$(dpkg-query -W -f='${Version}' kwin-dev)                            # e.g. 4:6.3.6-1+deb13u1
  KUP=$(echo "$KWIN" | sed -E 's/^[0-9]+://; s/-[^-]*$//')                  # 6.3.6
  KEPOCH=$(echo "$KWIN" | sed -nE 's/^([0-9]+):.*/\1:/p')
  KNEXT=$(echo "$KUP" | awk -F. '{printf "%d.%d.%d", $1, $2, $3+1}')
  LIBS=$(shlibs "$(find "$K" -name 'tailwindg14gestures.so')")
  mkdir -p "$K/DEBIAN"
  cat >"$K/DEBIAN/control" <<EOF
Package: tailwind-g14-kwin
Version: $VERSION-$REV+kwin$KUP
Architecture: $ARCH
Maintainer: $MAINT
Installed-Size: $(du -sk --exclude=DEBIAN "$K" | cut -f1)
Section: kde
Priority: optional
Homepage: https://github.com/dash1101/tailwind-g14
Depends: $(deps "$LIBS" "tailwind-g14 (= $VERSION-$REV)" "kwin-wayland (>= ${KEPOCH}${KUP}~)" "kwin-wayland (<< ${KEPOCH}${KNEXT}~)")
Description: Tailwind G14 touchpad gestures for KWin (Plasma 6, Wayland)
 Three-finger swipe up/down changes the volume, three-finger tap mutes. A KWin
 plugin built for KWin $KUP exactly (KWin refuses plugins built for another
 version); settings live in the Tailwind G14 app.
EOF
  dpkg-deb --root-owner-group -Zxz --build "$K" "$OUT/tailwind-g14-kwin_${VERSION}-${REV}+kwin${KUP}_${ARCH}.deb" >/dev/null
  echo "   dist/tailwind-g14-kwin_${VERSION}-${REV}+kwin${KUP}_${ARCH}.deb"
fi

if command -v lintian >/dev/null; then
  echo "== lintian"
  lintian --no-tag-display-limit --suppress-tags no-manual-page,initial-upload-closes-no-bugs "$OUT"/*.deb || true
fi
(cd "$OUT" && sha256sum ./*.deb >SHA256SUMS)
echo "== done: $OUT"
