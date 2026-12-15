#!/bin/sh
# Evidence: the IPK carries exactly the same 10 files as the r12 APK, with the
# same bytes and the same modes (payload parity), and the binary equals the
# release payload bit for bit.
set -eu
ipk=${1:?usage: check-parity.sh <ipk> <extracted-apk-directory>}
apkref=${2:?usage: check-parity.sh <ipk> <extracted-apk-directory>}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/data" "$work/ctl" "$work/lists"
tar xzf "$ipk" -C "$work/ctl"
tar xzf "$work/ctl/data.tar.gz" -C "$work/data"
tar xzf "$work/ctl/control.tar.gz" -C "$work/ctl"
echo "== IPK: $ipk"
echo "   sha256 $(sha256sum "$ipk" | cut -d' ' -f1)"
echo "== outer members: $(tar tzf "$ipk" | tr '\n' ' ')"
echo "== control members: $(tar tzf "$work/ctl/control.tar.gz" | tr '\n' ' ')"
echo "== file-by-file parity with the r12 APK payload"
fail=0
( cd "$work/data" && find . \( -type f -o -type l \) -printf '%P\n' | sort ) >"$work/lists/ipk"
( cd "$apkref" && find . \( -type f -o -type l \) -printf '%P\n' | sort ) >"$work/lists/apk"
diff -u "$work/lists/apk" "$work/lists/ipk" || fail=1
while read -r f; do
    a=$(sha256sum "$apkref/$f" | cut -d' ' -f1)
    b=$(sha256sum "$work/data/$f" | cut -d' ' -f1)
    am=$(stat -c '%a' "$apkref/$f"); bm=$(stat -c '%a' "$work/data/$f")
    if [ "$a" = "$b" ] && [ "$am" = "$bm" ]; then
        echo "same  mode=$am sha256=$b  $f"
    else
        echo "DIFF  apk=$am:$a ipk=$bm:$b $f"; fail=1
    fi
done <"$work/lists/ipk"
echo "== payload entries: $(wc -l <"$work/lists/ipk")"
echo "== owners in data.tar.gz: $(tar tvzf "$work/ctl/data.tar.gz" | awk '{print $2}' | sort -u | tr '\n' ' ')"
[ "$fail" = 0 ] && echo "PASS: IPK payload == r12 APK payload" || echo "FAIL: payload differs"
exit $fail
