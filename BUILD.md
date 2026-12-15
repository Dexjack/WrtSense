# Build WrtSense r12

Use a Linux build host with Rust 1.85.1 (`rustc`, bundled `rust-lld`, and the `aarch64-unknown-linux-musl` target), GNU tar/gzip, Python 3, QEMU user-mode (`qemu-aarch64-static`), OpenWrt 25.12.6 SDK host `apk` (apk-tools 3.0.5), and LuCI's host `po2lmo`. The build needs unprivileged user namespaces for `unshare -Ur`. Set absolute tool paths for your installation:

```sh
export RUSTC=/absolute/path/to/rustc
export APK=/absolute/path/to/sdk/staging_dir/host/bin/apk
export QEMU=/absolute/path/to/qemu-aarch64-static
export PO2LMO=/absolute/path/to/po2lmo
sh tools/filogic.sh test
sh tools/filogic.sh package
```

The build checks a synthetic snapshot and emits unsigned packages under `out/apk/` and `out/ipk/`. For an IPK-only build, run `sh tools/ipk/build-ipk.sh "$PWD"` with `RUSTC` and `PO2LMO` set as above. Nothing is installed on a router. The two packages carry the same application payload; their metadata and lifecycle hooks are specific to their package managers. The APK container can differ in timestamps between builds.

To compare payloads, extract an APK with host apk-tools and pass the resulting directory to the parity checker:

```sh
mkdir -p out/extracted-apk
unshare -Ur "$APK" extract --allow-untrusted --destination "$PWD/out/extracted-apk" \
  out/apk/luci-app-wrtsense-0.1.0-r12.apk
sh tools/ipk/check-parity.sh \
  out/ipk/luci-app-wrtsense_0.1.0-r12_aarch64_cortex-a53.ipk out/extracted-apk
```
