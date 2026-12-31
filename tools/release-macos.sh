#!/usr/bin/env bash
# Packages a macOS release of gravify: gravify.app inside a .dmg disk image.
# It is sealed, but not signed with a certificate of Apple. Nothing is uploaded.
#
# Usage:
#   tools/release-macos.sh [--out <dir>] [--target <triple>] [--universal] [--no-build]

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/dist"
TARGET=""
UNIVERSAL=0
NO_BUILD=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --out) OUT="$2"; shift 2 ;;
        --target) TARGET="$2"; shift 2 ;;
        --universal) UNIVERSAL=1; shift ;;
        --no-build) NO_BUILD=1; shift ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
done

VERSION="${GRAVIFY_BUILD_VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n1)}"
# macOS takes only numbers.
NUMBERS="${VERSION%%-*}"

# Nothing goes out without the licenses of what is in it.
(cd "$ROOT" && CARGO_INCREMENTAL=0 cargo run --locked -p gravify-release -- licenses --check)

if [[ "$UNIVERSAL" -eq 1 ]]; then
    ARCH="universal"
    if [[ "$NO_BUILD" -eq 0 ]]; then
        (cd "$ROOT" && CARGO_INCREMENTAL=0 cargo build --release --locked -p gravify-app --target aarch64-apple-darwin)
        (cd "$ROOT" && CARGO_INCREMENTAL=0 cargo build --release --locked -p gravify-app --target x86_64-apple-darwin)
    fi
    BIN_ARM="$ROOT/target/aarch64-apple-darwin/release/gravify"
    BIN_X64="$ROOT/target/x86_64-apple-darwin/release/gravify"
else
    if [[ -n "$TARGET" ]]; then
        ARCH="${TARGET%%-*}"
        BIN="$ROOT/target/$TARGET/release/gravify"
        if [[ "$NO_BUILD" -eq 0 ]]; then
            (cd "$ROOT" && CARGO_INCREMENTAL=0 cargo build --release --locked -p gravify-app --target "$TARGET")
        fi
    else
        ARCH="$(uname -m)"
        BIN="$ROOT/target/release/gravify"
        if [[ "$NO_BUILD" -eq 0 ]]; then
            (cd "$ROOT" && CARGO_INCREMENTAL=0 cargo build --release --locked -p gravify-app)
        fi
    fi
fi

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

STAGE="$OUT/dmg-stage"
APP="$STAGE/gravify.app"
rm -rf "$STAGE"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

if [[ "$UNIVERSAL" -eq 1 ]]; then
    lipo -create -output "$APP/Contents/MacOS/gravify" "$BIN_ARM" "$BIN_X64"
else
    if [[ ! -x "$BIN" ]]; then
        echo "Release binary not found at $BIN" >&2
        exit 1
    fi
    cp "$BIN" "$APP/Contents/MacOS/gravify"
fi
chmod 0755 "$APP/Contents/MacOS/gravify"

# Build .icns from assets/icon/gravify.png using macOS sips + iconutil.
ICONSET="$OUT/gravify.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
SRC_PNG="$ROOT/assets/icon/gravify.png"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$SRC_PNG" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$SRC_PNG" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/gravify.icns"
rm -rf "$ICONSET"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>gravify</string>
    <key>CFBundleExecutable</key>
    <string>gravify</string>
    <key>CFBundleIconFile</key>
    <string>gravify.icns</string>
    <key>CFBundleIdentifier</key>
    <string>com.loreanxavier.gravify</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>gravify</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${NUMBERS}</string>
    <key>CFBundleVersion</key>
    <string>${NUMBERS}</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>CFBundleURLTypes</key>
    <array>
        <dict>
            <key>CFBundleURLName</key>
            <string>Spotify URI</string>
            <key>CFBundleURLSchemes</key>
            <array>
                <string>spotify</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
EOF

cp "$ROOT/LICENSE" "$ROOT/NOTICE.md" "$ROOT/THIRD_PARTY.md" "$APP/Contents/Resources"

# The linker signs only the program for Apple silicon and not the folder around it. A Mac that loaded such an app from
# the internet calls it damaged and offers no way to open it. With a seal it can be allowed in the settings.
codesign --force --sign - "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

ln -s /Applications "$STAGE/Applications"

DMG="$OUT/gravify-${VERSION}-${ARCH}-macos.dmg"
rm -f "$DMG"
# hdiutil can guess too small a size and then says "No space left on device", as it does when the disk is full.
# Room that stays empty takes nothing in the compressed image.
CONTENT="$(du -sm "$STAGE" | cut -f1)"
echo "The image holds $CONTENT MB. Free on the disk:"
df -h "$OUT"
hdiutil create -volname "gravify" -srcfolder "$STAGE" -size "$((CONTENT * 5 / 4 + 64))m" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"

(cd "$OUT" && shasum -a 256 "$(basename "$DMG")" > SHA256SUMS.txt)
echo "gravify $VERSION"
ls -lh "$DMG" "$OUT/SHA256SUMS.txt"
