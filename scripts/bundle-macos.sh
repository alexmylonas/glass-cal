#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

APP_NAME="GlassCal"
BIN_NAME="glasscal"
OUT_DIR="$ROOT_DIR/dist"
APP_DIR="$OUT_DIR/$APP_NAME.app"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

MODE="host"
TARGET=""
SIGN_DEV_ID=false
NOTARIZE=false
PACKAGE_ZIP=false
PACKAGE_DMG=false
NOTARY_PROFILE="${NOTARY_PROFILE:-glasscal-notary}"

usage() {
    cat <<EOF
Usage: $0 [options]

Options:
  --universal          Build a Universal2 (arm64 + x86_64) app bundle
  --target <triple>    Build for a specific Rust target triple
  --sign               Sign with Developer ID Application (Hardened Runtime + timestamp)
  --notarize           Notarize with Apple and staple ticket (implies --sign --zip)
  --zip                Create distributable .zip and .sha256 in dist/
  --dmg                Create drag-to-Applications .dmg installer and .sha256 in dist/
  --release            Full release build (equivalent to: --universal --sign --notarize --zip --dmg)
  -h, --help           Show this help message

Environment overrides:
  CODESIGN_IDENTITY    Signing identity (auto-detected for --sign; defaults to '-' ad-hoc otherwise)
  NOTARY_PROFILE       xcrun notarytool keychain profile name (default: glasscal-notary)
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --universal)
            MODE="universal"
            shift
            ;;
        --target)
            MODE="target"
            TARGET="${2:?missing value for --target}"
            shift 2
            ;;
        --sign)
            SIGN_DEV_ID=true
            shift
            ;;
        --notarize)
            SIGN_DEV_ID=true
            NOTARIZE=true
            PACKAGE_ZIP=true
            shift
            ;;
        --zip)
            PACKAGE_ZIP=true
            shift
            ;;
        --dmg)
            PACKAGE_DMG=true
            shift
            ;;
        --release)
            MODE="universal"
            SIGN_DEV_ID=true
            NOTARIZE=true
            PACKAGE_ZIP=true
            PACKAGE_DMG=true
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$VERSION" ]]; then
    echo "Failed to read version from Cargo.toml" >&2
    exit 1
fi

check_rust_target() {
    local triple="$1"
    if command -v rustup >/dev/null 2>&1; then
        if ! rustup target list --installed | grep -qx "$triple"; then
            echo "Missing Rust target '$triple'. Install it first with:" >&2
            echo "  rustup target add $triple" >&2
            exit 1
        fi
    fi
}

