#!/usr/bin/env bash
set -euo pipefail
applepie_root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
applepie_target=${1:?pass simulator Rust target}
applepie_bundle_id=${2:?pass isolated bundle ID}
case "$applepie_target" in
    aarch64-apple-ios-sim) applepie_arch=arm64 ;;
    x86_64-apple-ios) applepie_arch=x86_64 ;;
    *) echo "unsupported simulator target: $applepie_target" >&2; exit 2 ;;
esac
applepie_sdk=$(xcrun --sdk iphonesimulator --show-sdk-path)
applepie_bundle="$applepie_root/target/functional/ApplePieFunctional.app"
mkdir -p "$applepie_bundle"
cp "$applepie_root/tools/applepie-functional/ios/Info.plist" "$applepie_bundle/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $applepie_bundle_id" "$applepie_bundle/Info.plist"
xcrun --sdk iphonesimulator clang -fobjc-arc \
    -target "$applepie_arch-apple-ios15.0-simulator" -isysroot "$applepie_sdk" \
    "$applepie_root/tools/applepie-functional/ios/main.m" \
    "$applepie_root/target/$applepie_target/release/libapplepie_functional.a" \
    -framework Foundation \
    -o "$applepie_bundle/ApplePieFunctional"
