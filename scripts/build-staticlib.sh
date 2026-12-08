#!/usr/bin/env bash
# Build a Swift-importable iOS XCFramework and a separate macOS archive.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

if [[ -z ${DEVELOPER_DIR:-} && -d /Applications/Xcode.app/Contents/Developer ]]; then
    export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
fi
export IPHONEOS_DEPLOYMENT_TARGET=${IPHONEOS_DEPLOYMENT_TARGET:-15.0}
xcrun --sdk iphoneos --show-sdk-path >/dev/null
xcrun --sdk iphonesimulator --show-sdk-path >/dev/null

profile=debug
cargo_profile=dev
case "$#:${1-}" in
    0:) ;;
    1:--release) profile=release; cargo_profile=release ;;
    *) echo 'usage: scripts/build-staticlib.sh [--release]' >&2; exit 2 ;;
esac

targets=(aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios)
for target in "${targets[@]}"; do
    cargo build --locked --profile "$cargo_profile" -p applepie-ffi --lib --target "$target"
done

out="$root/target/applepie-universal"
mkdir -p "$out"
staging=$(mktemp -d "$out/.package.XXXXXX")
trap 'rm -rf "$staging"' EXIT
mkdir -p "$staging/Headers" "$staging/simulator"
cp crates/applepie-ffi/applepie.h crates/applepie-ffi/module.modulemap "$staging/Headers/"

arm_sim="target/aarch64-apple-ios-sim/$profile/libapplepie_ffi.a"
intel_sim="target/x86_64-apple-ios/$profile/libapplepie_ffi.a"
device="target/aarch64-apple-ios/$profile/libapplepie_ffi.a"
simulator="$staging/simulator/libapplepie_ffi.a"
xcrun lipo -create "$arm_sim" "$intel_sim" -output "$simulator"
case $(xcrun lipo -archs "$simulator") in
    'arm64 x86_64'|'x86_64 arm64') ;;
    *) echo 'unexpected simulator archive architectures' >&2; exit 1 ;;
esac
[[ $(xcrun lipo -archs "$device") == arm64 ]] || {
    echo 'unexpected device archive architecture' >&2
    exit 1
}
xcodebuild -create-xcframework \
    -library "$device" -headers "$staging/Headers" \
    -library "$simulator" -headers "$staging/Headers" \
    -output "$staging/ApplePie.xcframework"
ditto -c -k --keepParent "$staging/ApplePie.xcframework" "$staging/ApplePie.xcframework.zip"

rm -rf "$out/ApplePie.xcframework"
mv "$staging/ApplePie.xcframework" "$out/ApplePie.xcframework"
mv "$staging/ApplePie.xcframework.zip" "$out/ApplePie.xcframework.zip"
mkdir -p "$out/Headers"
cp "$staging/Headers/"* "$out/Headers/"
cp "target/aarch64-apple-darwin/$profile/libapplepie_ffi.a" "$out/libapplepie-macos.a"
printf 'iOS XCFramework: %s\niOS ZIP: %s\nmacOS archive: %s\n' \
    "$out/ApplePie.xcframework" "$out/ApplePie.xcframework.zip" "$out/libapplepie-macos.a"
