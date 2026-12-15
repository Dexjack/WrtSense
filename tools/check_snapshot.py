"""Run the installed Rust executable in separate processes with synthetic snapshots."""
import subprocess,sys,tempfile,pathlib,json
with tempfile.TemporaryDirectory() as temp:
    root=pathlib.Path(temp)
    mac='02:00:00:00:00:01'
    def run(*args,valid=True):
        proc=subprocess.run([*sys.argv[1:],*args],capture_output=True,text=True)
        assert (proc.returncode==0)==valid,proc.stderr
        return proc.stdout
    def read():return json.loads(run('snapshot',temp,'br-lan','100'))['devices']
    def edit(name,icon,valid=True):run('set',temp,'br-lan',mac,name,icon,valid=valid)
    for key in ['neighbors','leases','stations','reservations']:(root/key).touch()
    def station(suffix):return mac+'\t1\t1'+suffix+'\n'
    (root/'stations').write_text(station('\t-62\t5180'))
    (root/'reservations').write_text(mac+'\tAnna-iPhone\n')
    row,=read();assert row['name']=='Anna-iPhone' and row['icon']=='phone' and row['wifi'] and not row['ip']
    assert (row['signal_dbm'],row['frequency_mhz'])==(-62,5180),row
    for lines,expected in [(station(''),(None,None)),(station('\t0\t2412'),(None,2412)),
                           (station('\t-80\t0'),(-80,None)),(station('\t-128\t2412'),(None,2412)),
                           (station('\t-62\t5180')+station('\t-70\t2412'),(None,None))]:
        (root/'stations').write_text(lines)
        row,=read();assert row['wifi'] and row['present'] and (row['signal_dbm'],row['frequency_mhz'])==expected,row
    (root/'stations').write_text(station('\t-62\t5180'))
    edit('Ноутбук "Дом"','watch');row,=read();assert row['icon']=='watch' and row['name']=='Ноутбук "Дом"'
    assert (root/'labels.tsv').stat().st_mode & 0o777==0o600
    edit('Wrong','fake',False);assert read()[0]==row
    (root/'leases').write_text('200 '+mac+' 192.0.2.1 tablet *\n');assert read()[0]['ip']=='192.0.2.1'
    (root/'stations').write_text('');row,=read()
    assert (row['wifi'],row['signal_dbm'],row['frequency_mhz'])==(False,None,None),row
    (root/'leases').write_text('200 02:00:00:00:00:02 192.0.2.1 laptop *\n');row,=read();assert row['name']=='laptop' and row['icon']=='laptop' and not row['present']
    (root/'stations').write_text(mac+'\t1\t1\n');edit('','');assert next(r for r in read() if r['mac']==mac)['name']=='Anna-iPhone'
    print('PASS: Wi-Fi signal/band without IP, disconnect, reservation, restart, permission, invalid icon, lease, MAC change, reset')
