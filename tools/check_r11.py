"""Cross-process r11 probe: a disputed address must never delete the device,
transfer evidence across the conflict or turn a lease into a connected device.

Usage: python3 tools/check_r11.py [QEMU] path/to/wrtsense

No network, no router, no real addresses: every input is a synthetic snapshot in
a temporary directory (locally administered MACs 02:.., RFC 5737 192.0.2.x).
"""
import json, os, pathlib, subprocess as sp, sys, tempfile, time

ME = sys.argv[1:]
ZONE = 'br-lan'
NOW = '100'
SEEN, PARKED = '02:00:00:00:00:01', '02:00:00:00:00:28'
NAMES_HEADER = '# wrtsense names v2: zone\tmac\tname\tage_s\tsnap_s'


def check(cond, why):
    if not cond:
        raise SystemExit('FAIL: ' + why)


def env_for(env=None, ramdir=None, readonly=False):
    e = dict(os.environ)
    for key in ('WRTSENSE_RAM', 'WRTSENSE_MDNS', 'WRTSENSE_READONLY'):
        e.pop(key, None)
    if ramdir is not None:
        e['WRTSENSE_RAM'] = str(ramdir)
    if readonly:
        e['WRTSENSE_READONLY'] = '1'
    e.update(env or {})
    return e


