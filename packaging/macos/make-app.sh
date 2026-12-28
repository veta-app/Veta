#!/usr/bin/env bash
# Builds Veta.app and a .dmg from release binaries. Runs on macOS.
#   packaging/macos/make-app.sh <dir with veta and veta-cli> <version> <build> <out.dmg>
# $MACOSX_DEPLOYMENT_TARGET is the oldest macOS the binaries were built for.
# scripts/qa/macos.sh checks the result.
# veta-cli is placed in Veta.app/Contents/MacOS; link it into your PATH:
#   ln -s /Applications/Veta.app/Contents/MacOS/veta-cli /usr/local/bin/
set -euo pipefail
src=$1 version=$2 build=$3 out=$4
minimum=${MACOSX_DEPLOYMENT_TARGET:?set it to the oldest macOS to support}
here="$(cd "$(dirname "$0")" && pwd)"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Veta.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$src/veta" "$src/veta-cli" "$app/Contents/MacOS/"
cp "$here/../icons/veta.icns" "$app/Contents/Resources/veta.icns"
cp "$here/../../LICENSE" "$here/../../crates/veta-gui/assets/LICENSE-phosphor.txt" "$app/Contents/Resources/"
# macOS takes numbers only as the version: 1.0.0 of 1.0.0-beta.1.
sed -e "s/@VERSION@/${version%%-*}/" -e "s/@BUILD@/$build/" \
    -e "s/@MINIMUM@/$minimum/" "$here/Info.plist" > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
# No certificate, so an ad-hoc signature: Apple Silicon runs nothing without
# one. What is inside is signed first, then the bundle over it.
codesign --force --sign - "$app/Contents/MacOS/veta-cli"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
mkdir "$work/dmg"
mv "$app" "$work/dmg/"
ln -s /Applications "$work/dmg/Applications"
rm -f "$out"
# Now and then hdiutil fails with "Resource busy" while macOS indexes the
# files just written: try again.
for try in 1 2 3; do
    hdiutil create -quiet -volname "Veta $version" -srcfolder "$work/dmg" -ov -format UDZO "$out" && exit
    echo "make-app: hdiutil failed (try $try)" >&2
    sleep 5
done
exit 1
