#!/bin/bash
# Make dist/textools_VERSION_amd64.deb and dist/Textools-VERSION-x86_64.AppImage.
# Both carry their own Qt, so they run on every distribution from Ubuntu 22.04 on.
#   QT_DIR=/path/to/Qt/6.8.3/gcc_64 packaging/linux/build.sh
# Needs the program built in build/app and target/release, and appimagetool (or APPIMAGETOOL=).
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${QT_DIR:?set it to the Qt to pack}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=build/AppDir
rm -rf $app
r=$app/usr/lib/textools
mkdir -p $r/{bin,lib,plugins} $app/usr/share/{applications,icons/hicolor/256x256/apps,doc/textools} dist

install -m 755 -s build/app/textools target/release/textools-cli $r/bin
printf '[Paths]\nPrefix=..\n' > $r/bin/qt.conf
for p in platforms/libqxcb.so platforms/libqwayland-egl.so platforms/libqwayland-generic.so platforms/libqoffscreen.so \
         wayland-shell-integration wayland-decoration-client wayland-graphics-integration-client \
         platforminputcontexts/libcomposeplatforminputcontextplugin.so platforminputcontexts/libibusplatforminputcontextplugin.so \
         platformthemes tls/libqopensslbackend.so xcbglintegrations; do
  mkdir -p "$r/plugins/$(dirname "$p")"
  cp -r "$QT_DIR/plugins/$p" "$r/plugins/$(dirname "$p")/"
done
# Everything these need from Qt itself, and the small X11 helpers many systems lack.
for f in $r/bin/textools $(find $r/plugins -name '*.so'); do
  LD_LIBRARY_PATH="$QT_DIR/lib" ldd "$f"
done | awk '$3 ~ /^\// {print $3}' | sort -u | while read -r l; do
  case "$l" in
    "$QT_DIR"/*|*/libxcb-cursor.so*|*/libxcb-icccm.so*|*/libxcb-image.so*|*/libxcb-keysyms.so*|*/libxcb-render-util.so*|*/libxcb-util.so*|*/libxcb-xinerama.so*|*/libxcb-xkb.so*|*/libxkbcommon-x11.so*|*/libxkbcommon.so*)
      cp -L "$l" $r/lib/ ;;
  esac
done
find $r/lib $r/plugins -name '*.so*' -exec strip --strip-unneeded {} +
install -m 644 packaging/linux/textools.desktop $app/usr/share/applications/
install -m 644 app/res/textools.png $app/usr/share/icons/hicolor/256x256/apps/
install -m 644 README.md TOOLS.md licenses/*.txt $app/usr/share/doc/textools/
install -m 644 LICENSE $app/usr/share/doc/textools/copyright

# ---- .deb
deb=build/deb
rm -rf $deb && mkdir -p $deb/DEBIAN
cp -a $app/usr $deb/
mkdir -p $deb/usr/bin
ln -s ../lib/textools/bin/textools $deb/usr/bin/textools
ln -s ../lib/textools/bin/textools-cli $deb/usr/bin/textools-cli
cat > $deb/DEBIAN/control <<C
Package: textools
Version: $version
Section: editors
Priority: optional
Architecture: amd64
Depends: libc6 (>= 2.35), libstdc++6 (>= 11), libgcc-s1, zlib1g, libglib2.0-0t64 | libglib2.0-0, libgssapi-krb5-2, libfontconfig1, libfreetype6, libdbus-1-3, libegl1, libgl1, libopengl0, libx11-6, libx11-xcb1, libxcb1, libxcb-glx0, libxcb-randr0, libxcb-render0, libxcb-shape0, libxcb-shm0, libxcb-sync1, libxcb-xfixes0, libwayland-client0, libwayland-cursor0, libwayland-egl1, xkb-data
Recommends: libssl3t64 | libssl3, xdg-desktop-portal
Maintainer: ssjrocks <70337439+ssjrocks@users.noreply.github.com>
Homepage: https://github.com/ssjrocks/textools
Installed-Size: $(du -sk $deb/usr | cut -f1)
Description: Text tools and an editor for files of any size
 More than 70 tools to sort, clean, convert, compare, extract and generate
 text, in an editor that opens files far larger than memory at once. Also
 works from the command line as textools-cli.
C
dpkg-deb --root-owner-group -Zxz --build $deb "dist/textools_${version}_amd64.deb"

# ---- AppImage
cp packaging/linux/textools.desktop app/res/textools.png $app/
ln -s usr/lib/textools/bin/textools $app/AppRun
ln -s textools.png $app/.DirIcon
tool=${APPIMAGETOOL:-$(command -v appimagetool || true)}
if [ -n "$tool" ]; then
  ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream $app "dist/Textools-$version-x86_64.AppImage"
else
  echo "appimagetool not found: no AppImage made"
fi
ls -la dist
