#!/bin/sh
# Disposable user, network, mount and PID namespaces. No LAN interfaces.
set -eu
cd "$(dirname "$0")/.."
if [ "${1:-}" != isolated ]; then
 exec unshare -Urnmpf sh tools/openwrt-test.sh isolated
fi
root=$(mktemp -d "$PWD/out/lab.XXXXXX")
mount -t tmpfs -o size=128M tmpfs "$root"
tar xzf out/tool/openwrt-25.12.6-x86-64-rootfs.tar.gz --no-same-owner -C "$root"
mount -t proc proc "$root/proc"
for i in null urandom random; do touch "$root/dev/$i"; mount --bind /dev/$i "$root/dev/$i"; done
ip link add br-lan type dummy
ip addr add 192.0.2.1/24 dev br-lan
# One bridge, two IPv4 subnets: the second address is the router's own in it.
ip addr add 203.0.113.1/24 dev br-lan
ip addr add 203.0.113.2/24 dev br-lan
ip link set br-lan up
ip neigh add 192.0.2.9 lladdr 02:00:00:00:00:09 nud permanent dev br-lan
ip neigh add 203.0.113.21 lladdr 02:00:00:00:00:21 nud reachable dev br-lan
cp "${WS_PACKAGE:-out/lab-apk/luci-app-wrtsense-0.1.0-r12.apk}" "$root/tmp/"
chroot "$root" /bin/sh -eu <<'LAB'
apk --repositories-file /dev/null --no-network --force-non-repository --allow-untrusted add /tmp/*.apk
test -s /www/luci-static/resources/view/wrtsense/network.js
test ! -e /usr/share/wrtsense/vendors.bin
test -x /usr/bin/wrtsense
test "$(uci get wrtsense.main.mdns)" = 0
/usr/libexec/wrtsense-worker prepare
test ! -e /tmp/wrtsense/mdns.tsv
test -s /usr/share/wrtsense/collect.uc
export TMPDIR=/tmp
mkdir -p /var/run/ubus /var/lock
ubusd &
sleep 1
rpcd &
sleep 1
ucode - <<'WIFI' &
import { connect, error } from 'ubus';
import { init, run } from 'uloop';
import { readfile } from 'fs';
init();
const b = connect();
const objects = [];
function publish(name, method, result) {
    const obj = b.publish(name, { [method]: { call: (req) => req.reply(type(result) == 'function' ? result() : result), args: {} } });
    if (!obj) die(name + ': ' + error());
    push(objects, obj);
}
function iface(ifname, network) { return { ifname, config: { network: [network] } }; }
function sta(signal, extra) { return { assoc: true, authorized: true, signal, ...(extra ?? {}) }; }
publish('network.interface.lan', 'status', { l3_device: 'br-lan' });
publish('network.wireless', 'status', { r0: { interfaces: [
    iface('ws24','lan'), iface('ws5','lan'), iface('wsguest','guest'),
] } });
publish('hostapd.ws24', 'get_clients', () => ({ freq: 2412, clients: {
    '02:00:00:00:00:41': sta(-62, { aid: 1, bytes: readfile('/tmp/ws-lab-counters') ?
        { rx: 105000, tx: 490000 } : { rx: 65000, tx: 320000 }, rate: { rx: 123000, tx: 456000 } }),
    '02:00:00:00:00:42': sta(0),
    '02:00:00:00:00:43': sta(-45), '02:00:00:00:00:44': sta(-70, { authorized: false }),
    '02:00:00:00:00:45': sta(-50, { vlan_id: 2 }),
} }));
publish('hostapd.ws5', 'get_clients', { freq: 5180, clients: {
    '02:00:00:00:00:46': sta(4294967220), '02:00:00:00:00:43': sta(-72),
} });
publish('hostapd.wsguest', 'get_clients', { freq: 2412, clients: {
    '02:00:00:00:00:47': sta(-37),
} });
run();
WIFI
wifi=$!
sleep 1
ubus call hostapd.ws24 get_clients >/dev/null
ubus -v list wrtsense
/etc/init.d/wrtsense enable
test -L /etc/rc.d/S97wrtsense
/etc/init.d/wrtsense disable
uci set dhcp.ws1=host
uci set dhcp.ws1.mac=02:00:00:00:00:09
uci set dhcp.ws1.ip=192.0.2.9
uci set dhcp.ws1.name=Office-iPhone
uci set dhcp.ws2=host
uci set dhcp.ws2.mac=02:00:00:00:00:22
uci set dhcp.ws2.ip=203.0.113.22
uci set dhcp.ws2.name=Printer-LAN2
uci set dhcp.ws3=host
uci set dhcp.ws3.mac=02:00:00:00:00:23
uci set dhcp.ws3.ip=203.0.113.1
uci set dhcp.ws3.name=OwnGatewayRes
uci set dhcp.ws4=host
uci set dhcp.ws4.mac=02:00:00:00:00:24
uci set dhcp.ws4.ip=198.51.100.24
uci set dhcp.ws4.name=ForeignRes
uci commit dhcp
printf '0 02:00:00:00:00:09 192.0.2.9 phone *\n0 02:00:00:00:00:11 192.0.2.11 MacBook-Pro *\n0 02:00:00:00:00:12 198.51.100.10 Guest *\n0 02:00:00:00:00:21 203.0.113.21 Tablet-LAN2 *\n0 02:00:00:00:00:22 203.0.113.22 Cups *\n0 02:00:00:00:00:23 203.0.113.23 Probe23 *\n0 02:00:00:00:00:24 203.0.113.24 Probe24 *\n0 02:00:00:00:00:31 203.0.113.1 OwnAddress *\n0 02:00:00:00:00:32 192.0.2.1 OwnAddressPrimary *\n0 02:00:00:00:00:33 198.51.100.33 ForeignLease *\n0 02:00:00:00:00:34 203.0.113.2 OwnAddressAlias *\n0 02:00:00:00:00:35 203.0.113.255 ForeignBroadcast *\n' >/tmp/dhcp.leases
/usr/libexec/wrtsense-worker once
snapshot=$(ubus call wrtsense list)
printf '%s\n' "$snapshot"
case "$snapshot" in *Guest*) exit 7;; esac
# Neither the router's own addresses nor any foreign segment is a client.
case "$snapshot" in *OwnAddress*) exit 10;; esac
case "$snapshot" in *Foreign*) exit 11;; esac
# Reservations in those two cases must not label a row either.
case "$snapshot" in *OwnGatewayRes*) exit 12;; esac
printf '%s' "$snapshot" | grep -q Office-iPhone
printf '%s' "$snapshot" | grep -q MacBook-Pro
printf '%s' "$snapshot" | grep -q Tablet-LAN2
printf '%s' "$snapshot" | grep -q Printer-LAN2
SNAPSHOT="$snapshot" ucode -e '
    let rows = {};
    for (let row in json(getenv("SNAPSHOT")).devices) rows[row.mac] = row;
    for (let sample in [["41", -62, 2412], ["42", null, 2412], ["43", null, null], ["46", -76, 5180]]) {
        let row = rows["02:00:00:00:00:" + sample[0]];
        if (!row?.wifi || !("signal_dbm" in row) || !("frequency_mhz" in row) ||
            row.signal_dbm !== sample[1] || row.frequency_mhz !== sample[2]) die("unexpected Wi-Fi sample " + sample[0]);
    }
    for (let suffix in ["44", "45", "47"])
        if (rows["02:00:00:00:00:" + suffix]) die("unscoped Wi-Fi client " + suffix);
'
printf 'PASS: scoped hostapd signal and frequency via OpenWrt ubus\n'
ubus call wrtsense set '{"zone":"br-lan","mac":"02:00:00:00:00:09","name":"Мой телефон","icon":"watch"}' | grep -q true
ubus call wrtsense list | grep -q 'Мой телефон'
ubus call wrtsense list | grep -q 'watch'
if ubus call wrtsense set '{"zone":"br-guest","mac":"02:00:00:00:00:09","name":"Wrong","icon":"phone"}' | grep -q true; then exit 8; fi
ubus call wrtsense set '{"zone":"br-lan","mac":"02:00:00:00:00:09","name":"","icon":""}' | grep -q true
ubus call wrtsense list | grep -q Office-iPhone
/usr/libexec/wrtsense-worker &
worker=$!
sleep 1
show_traffic() {
    SNAPSHOT="$(ubus call wrtsense list)" ucode -e '
        let row;
        for (let device in json(getenv("SNAPSHOT")).devices)
            if (device.mac == "02:00:00:00:00:41") row = device;
        if (!row?.wifi || !("download_bps" in row) || !("upload_bps" in row) || !("traffic_interval_seconds" in row))
            die("missing Wi-Fi throughput contract");
        if (ARGV[0] == "first") {
            if (row.download_bps !== null || row.upload_bps !== null || row.traffic_interval_seconds !== null)
                die("one sample should not report speed");
        } else {
            let seconds = row.traffic_interval_seconds;
            if (type(seconds) != "int" || seconds < 1 || seconds > 30 ||
                row.download_bps !== int(1360000 / seconds) || row.upload_bps !== int(320000 / seconds))
                die("unexpected Wi-Fi traffic: " + sprintf("%J", row));
        }
    ' "$1"
}
show_traffic first
printf 1 >/tmp/ws-lab-counters
printf '0 02:00:00:00:00:15 192.0.2.15 New-iPad *\n' >>/tmp/dhcp.leases
sleep 11
show_traffic second
printf 'PASS: scoped Wi-Fi byte deltas via OpenWrt ubus (AP TX download, AP RX upload)\n'
ubus call wrtsense list | grep -q New-iPad
grep -q Tablet-LAN2 /tmp/wrtsense/names.tsv
kill "$worker"
kill "$wifi"
apk --repositories-file /dev/null --no-network del luci-app-wrtsense
test ! -e /usr/bin/wrtsense && test ! -e /www/luci-static/resources/view/wrtsense/network.js || exit 9
printf 'PASS: OpenWrt rpcd/ubus + Rust + UCI + scope + write/reset\n'
LAB
