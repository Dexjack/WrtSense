#!/bin/sh
# SPDX-License-Identifier: MIT
# Build and check the unsigned ARM64 packages of one checkout:
# tests -> APK + IPK -> payload parity -> SHA256SUMS. Nothing is installed on a
# router, nothing is published: the result stays in out/.
#
# Usage: sh tools/ci/package-parity.sh <tools-dir>
#   <tools-dir>  output of tools/ci/bootstrap-tools.sh
# Environment:
#   WS_ROOT  command prefix that gives apk mkpkg/extract root. Default:
#            "unshare -Ur" where unprivileged user namespaces work, else
#            "sudo -n" (Ubuntu 24.04 restricts them unless the host allows it).
set -eu

tools=${1:?usage: package-parity.sh <tools-dir>}
tools=$(cd "$tools" && pwd)
cd "$(dirname "$0")/../.."

RUSTC=$tools/rust/bin/rustc
APK=$tools/apk/bin/apk
QEMU=$tools/qemu/qemu-aarch64-static
PO2LMO=$tools/po/po2lmo
for tool in "$RUSTC" "$APK" "$QEMU" "$PO2LMO"; do
  [ -x "$tool" ] ||
    { echo "package-parity: missing $tool (run tools/ci/bootstrap-tools.sh first)" >&2; exit 1; }
done

# apk mkpkg and apk extract want root: an unprivileged user namespace is the
# documented way (BUILD.md), a plain root prefix is the fallback for hosts
# where unprivileged user namespaces are unavailable or restricted.
if [ -z "${WS_ROOT:-}" ]; then
  if unshare -Ur true 2>/dev/null; then
    WS_ROOT="unshare -Ur"
  else
    WS_ROOT="sudo -n"
  fi
fi
if [ "$WS_ROOT" = "sudo -n" ] && ! sudo -n true 2>/dev/null; then
  echo "package-parity: no unprivileged user namespace and no passwordless sudo" >&2
  exit 1
fi
export WS_ROOT RUSTC APK QEMU PO2LMO
echo "== apk root prefix: $WS_ROOT"

# Files that root creates in out/ are handed back so the tree stays removable.
give_back() {
  [ "$WS_ROOT" = "sudo -n" ] || return 0
  [ -e out ] && sudo -n chown -R "$(id -u):$(id -g)" out
}

echo "== tests"
sh tools/filogic.sh test

echo "== packages (unsigned APK + IPK, same checkout)"
sh tools/filogic.sh package
give_back

apk=
for f in out/apk/luci-app-wrtsense-*.apk; do
  [ -f "$f" ] || continue
  [ -z "$apk" ] || { echo "package-parity: more than one .apk in out/apk" >&2; exit 1; }
  apk=$f
done
[ -n "$apk" ] || { echo "package-parity: no .apk in out/apk" >&2; exit 1; }
ipk=
for f in out/ipk/luci-app-wrtsense_*.ipk; do
  [ -f "$f" ] || continue
  [ -z "$ipk" ] || { echo "package-parity: more than one .ipk in out/ipk" >&2; exit 1; }
  ipk=$f
done
[ -n "$ipk" ] || { echo "package-parity: no .ipk in out/ipk" >&2; exit 1; }

echo "== extract $apk"
rm -rf out/extracted-apk
mkdir -p out/extracted-apk
# shellcheck disable=SC2086 # WS_ROOT is a command prefix, not a single path
$WS_ROOT "$APK" extract --allow-untrusted --destination "$PWD/out/extracted-apk" "$apk"
give_back

echo "== payload parity: $ipk vs $apk"
sh tools/ipk/check-parity.sh "$ipk" out/extracted-apk

echo "== checksums"
rm -f out/SHA256SUMS
(
  cd out
  sha256sum "${apk#out/}" "${ipk#out/}" >SHA256SUMS
  cat SHA256SUMS
  sha256sum -c SHA256SUMS
)

echo "== artifacts"
ls -l "$apk" "$ipk" out/SHA256SUMS
