// SPDX-License-Identifier: MIT
// First profile: br-lan, one or more IPv4 subnets, one dnsmasq. No active probes.
import * as fs from 'fs';
import { cursor } from 'uci';
import { connect } from 'ubus';
let out = ARGV[0], cfg = cursor(), bus = connect();
function local_cmd(cmd) {
    let proc = fs.popen(cmd, 'r');
    if (!proc) die('cannot read network state');
    let text = proc.read('all');
    if (proc.close() != 0) die('network state failed');
    return text ?? '';
}
function write(key, value) {
    if (fs.writefile(out + '/' + key, value) == null) die('cannot stage snapshot');
}
function number(ip) {
    let parts=split(ip ?? '', '.');
    if (length(parts)!=4) return null;
    let n=0;
    for (let v in parts) {
        if (!match(v,/^[0-9]{1,3}$/) || +v>255) return null;
        n=n*256+(+v);
    }
    return n;
}
// br-lan may serve several IPv4 subnets: every inet line is one LAN segment.
// A global match returns one capture array per address, so no lease range is
// dropped when the bridge holds a second subnet.
let segments = [];
for (let entry in match(local_cmd('ip -4 addr show dev br-lan'), /inet ([0-9.]+)\/([0-9]+)/g) ?? []) {
    let addr = number(entry[1]), prefix = +entry[2];
    if (addr != null && prefix >= 1 && prefix <= 32) push(segments, { addr: addr, shift: 32 - prefix });
}
if (length(segments) == 0) die('no IPv4 LAN');
// A lease or reservation is LAN evidence only inside one of these subnets, and
// never for one of the router's own addresses. An address outside every br-lan
// subnet belongs to a foreign segment and stays out of the snapshot.
function lan(ip) {
    let n = number(ip);
    if (n == null) return false;
    let allowed = false;
    for (let s in segments) {
        if (n == s.addr) return false;
        if ((n >> s.shift) != (s.addr >> s.shift)) continue;
        if (s.shift > 1) {
            let mask = (1 << s.shift) - 1;
            if ((n & mask) == 0 || (n & mask) == mask) return false;
        }
        allowed = true;
    }
    return allowed;
}
let leases=[], reservations=[], stations=[], instances=[], traffic=[];
cfg.foreach('dhcp','dnsmasq',function(s){push(instances,s);});
if(length(instances)==1) {
    let path=instances[0].leasefile ?? '/tmp/dhcp.leases';
    for(let line in split(fs.readfile(path) ?? '', '\n')) {
        let fields=split(trim(line), /\s+/);
        if (length(fields)==5 && lan(fields[2])) push(leases,line);
    }
}
cfg.foreach('dhcp','host',function(s){
    if (!s.name || match(s.name,/[\r\n\t]/) || !lan(s.ip)) return;
    let macs=type(s.mac)=='array'?s.mac:[s.mac];
    for(let mac in macs) if (match(mac ?? '',/^[0-9a-fA-F:]{17}$/)) push(reservations,mac+'\t'+s.name);
});
// Hostapd sends a 32-bit value; accept either signed or unsigned decoding.
function dbm(value) {
    if (type(value) != 'int') return '';
    if (value >= 4294967169 && value <= 4294967295) value -= 4294967296;
    return value >= -127 && value <= -1 ? value : '';
}
// 64-bit byte totals as the access point sees them: tx grows while the client
// downloads, rx while it uploads. Anything that is not a real unsigned integer
// leaves the slot empty; a missing counter is never staged as zero.
function counter(value) {
    if (type(value) != 'int' || value < 0) return '';
    return value;
}
function aid(value) {
    if (type(value) != 'int' || value < 1 || value > 2007) return '';
    return value;
}
let wireless=bus.call('network.wireless','status',{}) ?? {};
for(let radio,info in wireless) {
    for(let bss in info.interfaces ?? []) {
        let networks=bss.config?.network;
        if (type(networks)=='array' && length(networks)==1) networks=networks[0];
        if (networks!='lan' || bss.config?.dynamic_vlan || !bss.ifname) continue;
        let status=bus.call('network.interface.lan','status',{});
        if (status?.l3_device!='br-lan') continue;
        let result=bus.call('hostapd.'+bss.ifname,'get_clients',{});
        let freq = type(result?.freq) == 'int' ? result.freq : '';
        for(let mac,sta in result?.clients ?? {}) {
            if(!match(mac,/^[0-9a-fA-F:]{17}$/)) continue;
            let linked = sta.assoc && sta.authorized && !sta.vlan_id;
            if(linked)
                push(stations,mac+'\t1\t1\t'+dbm(sta.signal)+'\t'+freq);
            // One row per eligible BSS per MAC, with the same identity even when
            // this BSS has nothing usable to report: the snapshot side then sees
            // a client that two LAN BSSes claim at once.
            push(traffic,mac+'\t'+bss.ifname+'\t'+(linked?aid(sta.aid):'')+'\t'+
                (linked?counter(sta.bytes?.rx):'')+'\t'+(linked?counter(sta.bytes?.tx):''));
        }
    }
}
write('leases',join('\n',leases));
write('neighbors',local_cmd('ip -4 neigh show')+'\n'+local_cmd('ip -6 neigh show'));
write('stations',join('\n',stations));
write('reservations',join('\n',reservations));
write('traffic',join('\n',traffic));
