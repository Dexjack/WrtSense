#!/bin/sh
# SPDX-License-Identifier: MIT
# Local, unsigned development builds. No network or installation on a router.
set -eu
cd "$(dirname "$0")/.."
T=${TOOLS:-$PWD/out/tool}
R=${RUSTC:-$T/rust/bin/rustc}
APK=${APK:-$T/sdk/staging_dir/host/bin/apk}
QEMU=${QEMU:-$T/qemu/usr/bin/qemu-aarch64-static}
arch=aarch64_cortex-a53
artifacts=out/apk
version=0.1.0-r12
triple=aarch64-unknown-linux-musl
# apk mkpkg needs root, normally through an unprivileged user namespace. Hosts
# that restrict those (Ubuntu 24.04 AppArmor, some CI images) can set WS_ROOT
# to another prefix, for example WS_ROOT="sudo -n".
: "${WS_ROOT:=unshare -Ur}"
if [ "${WS_LAB:-0}" = 1 ]; then
  arch=x86_64; triple=x86_64-unknown-linux-musl; artifacts=out/lab-apk; QEMU=env
fi
mkdir -p "$artifacts"
stage=$(mktemp -d "$PWD/out/build.XXXXXXXX")
arm(){ "$R" --edition=2021 --target "$triple" -C linker=rust-lld -C opt-level=s -C strip=symbols "$@"; }
pkg(){
  name=$1; license=$2; description=$3; shift 3
  chmod -R go-w "$stage/$name"
  # The package records the owning user and group of every payload file, so
  # the staged tree must be root-owned; inside a user namespace it already is.
  $WS_ROOT chown -R 0:0 "$stage/$name"
  # shellcheck disable=SC2086 # WS_ROOT is a command prefix, not a single path
  $WS_ROOT "$APK" mkpkg "$@" --files "$stage/$name" --info "name:$name" --info "version:$version" --info "arch:$arch" --info "license:$license" --info "description:$description" --output "$artifacts/$name-$version.apk"
  "$APK" verify --allow-untrusted "$artifacts/$name-$version.apk"
}
case ${1:-test} in
 test)
  arm --test pilot.rs -o "$stage/tests"
  "$QEMU" "$stage/tests" --test-threads=1
  arm pilot.rs -o "$stage/pilot"
  "$QEMU" "$stage/pilot" 100 br-lan demo/leases demo/neighbors demo/events
  ;;
 package)
  ui="$stage/luci-app-wrtsense"
  mkdir -p "$ui/usr/bin"
  cp -a openwrt/etc openwrt/usr "$ui/"
  arm pilot.rs -o "$ui/usr/bin/wrtsense"
  python3 tools/check_snapshot.py "$QEMU" "$ui/usr/bin/wrtsense"
  install -Dm644 luci/network.js "$ui/www/luci-static/resources/view/wrtsense/network.js"
  mkdir -p "$ui/usr/lib/lua/luci/i18n"
  "${PO2LMO:-out/po/po2lmo}" luci/ru.po "$ui/usr/lib/lua/luci/i18n/wrtsense.ru.lmo"
  test ! -e "$ui/usr/share/wrtsense/vendors.bin"
  pkg luci-app-wrtsense MIT 'WrtSense LAN clients and LuCI view' \
    --info 'depends:luci-base rpcd ubus ucode ucode-mod-fs ucode-mod-ubus ucode-mod-uci jsonfilter !wrtsense' \
    --script post-install:tools/apk/activate --script post-upgrade:tools/apk/activate \
    --script pre-deinstall:tools/apk/stop --script post-deinstall:tools/apk/reload
  # Same payload as an opkg .ipk for OpenWrt 24.10 opkg devices.
  OUT=${IPK_OUT:-$PWD/out/ipk} sh tools/ipk/build-ipk.sh "$PWD" "$version" "$arch" "$triple" >/dev/null
  ;;
 *) echo 'usage: sh tools/filogic.sh test|package' >&2; exit 2;;
esac
