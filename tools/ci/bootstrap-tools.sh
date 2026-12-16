#!/bin/sh
# SPDX-License-Identifier: MIT
# Fetch and verify the pinned host tools that tools/filogic.sh needs:
#
#   <tools-dir>/rust/bin/rustc            rustc 1.85.1 + aarch64 musl std
#   <tools-dir>/apk/bin/apk               OpenWrt 25.12.6 SDK host apk (apk-tools 3.0.5)
#   <tools-dir>/qemu/qemu-aarch64-static  QEMU user-mode emulator
#   <tools-dir>/po/po2lmo                 LuCI host po2lmo, built from pinned sources
#
# Every download is checked against a hard-coded SHA256 and a mismatch aborts
# the build (fail closed). Nothing is installed system-wide and nothing outside
# <tools-dir> is written, so the directory can be deleted afterwards.
#
# Usage: sh tools/ci/bootstrap-tools.sh <tools-dir>
set -eu

tools=${1:?usage: bootstrap-tools.sh <tools-dir>}
mkdir -p "$tools"
tools=$(cd "$tools" && pwd)
dl=$tools/dl
mkdir -p "$dl"

# --- pins --------------------------------------------------------------------
# Rust 1.85.1 (release 2025-03-18): compiler, bundled rust-lld, and the target
# std for aarch64-unknown-linux-musl.
rust_version=1.85.1
rust_url=https://static.rust-lang.org/dist/2025-03-18
rustc_tar=rustc-$rust_version-x86_64-unknown-linux-gnu.tar.xz
rustc_sha=92a5c532b9e87912190128704e0d65825912e3b08a6ee9203c4068d6d1df62c4
std_tar=rust-std-$rust_version-aarch64-unknown-linux-musl.tar.xz
std_sha=6c43b9165de9fd3b92ca371fd09cf725846557e2a8881b7b2557f674fa5e08ae

# OpenWrt 25.12.6 filogic SDK: only the host apk wrapper, its .apk.bin and the
# loader plus libc it preloads are extracted (the rest of the SDK is unused).
sdk_dir=openwrt-sdk-25.12.6-mediatek-filogic_gcc-14.3.0_musl.Linux-x86_64
sdk_file=$sdk_dir.tar.zst
sdk_sha=1c04ac47bdfc361d6aab299eb520d570e368013dedcb8d29cf39dc7168ae642e
sdk_url=https://downloads.openwrt.org/releases/25.12.6/targets/mediatek/filogic/$sdk_file
sdk_members="staging_dir/host/bin/apk
staging_dir/host/bin/.apk.bin
staging_dir/host/lib/runas.so
staging_dir/host/lib/ld-linux-x86-64.so.2
staging_dir/host/lib/libc.so.6
staging_dir/host/lib/libpthread.so.0"

# QEMU user-mode emulator, static aarch64-on-x86_64 build from the
# multiarch/qemu-user-static release.
qemu_file=qemu-aarch64-static
qemu_sha=dce64b2dc6b005485c7aa735a7ea39cb0006bf7e5badc28b324b2cd0c73d883f
qemu_url=https://github.com/multiarch/qemu-user-static/releases/download/v7.2.0-1/$qemu_file

# LuCI host po2lmo: po2lmo.c, lib/lmo.[ch] and lib/plural_formula.y, plus the
# bundled lemon parser generator used to turn the grammar into C.
luci_rev=128a7812f4be233c5dd7f7466f534fd888785caf
luci_url=https://raw.githubusercontent.com/openwrt/luci/$luci_rev/modules/luci-base/src

say() { printf '== %s\n' "$*"; }
die() { printf 'bootstrap-tools: %s\n' "$*" >&2; exit 1; }
sha() { sha256sum "$1" | cut -d' ' -f1; }

# get <file> <url> <sha256>: keep an already verified copy, else download it
get() {
  _f=$1 _u=$2 _s=$3
  if [ -f "$_f" ] && [ "$(sha "$_f")" = "$_s" ]; then
    return 0
  fi
  say "download $_u"
  mkdir -p "$(dirname "$_f")"
  rm -f "$_f" "$_f.part"
  curl -fsSL --retry 3 --retry-delay 5 -o "$_f.part" "$_u" || die "download failed: $_u"
  [ "$(sha "$_f.part")" = "$_s" ] || die "checksum mismatch: $_u"
  mv "$_f.part" "$_f"
}

# --- preflight ---------------------------------------------------------------
for tool in curl tar zstd cc sha256sum python3; do
  command -v "$tool" >/dev/null 2>&1 || die "required host tool not found: $tool"
done

