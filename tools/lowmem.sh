#!/bin/bash
# Run the heavy tools on a file much larger than the memory they may use.
# tools/lowmem.sh [cap] [size in MB]     needs "heavy" or systemd-run
cd "$(dirname "$0")/.." || exit 1
cap=${1:-256M} mb=${2:-400}
cli=$PWD/target/release/textools-cli
d=build/lowmem; mkdir -p $d
[ -s $d/words.txt ] || python3 - "$mb" > $d/words.txt <<'P'
import random, sys
random.seed(1)
w = [l.strip() for l in open('engine/data/words.txt')]
out = sys.stdout
blk = []
for _ in range(20000):
    blk.append(' '.join(random.choice(w) for _ in range(random.randint(0, 14))) + random.choice(['', '.', ', 1234567', ' é“x”', ' <b>a@b.com</b>', '\thttp://x.org/a']))
n, k = 0, 0
while n < int(sys.argv[1]) << 20:
    random.shuffle(blk)
    s = '\n'.join(f'{k + i} {l}' for i, l in enumerate(blk)) + '\n'
    k += len(blk)
    out.write(s); n += len(s)
P
[ -s $d/one.txt ] || tr '\n' ' ' < $d/words.txt > $d/one.txt
run() {
  local f=$1; shift
  local s=$(date +%s%N) r id=$BASHPID # differs in subshells
  systemd-run --user --scope --quiet -p MemoryMax=$cap -p MemorySwapMax=0 -- nice -n 10 "$cli" "$@" -q -o $d/out.$id > $d/log.$id 2>&1
  r=$?
  # Wildcards are off here, so find does it.
  find $d -maxdepth 1 \( -name "out*.$id" -o -name ".out*.$id.*" \) -delete
  printf '%s %5.1f s  %s\n' "$([ $r = 0 ] && echo ok || echo "FAILED($r) $(tail -1 $d/log.$id)")" "$(echo "($(date +%s%N)-$s)/1000000000" | bc -l)" "$(basename "$f"): $*"
  rm -f $d/log.$id
}
export -f run; export d cap cli
for f in words one; do
  while read -r l; do [ -n "$l" ] && echo "$f $l"; done <<'T'
sort-lines @ --order natural
sort-lines @ --order shuffle
sort-lines @ --unique
sort-lines @ --order reverse
remove-duplicate-lines @ --no-case --show-removed
remove-duplicate-words @ --scope all
word-frequency @
count-text @ --custom e
find-replace @ --find a --replace bb
find-replace @ --regex --find [a-m]+s\b --replace <$0>
convert-case @ --style title
convert-case @ --style sentence
reverse-letters @ --scope all
reverse-words @ --scope all
scramble-words @
descramble-words @
remove-accents @
strip-html @ --decode
remove-extra-spaces @ --inside none
extract-emails @ --sort
extract-urls @
word-wrap @ --width 60 --columns 3
justify-text @
center-text @
split-text @ --delimiter e
swap-columns @ --delimiter e
compare-lists @ @
compare-texts @ build/lowmem/rev.txt --patch
merge-lines @ @
encrypt-text @ --password x
character-codes @
number-lines @
remove-line-breaks @
repeat-text @ --times 3
line-endings @ --to dos
T
done > $d/list
[ -s $d/rev.txt ] || "$cli" find-replace $d/words.txt --find "77 " --replace "78 " -q -o $d/rev.txt
xargs -P ${JOBS:-8} -d '\n' -I{} bash -c 'set -f; l="{}"; f=${l%% *}; a=${l#* }; run $d/$f.txt ${a//@/$d/$f.txt}' < $d/list | sort > $d/result
grep -c ^ok $d/result; grep -v ^ok $d/result; echo slowest:; sort -k2 -n -r $d/result | head -${TOP:-8}
echo "$(grep -c ^ok $d/result) of $(wc -l < $d/list) ok"
! grep -qv ^ok $d/result
