#!/bin/bash
# Baut "Focus Guard.app" (Universal: Apple Silicon + Intel), FocusGuard-mac.zip (für Updates)
# und FocusGuard.dmg (zum Installieren). Läuft auf macOS (GitHub Actions), nach:
#   cargo build --release --target aarch64-apple-darwin
#   cargo build --release --target x86_64-apple-darwin
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
APP="dist/Focus Guard.app"
rm -rf dist
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" dist/AppIcon.iconset

lipo -create target/aarch64-apple-darwin/release/FocusGuard target/x86_64-apple-darwin/release/FocusGuard \
  -output "$APP/Contents/MacOS/FocusGuard"
sed "s/__VERSION__/$VER/g" assets/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"

# Icon: 512er-Vorlage in alle Größen
for s in 16 32 128 256 512; do
  sips -z $s $s assets/icon.png --out "dist/AppIcon.iconset/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2)); [ $d -gt 512 ] && d=512
  sips -z $d $d assets/icon.png --out "dist/AppIcon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns dist/AppIcon.iconset -o "$APP/Contents/Resources/AppIcon.icns"

# Ad-hoc-Signatur (ohne Apple-Konto): Pflicht auf Apple Silicon, damit die App überhaupt startet
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

(cd dist && ditto -c -k --keepParent "Focus Guard.app" FocusGuard-mac.zip)

mkdir dist/dmg
cp -R "$APP" dist/dmg/
ln -s /Applications dist/dmg/Programme
# Größe selbst vorgeben: hdiutil schätzt bei -srcfolder manchmal zu knapp ("No space left on device").
# Inhalt + 30 % + 20 MB Reserve; komprimiert (UDZO) wird die fertige Datei trotzdem klein.
df -h . | tail -1
size_mb=$(( $(du -sm dist/dmg | cut -f1) * 13 / 10 + 20 ))
echo "dmg: ${size_mb} MB"
hdiutil create -volname "Focus Guard" -srcfolder dist/dmg -size "${size_mb}m" -fs HFS+ -ov -format UDZO dist/FocusGuard.dmg >/dev/null
ls -la dist
