#!/bin/sh
# SPDX-License-Identifier: MIT
# Build a genuine OpenWrt 24.10 opkg .ipk for WrtSense (luci-app-wrtsense)
# from an unmodified source tree, plus the control/maintainer scripts that
# 24.10 expects (debian-binary + data.tar.gz + control.tar.gz).
#
# Usage: sh tools/ipk/build-ipk.sh <src-dir> [version] [arch] [triple]
#   <src-dir>  frozen WrtSense tree (git archive of the release commit)
#   version    default 0.1.0-r12
#   arch       default aarch64_cortex-a53   (opkg Architecture)
#   triple     default aarch64-unknown-linux-musl (rustc target)
# Environment:
#   TOOLS      toolchain root (default $PWD/out/tool)
#   RUSTC      rustc (default $TOOLS/rust/bin/rustc)
#   PO2LMO     po2lmo (default $PWD/out/po/po2lmo)
#   OUT        output dir (default <src-dir>/out/ipk)
#   SOURCE_DATE_EPOCH  release commit time; default is the r12 commit
set -eu
src=${1:?usage: build-ipk.sh <src-dir> [version] [arch] [triple]}
version=${2:-0.1.0-r12}
arch=${3:-aarch64_cortex-a53}
triple=${4:-aarch64-unknown-linux-musl}
here=$(cd "$(dirname "$0")" && pwd)
src=$(cd "$src" && pwd)
TOOLS=${TOOLS:-$PWD/out/tool}
RUSTC=${RUSTC:-$TOOLS/rust/bin/rustc}
PO2LMO=${PO2LMO:-$PWD/out/po/po2lmo}
OUT=${OUT:-$src/out/ipk}
epoch=${SOURCE_DATE_EPOCH:-1797366853}
name=luci-app-wrtsense
export SOURCE_DATE_EPOCH=$epoch

mkdir -p "$OUT"
work=$(mktemp -d "$OUT/build.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
stage=$work/data
ctrl=$work/control
mkdir -p "$stage" "$ctrl"

# --- payload: exactly the files the r12 APK carries, in the same modes -------
mkdir -p "$stage/usr/bin"
# Compile from inside the source tree with a relative path: rustc embeds the
# source file path in panic locations, so this keeps the binary bit-identical
# to the one the r12 APK ships.
( cd "$src" && "$RUSTC" --edition=2021 --target "$triple" -C linker=rust-lld \
    -C opt-level=s -C strip=symbols pilot.rs -o "$stage/usr/bin/wrtsense" )
cp -R "$src/openwrt/etc" "$src/openwrt/usr" "$stage/"
mkdir -p "$stage/www/luci-static/resources/view/wrtsense" \
         "$stage/usr/lib/lua/luci/i18n"
install -m644 "$src/luci/network.js" \
    "$stage/www/luci-static/resources/view/wrtsense/network.js"
"$PO2LMO" "$src/luci/ru.po" "$stage/usr/lib/lua/luci/i18n/wrtsense.ru.lmo"
test ! -e "$stage/usr/share/wrtsense/vendors.bin"
chmod -R go-w "$stage"
find "$stage" -type d -exec chmod 755 {} +
chmod 755 "$stage/usr/bin/wrtsense" "$stage/etc/init.d/wrtsense" \
    "$stage/usr/libexec/rpcd/wrtsense" "$stage/usr/libexec/wrtsense-worker"
chmod 644 "$stage/etc/config/wrtsense" \
    "$stage/usr/lib/lua/luci/i18n/wrtsense.ru.lmo" \
    "$stage/usr/share/luci/menu.d/luci-app-wrtsense.json" \
    "$stage/usr/share/rpcd/acl.d/luci-app-wrtsense.json" \
    "$stage/usr/share/wrtsense/collect.uc" \
    "$stage/www/luci-static/resources/view/wrtsense/network.js"

# --- control: what 24.10 opkg reads, plus /etc/config in conffiles -----------
size=$(du -sk "$stage" | cut -f1)
cat >"$ctrl/control" <<EOF
Package: $name
Version: $version
Depends: luci-base, rpcd, ubus, ucode, ucode-mod-fs, ucode-mod-ubus, ucode-mod-uci, jsonfilter
Conflicts: wrtsense
Source: tools/ipk
SourceName: $name
License: MIT
Section: luci
SourceDateEpoch: $epoch
Maintainer: WrtSense <hermes@localhost>
Architecture: $arch
Installed-Size: $size
Description: WrtSense LAN clients and LuCI view
EOF
printf '%s\n' /etc/config/wrtsense >"$ctrl/conffiles"
# 24.10 maintainer script conventions (same shape as luci-app-commands and
# dnsmasq in the 24.10.8 feeds): postinst/prerm delegate to lib/functions.sh,
# postinst-pkg is sourced by default_postinst() for package-specific work.
install -m755 "$here/hooks/postinst" "$ctrl/postinst"
install -m644 "$here/hooks/postinst-pkg" "$ctrl/postinst-pkg"
install -m755 "$here/hooks/prerm" "$ctrl/prerm"
install -m755 "$here/hooks/postrm" "$ctrl/postrm"

# --- assemble: debian-binary + data.tar.gz + control.tar.gz (opkg layout) ----
tar_() { tar --format=gnu --numeric-owner --owner=0 --group=0 \
    --mtime="@$epoch" --sort=name "$@"; }
( cd "$stage" && tar_ -cf - . ) | gzip -9n >"$work/data.tar.gz"
( cd "$ctrl" && tar_ -cf - ./control ./conffiles ./postinst ./postinst-pkg \
    ./prerm ./postrm ) | gzip -9n >"$work/control.tar.gz"
printf '2.0\n' >"$work/debian-binary"
ipk=$OUT/${name}_${version}_${arch}.ipk
( cd "$work" && tar_ -cf - ./debian-binary ./data.tar.gz ./control.tar.gz ) \
    | gzip -9n >"$ipk"
echo "$ipk"
sha256sum "$ipk"
