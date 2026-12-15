"""Run via unshare -Urn. Test-only sender on a disposable veth pair."""
import json,sys,tempfile,os,socket,struct,subprocess as sp,time,pathlib
if [n for _,n in socket.if_nameindex()]!=['lo'] or not __debug__:raise SystemExit('Requires a fresh unshare -Urn namespace and assertions')
def ip(args):sp.run(['ip',*args.split()],check=True)
ip('link add br-lan type veth peer name client')
# Both veth ends live in this same isolated test netns.
sp.run(['sysctl','-q','-w','net.ipv4.conf.br-lan.accept_local=1','net.ipv4.conf.br-lan.rp_filter=0','net.ipv4.conf.all.rp_filter=0'],check=True)
for i,j in [('br-lan',1),('client',9)]:
 ip(f'addr add 192.0.2.{j}/24 dev {i}');ip(f'link set {i} up')
mac='02:00:00:00:00:09';ip(f'neigh add 192.0.2.9 lladdr {mac} nud reachable dev br-lan')
cmd=sys.argv[1:]; zone='br-lan';addr='192.0.2.9'
def dns(name):return b''.join(bytes([len(x)])+x.encode() for x in name.split('.'))+b'\0'
def packet(ttl):
 def rr(n,k,d):return dns(n)+struct.pack('!HHIH',k,1,ttl,len(d))+d
 host='study.local';svc='_ipp._tcp.local';inst='Desk.'+svc
 return struct.pack('!6H',0,0x8400,0,3,0,0)+rr(host,1,socket.inet_aton(addr))+rr(svc,12,dns(inst))+rr(inst,33,struct.pack('!HHH',0,0,631)+b'\xc0\x0c')
with tempfile.TemporaryDirectory() as tmp:
 p=pathlib.Path(tmp);w=p/'work';w.mkdir();env=dict(os.environ,WRTSENSE_RAM=tmp,WRTSENSE_MDNS='1')
 def write(n,v):(w/n).write_text(v)
 for n in ('leases','neighbors','stations','reservations'):write(n,'')
 def neigh(state='REACHABLE',who=mac):write('neighbors',f'{addr} dev br-lan lladdr {who} {state}\n')
 def read():return json.loads(sp.check_output(cmd+['snapshot',str(w),zone,'100'],env=env))['devices'][0]
 neigh();write('leases',f'200 {mac} {addr} Office-iPhone *');assert read()['name']=='Office-iPhone'
 write('leases','');neigh('STALE');r=read();assert r['name']=='Office-iPhone' and not r['present'] and r['source']=='cache',r
 neigh(who='02:00:00:00:00:08');assert read()['name']==''
 neigh();assert not (w/'labels.tsv').exists();print('PASS: cross-process cache, presence, no IP inheritance')
 tx=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);tx.setsockopt(socket.SOL_SOCKET,socket.SO_BINDTODEVICE,b'client\0');tx.bind((addr,5353));tx.setsockopt(socket.IPPROTO_IP,socket.IP_MULTICAST_IF,socket.inet_aton(addr));tx.setsockopt(socket.IPPROTO_IP,socket.IP_MULTICAST_TTL,255)
 proc=sp.Popen(cmd+['listen-mdns'],env=env)
 try:
  time.sleep(.5);assert proc.poll() is None
  def emit(ttl):
   tx.sendto(packet(ttl),('224.0.0.251',5353));time.sleep(1.4);return read()
  r=emit(120);assert (r['name'],r['icon'],r['source'])==('study','printer','mDNS'),r
  for state in ('STALE','DELAY','PROBE'):
   neigh(state);r=read();assert (r['name'],r['source'],r['present'])==('study','mDNS',False),r
  neigh();write('reservations',mac+'\tHome-PC');assert read()['name']=='Home-PC';write('reservations','')
  neigh('STALE');assert emit(0)['source']=='cache';assert emit(120)['source']=='cache'
  neigh();assert read()['source']=='mDNS';neigh('STALE');assert read()['name']=='study'
  neigh();assert emit(3)['source']=='mDNS';neigh('STALE');time.sleep(3);assert read()['source']=='cache'
  neigh();assert emit(120)['source']=='mDNS'
  neigh(who='02:00:00:00:00:08');assert read()['name']=='';neigh()
  assert emit(0)['source']=='cache';assert proc.poll() is None
  print('PASS: isolated IPv4 mDNS multicast, compression, icon, priority, stale, changed MAC, goodbye')
 finally:
  proc.terminate();proc.wait(timeout=4)
