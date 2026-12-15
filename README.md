# WrtSense

A local network client monitor for OpenWrt, built into LuCI.

See who's connected, how their Wi-Fi connection is performing, and how much traffic each station is moving — without sending monitoring data outside your network.

**0.1.0-r12** · Prerelease · MIT · Dexjack

[Releases](https://github.com/Dexjack/WrtSense/releases) · [Русский — быстрый старт](#быстрый-старт)

![Bootstrap: device list](docs/screenshots/bootstrap.png) ![Proton2025: device card](docs/screenshots/proton.png)

*Synthetic data. [Theme credits](THIRD_PARTY_NOTICES.md#documentation-screenshots).*

## Features

- **My Network** — a dedicated client overview in LuCI.
- **Wi-Fi band** — see the current band of connected wireless clients.
- **Signal strength** — check the reported signal for each station.
- **Live throughput** — monitor traffic per wireless station.
- **Custom labels and icons** — make your devices easier to recognize.
- **Local monitoring** — no external monitoring service required.

## Understanding throughput

WrtSense measures traffic flowing through each wireless station, including local network traffic.

This is not the negotiated Wi-Fi link speed (PHY rate), and it is not limited to Internet traffic. A file transfer between two devices on your LAN can also appear in the throughput readings.

## Prerequisites

- OpenWrt 25.12 or 24.10.
- Package architecture: `aarch64_cortex-a53`.
- LuCI installed.
- SSH access with administrative privileges.

Check your OpenWrt release and package architecture:

```sh
cat /etc/openwrt_release
```

Look for `DISTRIB_RELEASE` and `DISTRIB_ARCH`.

## Choose your package

Download the matching package from [GitHub Releases](https://github.com/Dexjack/WrtSense/releases).

- **OpenWrt 25.12 — recommended**
  APK · `aarch64_cortex-a53` · `apk`

- **OpenWrt 24.10 — legacy**
  IPK · `aarch64_cortex-a53` · `opkg`

Both packages belong to the same WrtSense release. Choose one based on your OpenWrt version.

## Installation

Before installing or upgrading, back up your existing configuration, custom labels and icon assignments.

Download the package and `SHA256SUMS` from the same release. Verify the package checksum before installation:

```sh
sha256sum --ignore-missing -c SHA256SUMS
```

Compare the result with the corresponding entry in `SHA256SUMS`.

Upload the verified package to `/tmp/` on your router, then connect over SSH.

### OpenWrt 25.12 — APK

```sh
apk add --allow-untrusted /tmp/luci-app-wrtsense-0.1.0-r12.apk
```

The APK is unsigned. `--allow-untrusted` permits installation of this local package without a trusted signing key. Only install packages from a source you trust.

### OpenWrt 24.10 — IPK (legacy)

```sh
opkg install /tmp/luci-app-wrtsense_0.1.0-r12_aarch64_cortex-a53.ipk
```

### Open WrtSense

Refresh LuCI and open **My Network**.

## Rollback and removal

Before removing WrtSense or reverting to an earlier release:

1. Back up `/etc/config/wrtsense` and, if present, `/etc/wrtsense/labels.tsv` separately.
2. Keep a copy of the previous compatible package.
3. Verify that your backup is accessible outside the router.

To remove WrtSense, use the installed package name, not the package filename.

**OpenWrt 25.12**

```sh
apk del luci-app-wrtsense
```

**OpenWrt 24.10**

```sh
opkg remove luci-app-wrtsense
```

To roll back, install the previous compatible package using the installation instructions above. Restore your backup if needed and check configuration compatibility.

Do not assume that configuration or custom device information will survive package removal.

## Privacy

WrtSense processes network monitoring data locally on your router.

Client information, signal readings, traffic measurements and custom labels are not sent to external services.

No cloud account is required.

## Быстрый старт

WrtSense — локальный монитор устройств домашней сети в интерфейсе LuCI.

Показывает текущий диапазон Wi-Fi, уровень сигнала и фактическую скорость передачи данных по беспроводным клиентам. Поддерживает собственные названия и иконки устройств.

**Выберите пакет для своей версии OpenWrt:**

- OpenWrt 25.12 — APK.
- OpenWrt 24.10 — IPK (legacy).

Архитектура обоих пакетов — `aarch64_cortex-a53`.

Скачайте пакет из [Releases](https://github.com/Dexjack/WrtSense/releases), сверьте контрольную сумму с `SHA256SUMS` и загрузите файл на роутер в `/tmp/`.

Перед обновлением сохраните конфигурацию, метки и настройки иконок.

**OpenWrt 25.12:**

```sh
apk add --allow-untrusted /tmp/luci-app-wrtsense-0.1.0-r12.apk
```

APK не подписан. Используйте пакет только из доверенного источника.

**OpenWrt 24.10:**

```sh
opkg install /tmp/luci-app-wrtsense_0.1.0-r12_aarch64_cortex-a53.ipk
```

Обновите страницу LuCI и откройте **My Network**.

Измеряемая скорость включает трафик внутри локальной сети. Это не скорость соединения Wi-Fi (PHY) и не только интернет-трафик.

Данные мониторинга не отправляются за пределы вашей сети.

## License

WrtSense is released under the [MIT License](LICENSE).

Copyright (c) 2026 Dexjack.

[Build from source](BUILD.md) · [Third-party notices](THIRD_PARTY_NOTICES.md) · [Data sources](DATA_SOURCES.md)
