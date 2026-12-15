"""Cross-process probe: Wi-Fi traffic rates from the installed wrtsense executable.

Usage: python3 tools/check_traffic.py [QEMU] path/to/wrtsense

No network is used: every input is a local fixture in a temporary directory and
the only clock is the machine's own uptime, so each sample really is taken
later than the previous one.
"""
import json, os, pathlib, subprocess as sp, sys, tempfile, time

ME = sys.argv[1:]
MAC = '02:00:00:00:00:01'      # Wi-Fi client with counters
WIRED = '02:00:00:00:00:02'    # lease only: not a Wi-Fi client
BSS = 'phy0-ap0'
OTHER = 'phy1-ap0'


def check(cond, message):
    if not cond:
        raise SystemExit('FAIL: ' + message)


with tempfile.TemporaryDirectory() as tmp:
    root = pathlib.Path(tmp)
    ram = root / 'ram'
    ram.mkdir(mode=0o700)
    os.chmod(ram, 0o700)
    work = root / 'work'
    work.mkdir()
    for name in ('neighbors', 'leases', 'stations', 'reservations', 'traffic'):
        (work / name).write_text('')
    (work / 'neighbors').write_text(f'192.0.2.9 dev br-lan lladdr {MAC} REACHABLE\n')
    (work / 'leases').write_text(f'200 {WIRED} 192.0.2.2 printer *\n')
    stations = f'{MAC}\t1\t1\t-62\t5180\n'
    (work / 'stations').write_text(stations)

    def put(*rows, station=None):
        (work / 'stations').write_text(stations if station is None else station)
        (work / 'traffic').write_text(''.join(rows))

    def counters(rx, tx, mac=MAC, aid=1, bss=BSS):
        return f'{mac}\t{bss}\t{aid}\t{rx}\t{tx}\n'

    def snap(ram_dir=ram, readonly=False):
        env = dict(os.environ)
        env.pop('WRTSENSE_READONLY', None)
        if ram_dir is None:
            env.pop('WRTSENSE_RAM', None)
        else:
            env['WRTSENSE_RAM'] = str(ram_dir)
        if readonly:
            env['WRTSENSE_READONLY'] = '1'
        out = sp.run([*ME, 'snapshot', str(work), 'br-lan', '100'],
                     env=env, capture_output=True, text=True)
        check(out.returncode == 0, 'snapshot failed: ' + out.stderr)
        return {d['mac']: d for d in json.loads(out.stdout)['devices']}

    def fields(row):
        for name in ('download_bps', 'upload_bps', 'traffic_interval_seconds'):
            check(name in row, 'missing response field ' + name)
            value = row[name]
            check(value is None or (isinstance(value, int) and not isinstance(value, bool)),
                  f'{name} must be a nullable integer number, got {value!r}')
        return row['download_bps'], row['upload_bps'], row['traffic_interval_seconds']

    def none(row, why):
        check(fields(row) == (None, None, None), f'{why}: expected three nulls, got {fields(row)}')

    def measured(row, rx0, tx0, rx1, tx1, why):
        down, up, interval = fields(row)
        check(isinstance(interval, int) and 1 <= interval <= 30, f'{why}: interval {interval}')
        check(up == (rx1 - rx0) * 8 // interval, f'{why}: upload {up} for interval {interval}')
        check(down == (tx1 - tx0) * 8 // interval, f'{why}: download {down} for interval {interval}')
        return interval

    def wait():
        time.sleep(1.3)

    # One sample cannot have a rate: nothing to compare it with yet.
    put(counters(1000, 2000), counters(10, 20, mac=WIRED))
    first = snap()
    check(set(first) == {MAC, WIRED}, f'unexpected devices {sorted(first)}')
    none(first[MAC], 'first sample')
    none(first[WIRED], 'non-Wi-Fi client')

    # Two comparable samples: upload is the AP receive counter, download the AP
    # transmit counter, and the divisor is the monotonic gap between samples.
    wait()
    put(counters(3000, 8000), counters(500, 300, mac=WIRED))
    second = snap()
    measured(second[MAC], 1000, 2000, 3000, 8000, 'second sample')
    none(second[WIRED], 'non-Wi-Fi client after two samples')

    # A read-only run reports the interval but must not advance the baseline.
    before = (ram / 'traffic.tsv').read_bytes()
    wait()
    put(counters(5000, 12000))
    readonly = snap(readonly=True)
    check((ram / 'traffic.tsv').read_bytes() == before, 'read-only run changed the RAM baseline')
    measured(readonly[MAC], 3000, 8000, 5000, 12000, 'read-only run')

    # The next normal run measures from the unchanged baseline of the second sample.
    wait()
    put(counters(6000, 16000))
    measured(snap()[MAC], 3000, 8000, 6000, 16000, 'run after the read-only one')

    # Equal counters are a real zero rate, not a missing one.
    wait()
    put(counters(6000, 16000))
    down, up, interval = fields(snap()[MAC])
    check((down, up) == (0, 0) and isinstance(interval, int) and interval >= 1,
          f'equal counters must be a zero rate: {(down, up, interval)}')

    # A new association identifier or a roam to another BSS is a new association.
    wait()
    put(counters(7000, 17000, aid=2))
    none(snap()[MAC], 'changed AID')
    wait()
    put(counters(8000, 18000, aid=2, bss=OTHER))
    none(snap()[MAC], 'changed BSS')
    wait()
    put(counters(9000, 19000, aid=2, bss=OTHER))
    measured(snap()[MAC], 8000, 18000, 9000, 19000, 'stable association after a roam')

    # A counter that went backwards is not a rate.
    wait()
    put(counters(1000, 19000, aid=2, bss=OTHER))
    none(snap()[MAC], 'receive counter reset')

    # A second row for the same MAC anywhere on the LAN is ambiguous.
    wait()
    put(counters(4000, 9000, aid=3, bss=OTHER))
    snap()
    wait()
    put(counters(6000, 12000, aid=3, bss=OTHER))
    measured(snap()[MAC], 4000, 9000, 6000, 12000, 'stable association before the duplicate')
    wait()
    put(counters(8000, 15000, aid=3, bss=OTHER), counters(8000, 15000, aid=4, bss=BSS))
    none(snap()[MAC], 'two rows for one MAC')

    # A malformed row keeps the identity but never yields counters.
    wait()
    put(f'{MAC}\t{OTHER}\t3\tnot-a-number\t9000\n')
    none(snap()[MAC], 'malformed counter')
    wait()
    put(f'{MAC}\t{OTHER}\t3\t9000\t\n')
    none(snap()[MAC], 'missing counter')

    # Without an approved RAM directory there is no baseline and no error.
    wait()
    put(counters(20000, 30000, aid=3, bss=OTHER))
    none(snap(ram_dir=None)[MAC], 'missing WRTSENSE_RAM')

    # A hostile or damaged RAM document is ignored, never trusted or fatal.
    for garbage in (b'garbage\n', b'# wrtsense traffic v1: zone\\tmac\\tbss\\taid\\trx\\ttx\\tt\n' + b'x' * 5000, b''):
        (ram / 'traffic.tsv').write_bytes(garbage)
        os.chmod(ram / 'traffic.tsv', 0o600)
        wait()
        put(counters(12000, 25000, aid=3, bss=OTHER))
        none(snap()[MAC], f'damaged RAM document {garbage[:16]!r}')

    # A symlink in RAM is refused instead of followed.
    uptime = int(float(pathlib.Path('/proc/uptime').read_text().split()[0]))
    good = ('# wrtsense traffic v1: zone\tmac\tbss\taid\trx\ttx\tt\n'
            f'br-lan\t{MAC}\t{OTHER}\t3\t12000\t25000\t{uptime - 4}\n')
    target = root / 'elsewhere.tsv'
    target.write_text(good)
    (ram / 'traffic.tsv').unlink(missing_ok=True)
    (ram / 'traffic.tsv').symlink_to(target)
    wait()
    put(counters(13000, 26000, aid=3, bss=OTHER))
    none(snap()[MAC], 'symlinked RAM document')

    # The same document placed properly is used: proves the previous refusal was
    # about the symlink and that a well-formed baseline is honoured.
    (ram / 'traffic.tsv').unlink()
    (ram / 'traffic.tsv').write_text(good)
    os.chmod(ram / 'traffic.tsv', 0o600)
    wait()
    put(counters(13000, 26000, aid=3, bss=OTHER))
    measured(snap()[MAC], 12000, 25000, 13000, 26000, 'restored RAM document')

    # A missing staging file breaks continuity; the next sample must start fresh.
    (work / 'traffic').unlink()
    none(snap()[MAC], 'collector output missing')
    wait()
    put(counters(15000, 29000, aid=3, bss=OTHER))
    none(snap()[MAC], 'no rate across a missing snapshot')

    print('PASS: cross-process Wi-Fi traffic rates, unequal counters, real elapsed '
          'time, zero rate, reset, roam, duplicate rows, malformed rows, '
          'read-only no advancement, missing/damaged/symlinked RAM document')
