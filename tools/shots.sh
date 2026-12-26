#!/bin/sh
# Build the window and draw it to build/shots, without a screen or the GPU.
cd "$(dirname "$0")/.." || exit 1
cmake -S app -B build/app -DTESTS=ON >/dev/null && cmake --build build/app -j 16 2>&1 | grep -E "error|warning|undefined" && exit 1
mkdir -p build/shots
QT_QPA_PLATFORM=offscreen build/app/ui-shots build/shots 2>&1 | grep -v propagateSizeHints
