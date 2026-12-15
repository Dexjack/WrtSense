"""Independent oracle: compare Rust with the CSV, using synthetic suffixes only."""
import csv, subprocess, sys, random, collections
src, binary, db = sys.argv[1:]
index = {}
keys = []
with open(src, encoding='utf-8-sig', newline='') as stream:
    for r in csv.DictReader(stream):
        mask = int(r['mask_bits'])
        prefix = int(r['mac_prefix'].replace(':','').ljust(12,'0'),16)
        addr = prefix | 0xabc
        keys.append(addr)
        if r['block_type'] != 'CID' and not (addr >> 40 & 3):
            index[mask, prefix >> (48-mask)] = r['block_type']+'\t'+r['organization']
rng = random.Random(2026)
keys.extend(rng.getrandbits(48) for _ in range(20000))
rng.shuffle(keys)
macs = [k.to_bytes(6,'big').hex(':') for k in keys]
result = subprocess.run([binary, db],input='\n'.join(macs)+'\n',text=True,stdout=subprocess.PIPE,check=True)
lines = result.stdout.splitlines()
assert len(lines)==len(keys)
counts=collections.Counter()
for k,line in zip(keys,lines):
    expected=next((index[b,k>>(48-b)] for b in (36,28,24) if (b,k>>(48-b)) in index),'-')
    if line!=expected: raise ValueError((hex(k),line,expected))
    counts[line.split('\t')[0]]+=1
print('matched',len(keys),dict(counts))