# --- rust --------------------------------------------------------------------
if [ ! -x "$tools/rust/bin/rustc" ]; then
  say "install rust $rust_version + aarch64-unknown-linux-musl std"
  get "$dl/$rustc_tar" "$rust_url/$rustc_tar" "$rustc_sha"
  get "$dl/$std_tar" "$rust_url/$std_tar" "$std_sha"
  rm -rf "$tools/rust" "$tools/.rust-unpack"
  mkdir -p "$tools/.rust-unpack"
  tar -xf "$dl/$rustc_tar" -C "$tools/.rust-unpack"
  tar -xf "$dl/$std_tar" -C "$tools/.rust-unpack"
  "$tools/.rust-unpack/${rustc_tar%.tar.xz}/install.sh" \
    --prefix="$tools/rust" --disable-ldconfig --components=rustc >/dev/null
  "$tools/.rust-unpack/${std_tar%.tar.xz}/install.sh" \
    --prefix="$tools/rust" --disable-ldconfig \
    --components=rust-std-aarch64-unknown-linux-musl >/dev/null
  rm -rf "$tools/.rust-unpack"
fi
[ -x "$tools/rust/bin/rustc" ] || die "rustc is not installed under $tools/rust"
[ -d "$tools/rust/lib/rustlib/aarch64-unknown-linux-musl/lib" ] ||
  die "aarch64-unknown-linux-musl std is not installed under $tools/rust"

# --- host apk (apk-tools 3) --------------------------------------------------
if [ ! -x "$tools/apk/bin/apk" ] || [ ! -f "$tools/apk/bin/.apk.bin" ]; then
  say "extract host apk from $sdk_file"
  get "$dl/$sdk_file" "$sdk_url" "$sdk_sha"
  rm -rf "$tools/apk"
  mkdir -p "$tools/apk"
  members=
  for m in $sdk_members; do
    members="$members $sdk_dir/$m"
  done
  # shellcheck disable=SC2086 # the member list is deliberately word-split
  tar --zstd -xf "$dl/$sdk_file" -C "$tools/apk" --strip-components=3 $members
fi
"$tools/apk/bin/apk" --version | grep -q '^apk-tools 3\.' ||
  die "host apk under $tools/apk is not apk-tools 3"

# --- qemu user-mode ----------------------------------------------------------
if [ ! -x "$tools/qemu/$qemu_file" ]; then
  get "$tools/qemu/$qemu_file" "$qemu_url" "$qemu_sha"
  chmod +x "$tools/qemu/$qemu_file"
fi
"$tools/qemu/$qemu_file" --version >/dev/null 2>&1 ||
  die "$qemu_file does not run on this host"

# --- luci po2lmo -------------------------------------------------------------
if [ ! -x "$tools/po/po2lmo" ]; then
  say "build po2lmo from LuCI $luci_rev"
  src=$tools/po/src
  get "$src/po2lmo.c" "$luci_url/po2lmo.c" \
    567caad86e85332a026bc502e10f3f16eb5ef8cb0a7637623217c1a1ba2111ef
  get "$src/lib/lmo.c" "$luci_url/lib/lmo.c" \
    1c42aaa581a2a9f6333bce2acd39d3651765b74f6f2513af0a3e295434b06153
  get "$src/lib/lmo.h" "$luci_url/lib/lmo.h" \
    0cba114fdc0588cd2d372881c1380ae4f4736043aef0d029dfa486c4dde87206
  get "$src/lib/plural_formula.y" "$luci_url/lib/plural_formula.y" \
    92b89b38b4076dd2ce093784ba781cbb405f3d7fa6068e05ac6ff0e4cb3bdc01
  get "$src/contrib/lemon.c" "$luci_url/contrib/lemon.c" \
    2db13d122c17fa204073aec232a1949714b8c8df6e150b8727557750b5848e35
  get "$src/contrib/lempar.c" "$luci_url/contrib/lempar.c" \
    f0a1197034470e664534f49955e11be36573a76fcb3363a65bbd2abbd0f03968
  rm -f "$tools/po/po2lmo"
  (
    cd "$src"
    cc -std=gnu17 -o contrib/lemon contrib/lemon.c
    ./contrib/lemon -q lib/plural_formula.y >/dev/null
    cc -O2 -o "$tools/po/po2lmo" po2lmo.c lib/lmo.c lib/plural_formula.c
  )
fi
[ -x "$tools/po/po2lmo" ] || die "po2lmo was not built under $tools/po"

# --- report ------------------------------------------------------------------
say "tools ready: $tools"
printf '   rustc  %s\n' "$("$tools/rust/bin/rustc" --version)"
printf '   apk    %s\n' "$("$tools/apk/bin/apk" --version)"
printf '   qemu   %s\n' "$("$tools/qemu/$qemu_file" --version | head -1)"
printf '   po2lmo %s bytes, sha256 %s\n' \
  "$(wc -c <"$tools/po/po2lmo")" "$(sha "$tools/po/po2lmo")"