with tempfile.TemporaryDirectory() as tmp:
    root = pathlib.Path(tmp)
    work = root / 'work'
    work.mkdir()
    ram = root / 'ram'
    ram.mkdir(mode=0o700)
    os.chmod(ram, 0o700)

    def fixture(leases='', neighbors='', stations='', reservations=''):
        for name, text in (('leases', leases), ('neighbors', neighbors),
                           ('stations', stations), ('reservations', reservations)):
            (work / name).write_text(text)
        (work / 'labels.tsv').unlink(missing_ok=True)

    def devices(env=None, ramdir=None, readonly=False):
        out = sp.run([*ME, 'snapshot', str(work), ZONE, NOW],
                     env=env_for(env, ramdir, readonly), capture_output=True, text=True)
        check(out.returncode == 0, 'snapshot failed: ' + out.stderr)
        rows = json.loads(out.stdout)['devices']
        for row in rows:
            check(set(row) == {'zone', 'mac', 'ip', 'name', 'icon', 'wifi', 'present',
                               'source', 'alias', 'override', 'signal_dbm', 'frequency_mhz',
                               'download_bps', 'upload_bps', 'traffic_interval_seconds'},
                  f'the response shape changed: {sorted(row)}')
        return rows

    def only(rows, mac):
        found = [r for r in rows if r['mac'] == mac]
        check(len(found) == 1, f'expected exactly one row for {mac}, got {len(found)}')
        return found[0]

    def label(mac, name, icon=''):
        out = sp.run([*ME, 'set', str(work), ZONE, mac, name, icon],
                     env=env_for(), capture_output=True, text=True)
        check(out.returncode == 0, 'label failed: ' + out.stderr)

    def nb(ip, mac, state='REACHABLE'):
        return f'{ip} dev {ZONE} lladdr {mac} {state}\n'

    def lease(ip, mac, name):
        return f'200 {mac} {ip} {name} *\n'

    def station(mac, signal='-62', freq='5180'):
        return f'{mac}\t1\t1\t{signal}\t{freq}\n'

    # ---------------------------------------------------------------- c09: two
    # neighbour addresses for one MAC. The device stays, the address is withheld,
    # and the file order decides nothing.
    two = [nb('192.0.2.9', SEEN), nb('192.0.2.19', SEEN)]
    for order in (two, two[::-1]):
        fixture(neighbors=''.join(order))
        rows = devices()
        check(len(rows) == 1, f'one MAC with two addresses must be one row, got {len(rows)}')
        row = rows[0]
        check(row['ip'] == '', f'a disputed address must be withheld, got {row["ip"]!r}')
        check(row['name'] == '' and row['source'] == '', f'no name may be invented: {row}')
        check(row['icon'] == 'unknown', f'an unidentified device stays neutral: {row}')
        check(row['present'] is True, 'a fresh neighbour still proves the device is here')
        check(row['wifi'] is False, f'no station was observed: {row}')

    # ------------------------------------------------------- c28: the lease and
    # the neighbour address disagree. The device does not disappear.
    mismatch = dict(leases=lease('192.0.2.30', PARKED, 'Anna-iPhone'),
                    neighbors=nb('192.0.2.31', PARKED))
    fixture(**mismatch)
    rows = devices()
    check(len(rows) == 1, f'a lease/neighbour conflict must keep the device, got {len(rows)}')
    row = rows[0]
    check((row['ip'], row['name'], row['source']) == ('', '', ''),
          f'no address and no DHCP name cross the conflict: {row}')
    check(row['icon'] == 'unknown' and row['present'] is True, f'neutral but present: {row}')

    # An owner label is bound to the MAC in this zone and survives verbatim.
    label(PARKED, 'Телефон Анны', 'phone')
    row = only(devices(), PARKED)
    check((row['name'], row['source'], row['alias'], row['override'], row['icon']) ==
          ('Телефон Анны', 'Владелец', 'Телефон Анны', 'phone', 'phone'),
          f'an owner label must be kept verbatim: {row}')
    check(row['ip'] == '', f'the disputed address stays hidden: {row}')

    # A reservation is bound to the MAC in this zone as well.
    fixture(leases=mismatch['leases'], neighbors=mismatch['neighbors'],
            reservations=f'{PARKED}\tТелефон\n')
    row = only(devices(), PARKED)
    check((row['name'], row['source'], row['ip']) == ('Телефон', 'UCI', ''),
          f'a reservation on the device itself must survive: {row}')

    # The same evidence without a disagreement keeps the lease name and address.
    fixture(leases=lease('192.0.2.30', PARKED, 'Anna-iPhone'),
            neighbors=nb('192.0.2.30', PARKED))
    row = only(devices(), PARKED)
    check((row['ip'], row['name'], row['source'], row['icon']) ==
          ('192.0.2.30', 'Anna-iPhone', 'DHCP', 'phone'), f'plain evidence regressed: {row}')

    # ------------------------------------------------- c18: interface placeholders
    # are not names; a reservation or an owner label still is.
    names = ['-', 'localhost', 'wlan0', 'WLAN0', 'Кухня']
    macs = [f'02:00:00:00:00:{0x30 + i:02x}' for i in range(len(names))]
    fixture(leases=''.join(lease(f'192.0.2.{0x30 + i}', mac, name) for i, (mac, name) in enumerate(zip(macs, names))),
            neighbors=''.join(nb(f'192.0.2.{0x30 + i}', mac) for i, mac in enumerate(macs)))
    rows = devices()
    check(len(rows) == len(names), f'expected {len(names)} devices, got {len(rows)}')
    for i, (mac, name) in enumerate(zip(macs, names)):
        row = only(rows, mac)
        want = name if name == 'Кухня' else ''
        check(row['name'] == want, f'{name!r} must not be a name: {row}')
        check(row['ip'] == f'192.0.2.{0x30 + i}', f'a unique address is kept: {row}')
    label(macs[2], 'wlan0', '')
    row = only(devices(), macs[2])
    check((row['name'], row['source']) == ('wlan0', 'Владелец'),
          f'a deliberate owner label is kept exactly as written: {row}')

    # ---------------------------------------- radio metrics for a disputed device
    fixture(leases=mismatch['leases'], neighbors=mismatch['neighbors'],
            stations=station(PARKED) + station(SEEN))
    rows = devices()
    parked = only(rows, PARKED)
    check((parked['signal_dbm'], parked['frequency_mhz']) == (None, None),
          f'radio metrics must not be attached to a disputed device: {parked}')
    check(parked['wifi'] is True and parked['present'] is True,
          f'an associated station is still shown: {parked}')

    # A device whose address is not disputed keeps its radio metrics.
    fixture(neighbors=nb('192.0.2.1', SEEN), stations=station(SEEN))
    control = only(devices(), SEEN)
    check((control['signal_dbm'], control['frequency_mhz']) == (-62, 5180),
          f'radio metrics regressed: {control}')

    # --------------------------------------------- the RAM name cache and mDNS
    # A cached or newly heard name belongs to an address/MAC pair that was not in
    # dispute: it must not be transferred to a disputed row.
    uptime = int(float(pathlib.Path('/proc/uptime').read_text().split()[0]))
    names_tsv = ram / 'names.tsv'
    names_tsv.write_text(NAMES_HEADER + '\n' +
                         f'{ZONE}\t{SEEN}\tCached-Control\t1\t{uptime - 1}\n' +
                         f'{ZONE}\t{PARKED}\tCached-Lease\t1\t{uptime - 1}\n')
    os.chmod(names_tsv, 0o600)
    fixture(leases=mismatch['leases'], neighbors=mismatch['neighbors'] + nb('192.0.2.1', SEEN))
    rows = devices(ramdir=ram, readonly=True)
    parked, control = only(rows, PARKED), only(rows, SEEN)
    check(parked['name'] == '' and parked['source'] == '',
          f'a cached name must not cross the conflict: {parked}')
    check((control['name'], control['source']) == ('Cached-Control', 'cache'),
          f'caching regressed for a clean device: {control}')

    # The disputed entry is forgotten rather than kept for a later claim.
    rows = devices(ramdir=ram)
    check(only(rows, PARKED)['name'] == '', f'the disputed name came back: {rows}')
    left = names_tsv.read_text()
    check(PARKED not in left, f'the disputed cached name must be dropped: {left!r}')
    check(SEEN in left, f'an unrelated cached name must be kept: {left!r}')

    mdns_tsv = ram / 'mdns.tsv'
    mdns_tsv.write_text(f'{SEEN}\t192.0.2.1\tCached-Control.local\tA\t192.0.2.1\t{uptime - 1}\t120\n' +
                        f'{PARKED}\t192.0.2.31\tParked-Phone.local\tA\t192.0.2.31\t{uptime - 1}\t120\n')
    os.chmod(mdns_tsv, 0o600)
    names_tsv.unlink()
    rows = devices(env={'WRTSENSE_MDNS': '1'}, ramdir=ram, readonly=True)
    parked, control = only(rows, PARKED), only(rows, SEEN)
    check(parked['name'] == '', f'a new mDNS name must not cross the conflict: {parked}')
    check((control['name'].lower(), control['source']) == ('cached-control', 'mDNS'),
          f'mDNS regressed for a clean device: {control}')
    mdns_tsv.unlink()

    # ------------------------------------------- negative controls: one address,
    # several MACs. Nothing merges, nobody is named, no device is invented.
    dup_leases = lease('192.0.2.10', '02:00:00:00:00:10', 'Alpha') + lease('192.0.2.10', '02:00:00:00:00:11', 'Beta')
    dup_seen = nb('192.0.2.10', '02:00:00:00:00:10') + nb('192.0.2.10', '02:00:00:00:00:11')
    fixture(leases=dup_leases, neighbors=dup_seen)
    rows = devices()
    check(len(rows) == 2, f'two MACs stay two rows, got {len(rows)}')
    check(all(r['name'] == '' and r['ip'] == '192.0.2.10' and r['present'] for r in rows),
          f'a shared address names nobody and transfers nothing: {rows}')
    fixture(leases=dup_leases)
    check(devices() == [], 'a lease for an address shared by two MACs invents no device')
    # A lease can never take an address that the neighbour table gives to another MAC.
    fixture(leases=lease('192.0.2.10', '02:00:00:00:00:12', 'Hijack'), neighbors=nb('192.0.2.10', '02:00:00:00:00:10'))
    rows = devices()
    check(len(rows) == 1 and rows[0]['mac'] == '02:00:00:00:00:10' and rows[0]['name'] == '',
          f'a foreign lease must not label or add a device: {rows}')

    # ------------------------------------------------------------- Wi-Fi traffic
    # is a metric as well: two equal samples give a rate to a clean device only.
    fixture(leases=mismatch['leases'], neighbors=mismatch['neighbors'] + nb('192.0.2.1', SEEN),
            stations=station(SEEN) + station(PARKED))

    def counters(mac, rx, tx):
        return f'{mac}\tphy0-ap0\t1\t{rx}\t{tx}\n'

    (work / 'traffic').write_text(counters(SEEN, 1000, 2000) + counters(PARKED, 1000, 2000))
    rows = devices(ramdir=ram)
    check(only(rows, SEEN)['download_bps'] is None, 'a single sample has no rate')
    time.sleep(1.3)
    (work / 'traffic').write_text(counters(SEEN, 3000, 8000) + counters(PARKED, 3000, 8000))
    rows = devices(ramdir=ram)
    control, parked = only(rows, SEEN), only(rows, PARKED)
    check(isinstance(control['download_bps'], int) and control['download_bps'] > 0,
          f'traffic regressed for a clean device: {control}')
    check((parked['download_bps'], parked['upload_bps'], parked['traffic_interval_seconds']) == (None, None, None),
          f'traffic must not be attached to a disputed device: {parked}')

    print('PASS: r11 disputed address keeps one device with no address, no DHCP name, '
          'no cached/mDNS name, no radio or traffic metrics, no identity; owner labels '
          'and reservations survive; interface placeholders are not names; '
          'duplicate address/MAC and foreign lease controls hold')
