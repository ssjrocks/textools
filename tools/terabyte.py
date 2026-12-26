#!/usr/bin/env python3
"""Replace text all through a 1 TB file with 256 MB of memory and check every byte that matters.

The file is sparse: it takes next to no room, but the program reads and writes all of it.
Takes about 20 minutes with 6 threads. usage: tools/terabyte.py [GB] [threads]"""
import os, subprocess, sys, time
root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
gb = int(sys.argv[1]) if len(sys.argv) > 1 else 1024
threads = sys.argv[2] if len(sys.argv) > 2 else '6'
os.makedirs(root + '/build/big', exist_ok=True)
path = root + '/build/big/terabyte.txt'
size = gb << 30
with open(path, 'wb') as f:
    f.truncate(size)
    for i in range(gb):
        f.seek((i << 30) + (i * 7919) % 100000)
        f.write(b'\nzebra crossing %d\n' % i)
t = time.time()
p = subprocess.Popen(['systemd-run', '--user', '--scope', '-q', '-p', 'MemoryMax=256M', '-p', 'MemorySwapMax=0', '-p', 'CPUWeight=20', 'nice', '-n', '10',
                      root + '/target/release/textools-cli', 'find-replace', path, '--find', 'zebra', '--replace', 'horse and cart', '--threads', threads, '-o', '/dev/stdout'],
                     stdout=subprocess.PIPE)
total = hits = 0
tail = b''
while True:
    b = p.stdout.read(1 << 22)
    if not b:
        break
    total += len(b)
    if b.count(0) != len(b) or tail.strip(b'\0'):
        b = tail + b
        hits += b.count(b'horse and cart crossing ')
        assert b'zebra' not in b
        tail = b[-23:]
    else:
        tail = b''
code = p.wait()
os.remove(path)
want = size + 9 * gb
print(f'{gb} GB: exit {code}, {hits} of {gb} replaced, {total} bytes (expected {want}), {time.time() - t:.0f} s')
sys.exit(not (code == 0 and hits == gb and total == want))
