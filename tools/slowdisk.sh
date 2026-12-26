#!/bin/bash
# Tools on a system with little memory and a disk that writes only 20 MB a second. What is written
# waits in memory for the disk and counts as used, so the program has to keep that small.
# tools/slowdisk.sh [memory] ; needs systemd and sudo, which sets the limits for the test alone.
cd "$(dirname "$0")/.." || exit 1
cap=${1:-256M} d=$PWD/build/slowdisk cli=$PWD/target/release/textools-cli
mkdir -p $d
seq ${LINES_OF_TEXT:-7000000} | awk '{print $1 * 7919 % 1000003, "some words on a line,", $1}' > $d/in.txt
run() {
  local s=$(date +%s%N) r
  sudo systemd-run --uid=$(id -u) --gid=$(id -g) --pipe --wait --quiet --collect -p MemoryMax=$cap -p MemorySwapMax=0 \
    -p "IOWriteBandwidthMax=$d ${RATE:-20M}" -p Nice=10 -p RuntimeMaxSec=120 -E HOME=$d "$cli" "$@" -q -o $d/out.$1
  r=$?
  printf '%s %5.1f s  %s, %s bytes\n' "$([ $r = 0 ] && echo ok || echo "FAILED($r)")" "$(echo "($(date +%s%N)-$s)/1000000000" | bc -l)" "$1" "$(stat -c %s $d/out.$1 2>/dev/null)"
}
for t in number-lines center-text sort-lines; do run $t $d/in.txt & done > $d/result
wait
cat $d/result
[ "$(grep -c ^ok $d/result)" = 3 ]; r=$?
rm -r $d
exit $r
