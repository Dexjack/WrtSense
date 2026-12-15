# Third-party notices — WrtSense `luci-app-wrtsense` 0.1.0-r12 (ARM64 binary release)

Applies to `luci-app-wrtsense-0.1.0-r12.apk` and `luci-app-wrtsense_0.1.0-r12_aarch64_cortex-a53.ipk`. Both unsigned packages carry the same ARM64 executable and application files. The project MIT license covers original WrtSense contributions only. Full third-party license texts are in `WrtSense-0.1.0-r12-licenses.zip` on the release page.

---

## 1. Statically linked third-party code in `usr/bin/wrtsense`

The binary is a static, stripped `ELF 64-bit LSB executable, ARM aarch64`, no dynamic section
(`readelf -d`: "There is no dynamic section in this file"). Its LLD link map — produced by a rebuild
whose output is byte-identical (SHA-256 `6b50c0e7ef79c43e8827fba5b59df42d33af83d015cf453a705661676ae83cc0`)
to the ELF inside both packages — lists exactly these non-project inputs:

| Component | Version | License (upstream declaration) | Text in this archive |
|---|---|---|---|
| Rust `std`, `core`, `alloc`, `panic_unwind` (Rust Project) | 1.85.1, commit `4eb161250e340c8f48f66e2b929ef4a5bed7c181` | Apache-2.0 OR MIT | `LICENSES/Rust-1.85.1/` (`COPYRIGHT.txt`, `LICENSE-MIT.txt`, `LICENSE-APACHE.txt`) |
| `addr2line` | 0.22.0 | Apache-2.0 OR MIT | `LICENSES/crates/addr2line-0.22.0/` |
| `adler` | 1.0.2 | 0BSD OR MIT OR Apache-2.0 | `LICENSES/crates/adler-1.0.2/` |
| `compiler_builtins` | 0.1.140 | `MIT AND Apache-2.0 WITH LLVM-exception AND (MIT OR Apache-2.0)` (compound) | `LICENSES/crates/compiler_builtins-0.1.140/LICENSE.txt` (the crate's own combined text, unmodified) |
| `gimli` | 0.29.0 | MIT OR Apache-2.0 | `LICENSES/crates/gimli-0.29.0/` |
| `miniz_oxide` | 0.7.4 | MIT OR Zlib OR Apache-2.0 | `LICENSES/crates/miniz_oxide-0.7.4/` |
| `object` | 0.36.7 | Apache-2.0 OR MIT | `LICENSES/crates/object-0.36.7/` |
| `rustc-demangle` | 0.1.24 | MIT/Apache-2.0 | `LICENSES/crates/rustc-demangle-0.1.24/` |
| musl `libc.a` + `crt1.o`, `crti.o`, `crtn.o` (from the target's self-contained sysroot) | musl 1.2.3, with the two CVE-2025-26519 patches that rust-lang/rust applies in `src/ci/docker/scripts/musl.sh` at commit `4eb1612` | MIT (musl `COPYRIGHT` also carries the notices of the components musl bundles) | `LICENSES/musl-1.2.3/COPYRIGHT.txt` |
| LLVM `libunwind.a` (from the same sysroot) | LLVM 19.1.7, `rust-lang/llvm-project` commit `7e8c93c87c611f21d9bd95100563392f4c18bfe7` | Apache-2.0 WITH LLVM-exception (plus the historical notices named in its `LICENSE.TXT`) | `LICENSES/LLVM-19.1.7/libunwind-LICENSE.TXT` |
| LLVM compiler-rt `crtbegin.o` (from the same sysroot) | same LLVM 19.1.7 commit; built from `compiler-rt/lib/builtins/crtbegin.c` (its `__do_init` / `__do_fini` / `__cxa_finalize` symbols match the object) with the host GCC 9.4.0 | Apache-2.0 WITH LLVM-exception | `LICENSES/LLVM-19.1.7/compiler-rt-LICENSE.TXT` |

**License options relied on where a choice exists.** Rust, `addr2line`, `gimli`, `object`,
`rustc-demangle`, `libc`: Apache-2.0 is relied on and both texts are shipped, so either option
remains satisfied. `adler`: MIT. `miniz_oxide`: MIT. `compiler_builtins` has no choice — its
compound text is shipped verbatim. Nothing here is relicensed under the project's MIT.

**Present in the 1.85.1 sysroot but NOT linked into this binary** (0 references in the link map, so
no notice is strictly required; `libc` texts are shipped for completeness only because its source
paths appear inside `libstd`'s metadata): Rust `libc` 0.2.169, `unwind`, `hashbrown` 0.15.2,
`memchr` 2.7.4, `cfg_if` 1.0.0, `std_detect`, `panic_abort`, `profiler_builtins`, `test`,
`getopts` 0.2.21, `unicode_width` 0.2.0, `proc_macro`, `rustc_std_workspace_*`, `sysroot`.

**`libc` crate note.** `libstd`'s build metadata contains `/rust/deps/libc-0.2.169` source paths,
but `liblibc-*.rlib` is not an input of this link. The Rust `libc` bindings crate must not be
confused with musl's `libc.a`, which *is* linked.

**In-binary provenance markers** (`.comment` section of the shipped ELF):
`Linker: LLD 19.1.7 (/checkout/src/llvm-project/llvm 7e8c93c87c611f21d9bd95100563392f4c18bfe7)`,
`rustc version 1.85.1 (4eb161250 2025-03-15)`, `GCC: (GNU) 9.4.0` (the compiler that built the musl
`libc.a`/CRT objects). The `libstd` metadata additionally embeds
`/rustc/4eb161250e340c8f48f66e2b929ef4a5bed7c181/library/...` source paths.

---

## 2. Not redistributed, but required on the target

The package declares `depends: jsonfilter luci-base rpcd ubus ucode ucode-mod-fs ucode-mod-ubus
ucode-mod-uci !wrtsense`. Those programs are supplied by the OpenWrt firmware and are not part of
this APK: OpenWrt / LuCI (https://github.com/openwrt/openwrt, https://github.com/openwrt/luci),
rpcd/ubus/ucode, `jsonfilter`. The LuCI themes (Bootstrap, Proton2025) that render
`www/luci-static/resources/view/wrtsense/network.js` are likewise firmware packages; no theme CSS,
SVG, font or logo file is inside either package.

Build-time tools that are **not** redistributed and whose licenses therefore do not extend to this
package: `rustc`/`rust-lld` 1.85.1, the OpenWrt SDK 25.12.6, host `apk` (apk-tools 3.0.5), and
`po2lmo` — `OpenWrt LuCI po2lmo source`, "lmo - Lua Machine Objects - PO to LMO conversion tool,
Copyright (C) 2009-2012 Jo-Philipp Wich, Apache-2.0". The generated
`usr/lib/lua/luci/i18n/wrtsense.ru.lmo` contains only this project's own `msgid`/`msgstr` pairs from
`luci/ru.po`. Python, Node.js, Chromium, QEMU and Playwright core 1.59.1 (Apache-2.0) were used for
tests, never shipped.

---

## 3. Project-owned content embedded in the binary

`models.tsv` (11 rows) and `icons.tsv` (12 rows) are compiled in with `include_str!`: the whole text
of both files is byte-for-byte present in `usr/bin/wrtsense`, including vendor model names and two
Samsung / one Google support URLs. Per the project owner's decision these two tables, and the inline
SVG glyph paths in `luci/network.js`, are **project-owned** and are shipped unchanged in r12. They
are therefore covered by `LICENSE` (project MIT) as far as the project can grant it, and are listed
here for transparency, not as third-party material.

Trademarks: Samsung, Google, Pixel, Galaxy, Apple, Xiaomi, Redmi and other names that appear in the
tables and keyword lists are the property of their respective owners and are used descriptively; no
affiliation or endorsement is implied. No vendor logo, image or font file is included.

No MAC-prefix database is shipped: the local `vendors.csv`
(`b3831c2454670d3461adf6a8b8c7d11a5b5d0d553c2de5995ebcaf1e984515ff`) and `vendors.bin`
(`9634a740d1d71d2fd6019fb352a6aa243c7a48f9f36113d029f614d869e867a8`) are neither copied into the
package nor embedded in the ELF. The only occurrence of the format magic `WVO1` in the binary is the
error string `invalid WVO1 database` from `vendor.rs`; `vendor.rs` is a decoder, not data. See
`DATA_SOURCES.md`.

---

## 4. What this package is not

- Not signed. `apk verify` reports `UNTRUSTED signature`; `apk verify --allow-untrusted` reports `OK`.
  Signing is out of scope for this bundle.
- No upstream license text here is a grant from the project, and the project's MIT license is not a
  grant for the upstream components.
- This notice makes no claim about content that is not in the package (no screenshots, no themes, no
  fonts, no `design/` demo, no build logs, no SDK).

## Documentation screenshots

Only synthetic screenshots are included in the repository. No third-party theme code, fonts or separate artwork is bundled.

- [LuCI Bootstrap](https://github.com/openwrt/luci/tree/75a306d/themes/luci-theme-bootstrap), package `26.288.56989~75a306d`, © 2012 Nut & Bolt / David Menting, based on Bootstrap v1.4.0 © 2011 Twitter, Inc. Apache-2.0.
- [Proton2025](https://github.com/ChesterGoodiny/luci-theme-proton2025/tree/ce373fe61dd6a199f0ce9e29036492164e03194a), © 2025–2026 ChesterGoodiny, Apache-2.0 with upstream NOTICE.
