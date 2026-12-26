"""What the window's own thread waits for in each step of `ui-test hugeFile`.
strace -s 200 -f -T -o build/strace.txt build/app/ui-test hugeFile; python3 tools/uitrace.py build/strace.txt"""
import re, sys
L = open(sys.argv[1], errors='replace').read().split('\n')
main = L[0].split()[0]
agg = {}
for l in L:
    if not l.startswith(main + ' '):
        continue
    m = re.search(r'hugeFile\(\)\s+(\S.*?)\s+(\d+) ms', l)
    if m:
        print(f'{m.group(1):22} {m.group(2):>3} ms |', ', '.join(f'{k} x{n} {t * 1000:.1f} ms {b >> 10} KB' for k, (n, t, b) in sorted(agg.items(), key=lambda x: -x[1][1])[:4]))
        agg = {}
        continue
    m = re.search(r'^\d+\s+(?:<\.\.\. )?(\w+).*?= (-?\d+).*<([\d.]+)>$', l)
    if m:
        a = agg.setdefault(m.group(1), [0, 0, 0])
        a[0] += 1
        a[1] += float(m.group(3))
        a[2] += int(m.group(2)) if m.group(1).startswith('pread') else 0
