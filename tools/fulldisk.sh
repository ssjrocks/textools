#!/bin/sh
# Save a file of 60 MB on a disk of 100 MB: there is no room for a second copy.
# The disk is in memory and only this script can see it (no root needed).
cd "$(dirname "$0")/.." || exit 1
mkdir -p build/small
exec unshare -rm sh -c 'mount -t tmpfs -o size=100M none build/small && TEXTOOLS_SMALL_DISK=$PWD/build/small QT_QPA_PLATFORM=offscreen build/app/ui-test fullDisk'
