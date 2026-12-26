# Textools

Text tools and an editor for files of any size, for Linux and Windows.

![The Textools window](docs/window.png)

- **74 tools**: sort, clean up, find and replace, change case, merge, split, compare, extract, convert, encrypt, generate. [All of them](TOOLS.md), including every tool from texttools.org and textmechanic.com.
- **Files far bigger than memory.** A file is never loaded: the window reads what is on screen, and tools work through the rest in pieces. A 1 TB file opens in about 50 ms, and scrolling, typing, cutting 300 GB out of the middle and undoing it are just as quick.
- **Never waits.** Tools run in the background with progress and a Cancel button. Cancelling changes nothing.
- **Undo for everything**, also after a tool changed the whole file.
- **Preview** of the result while you set the options.
- **Private.** Everything happens on your computer. The only thing that goes online is the question for updates.

![Comparing two texts](docs/compare.png)

## Install

From the [latest release](https://github.com/ssjrocks/textools/releases/latest):

| System | File |
| --- | --- |
| Ubuntu 22.04, Debian 12 or newer | `textools_…_amd64.deb`, then `sudo apt install ./textools_*_amd64.deb` |
| Other Linux systems | `Textools-…-x86_64.AppImage`: make it executable and start it |
| Windows 10 and 11 | `Textools-…-setup.exe` (no administrator needed) |
| Windows without installing | `Textools-…-windows-portable.zip` |

The Windows files aren't signed, so Windows may warn before the first start: choose *More info*, then *Run anyway*.

Textools looks for updates when it starts and offers to install them. You can turn that off in the settings. The portable version shows the download page instead.

## Large files

How much memory the tools use follows what is free on your computer, down to 16 MB. With less memory the same work takes longer, but it still finishes. You can set a limit in the settings.

- Sorting, removing duplicates and other work that needs the whole text at once uses temporary files. They need up to a few times the size of the text on the disk chosen in the settings and disappear by themselves.
- If the disk fills up, the tool stops, says so, and your text stays as it was. Half a gigabyte is always left free.
- Saving writes a new file and then swaps it in, so a crash can't leave half a file behind. If there isn't room for a second copy, Textools offers to write the changes straight into the file, and asks first, because that can't be undone or interrupted.

Measured on a 24-thread PC with a 1.9 GB file of 200 million lines:

| | |
| --- | --- |
| Count words, characters and lines | 0.5 s |
| Replace 12.9 million matches | 2.3 s |
| Change to upper case | 2 s |
| Sort by number | 14 to 22 s |
| Sort by number with 128 MB of memory | 22 s |

## Keyboard

| | |
| --- | --- |
| Ctrl+K | search the tools |
| Ctrl+Enter | run the chosen tool |
| Ctrl+F, Ctrl+H, F3 | find, replace, next match |
| Ctrl+G | go to a line |
| Alt+Z | wrap long lines |
| F8, F9 | hide the tool list, the options |

## Command line

`textools-cli` runs the same tools without a window:

```sh
textools-cli sort-lines big.txt --order natural -o sorted.txt
textools-cli find-replace log.txt --find 'user=(\w+)' --replace 'user=$1!' --regex -i
grep error log.txt | textools-cli word-frequency
textools-cli help sort-lines
```

## Build it yourself

You need Rust 1.85, CMake, a C++20 compiler and Qt 6.5 or newer.

```sh
cargo build --release
cmake -S app -B build/app && cmake --build build/app
build/app/textools
```

`engine` holds the tools and everything about large files, in Rust; `app` is the window, in C++ with Qt; `cli` is the command line. Tests: `cargo test`, and for the window `cmake -S app -B build/app -DTESTS=ON` and `build/app/ui-test`. Scripts in `tools` try the hard cases on Linux: little memory (`lowmem.sh`), a slow disk (`slowdisk.sh`) and a full one (`fulldisk.sh`).

## Licence

[MIT](LICENSE). The word lists come from [SCOWL](licenses/SCOWL.txt) and [Princeton WordNet](licenses/WordNet.txt). The packages contain [Qt](licenses/Qt.txt) under the LGPL.