resolve_signing_identity() {
    if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
        echo "$CODESIGN_IDENTITY"
        return
    fi

    if [[ "$SIGN_DEV_ID" == true ]]; then
        local detected
        detected="$(security find-identity -v -p codesigning \
            | sed -n 's/.*"\(Developer ID Application:[^"]*\)".*/\1/p' \
            | head -n 1)"
        if [[ -z "$detected" ]]; then
            echo "No 'Developer ID Application' certificate found in Keychain." >&2
            echo "Create one in Xcode -> Settings -> Accounts -> Manage Certificates," >&2
            echo "or pass CODESIGN_IDENTITY explicitly." >&2
            exit 1
        fi
        echo "$detected"
    else
        echo "-"
    fi
}

SIGN_ID="$(resolve_signing_identity)"

rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

if [[ "$MODE" == "universal" ]]; then
    check_rust_target "aarch64-apple-darwin"
    check_rust_target "x86_64-apple-darwin"
    echo "Building universal binary ($BIN_NAME v$VERSION)..."
    cargo build --release --locked --target aarch64-apple-darwin
    cargo build --release --locked --target x86_64-apple-darwin
    lipo -create \
        "target/aarch64-apple-darwin/release/$BIN_NAME" \
        "target/x86_64-apple-darwin/release/$BIN_NAME" \
        -output "$MACOS_DIR/$BIN_NAME"
    ZIP_SUFFIX="universal"
elif [[ "$MODE" == "target" ]]; then
    check_rust_target "$TARGET"
    echo "Building $BIN_NAME v$VERSION for $TARGET..."
    cargo build --release --locked --target "$TARGET"
    cp "target/$TARGET/release/$BIN_NAME" "$MACOS_DIR/$BIN_NAME"
    ZIP_SUFFIX="$TARGET"
else
    echo "Building $BIN_NAME v$VERSION..."
    cargo build --release --locked
    cp "target/release/$BIN_NAME" "$MACOS_DIR/$BIN_NAME"
    ZIP_SUFFIX="$(uname -m)"
fi

chmod +x "$MACOS_DIR/$BIN_NAME"
cp "$ROOT_DIR/macos/AppIcon.icns" "$RESOURCES_DIR/AppIcon.icns"
sed "s/__VERSION__/$VERSION/g" "$ROOT_DIR/macos/Info.plist" > "$CONTENTS_DIR/Info.plist"

if [[ "$SIGN_ID" == "-" ]]; then
    echo "Signing $APP_NAME.app (ad-hoc)..."
    codesign --force --sign - "$APP_DIR"
else
    echo "Signing $APP_NAME.app with '$SIGN_ID' (Hardened Runtime + timestamp)..."
    codesign --force --options runtime --timestamp --sign "$SIGN_ID" "$APP_DIR"
fi

codesign --verify --deep --strict "$APP_DIR"
echo "Bundled $APP_DIR"

if [[ "$NOTARIZE" == true ]]; then
    NOTARY_ZIP="$OUT_DIR/$APP_NAME-notary-upload.zip"
    rm -f "$NOTARY_ZIP"
    ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$NOTARY_ZIP"

    echo "Submitting to Apple notarization service (keychain profile: '$NOTARY_PROFILE')..."
    xcrun notarytool submit "$NOTARY_ZIP" --keychain-profile "$NOTARY_PROFILE" --wait
    rm -f "$NOTARY_ZIP"

    echo "Stapling notarization ticket..."
    xcrun stapler staple "$APP_DIR"
    xcrun stapler validate "$APP_DIR"
    spctl --assess --type execute --verbose "$APP_DIR"
fi

if [[ "$PACKAGE_ZIP" == true ]]; then
    FINAL_ZIP="$OUT_DIR/$APP_NAME-macos-$ZIP_SUFFIX.zip"
    rm -f "$FINAL_ZIP" "$FINAL_ZIP.sha256"
    # Re-archive after stapling so the offline Gatekeeper ticket is included inside the zip.
    ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$FINAL_ZIP"
    (cd "$OUT_DIR" && shasum -a 256 "$(basename "$FINAL_ZIP")" > "$(basename "$FINAL_ZIP").sha256")
    echo "Packaged $FINAL_ZIP"
    echo "Checksum: $(cat "$FINAL_ZIP.sha256")"
fi

if [[ "$PACKAGE_DMG" == true ]]; then
    FINAL_DMG="$OUT_DIR/$APP_NAME-macos-$ZIP_SUFFIX.dmg"
    RW_DMG="$OUT_DIR/.$APP_NAME-rw.dmg"
    DMG_STAGE="$OUT_DIR/.dmg-stage"

    rm -rf "$DMG_STAGE" "$RW_DMG" "$FINAL_DMG" "$FINAL_DMG.sha256"
    mkdir -p "$DMG_STAGE/.background"
    cp -R "$APP_DIR" "$DMG_STAGE/$APP_NAME.app"
    ln -s /Applications "$DMG_STAGE/Applications"
    cp "$ROOT_DIR/macos/dmg-background.tiff" "$DMG_STAGE/.background/background.tiff"
    cp "$ROOT_DIR/macos/AppIcon.icns" "$DMG_STAGE/.VolumeIcon.icns"

    echo "Creating styled $FINAL_DMG..."
    hdiutil create \
        -volname "$APP_NAME" \
        -srcfolder "$DMG_STAGE" \
        -ov \
        -format UDRW \
        -fs HFS+ \
        "$RW_DMG" >/dev/null
    rm -rf "$DMG_STAGE"

    ATTACH_OUT="$(hdiutil attach -readwrite -noverify -noautoopen "$RW_DMG")"
    DEV_NODE="$(echo "$ATTACH_OUT" | awk '$1 ~ /^\/dev\// {print $1; exit}')"
    MOUNT_DIR="$(echo "$ATTACH_OUT" | awk -F'\t' '/\/Volumes\// {print $NF; exit}')"
    VOL_NAME="$(basename "$MOUNT_DIR")"

    cleanup_dmg() {
        if [[ -n "${DEV_NODE:-}" ]]; then
            hdiutil detach "$DEV_NODE" -quiet 2>/dev/null || true
        fi
        rm -f "$RW_DMG"
    }
    trap cleanup_dmg EXIT

    if command -v SetFile >/dev/null 2>&1; then
        SetFile -a C "$MOUNT_DIR"
        SetFile -a V "$MOUNT_DIR/.background" "$MOUNT_DIR/.VolumeIcon.icns"
    fi

    osascript <<APPLESCRIPT
tell application "Finder"
    tell disk "$VOL_NAME"
        open
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set the bounds of container window to {400, 200, 1000, 580}
        set viewOptions to the icon view options of container window
        set arrangement of viewOptions to not arranged
        set icon size of viewOptions to 108
        set text size of viewOptions to 13
        set background picture of viewOptions to file ".background:background.tiff"
        set position of item "$APP_NAME.app" of container window to {172, 168}
        set position of item "Applications" of container window to {428, 168}
        close
        open
        update without registering applications
        delay 2
        close
    end tell
end tell
APPLESCRIPT

    sync
    hdiutil detach "$DEV_NODE" -quiet
    DEV_NODE=""
    trap - EXIT
    hdiutil convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -ov -o "$FINAL_DMG" >/dev/null
    rm -f "$RW_DMG"

    if [[ "$SIGN_ID" != "-" ]]; then
        echo "Signing $FINAL_DMG..."
        codesign --force --timestamp --sign "$SIGN_ID" "$FINAL_DMG"
    fi

    if [[ "$NOTARIZE" == true ]]; then
        echo "Notarizing $FINAL_DMG..."
        xcrun notarytool submit "$FINAL_DMG" --keychain-profile "$NOTARY_PROFILE" --wait
        xcrun stapler staple "$FINAL_DMG"
        xcrun stapler validate "$FINAL_DMG"
    fi

    (cd "$OUT_DIR" && shasum -a 256 "$(basename "$FINAL_DMG")" > "$(basename "$FINAL_DMG").sha256")
    echo "Packaged $FINAL_DMG"
    echo "Checksum: $(cat "$FINAL_DMG.sha256")"
fi
