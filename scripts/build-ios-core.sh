#!/usr/bin/env bash
# Compile the checked execution and analysis libraries, excluding desktop binaries.
set -euo pipefail

applepie_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$applepie_root"

if [[ "$(uname -s)" != Darwin ]]; then
    echo "iOS core builds require a macOS host with Xcode and the iOS SDKs." >&2
    exit 1
fi

# Fail before building if the selected Xcode installation lacks either SDK.
xcrun --sdk iphoneos --show-sdk-path >/dev/null
xcrun --sdk iphonesimulator --show-sdk-path >/dev/null

for applepie_target in aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios; do
    echo "Building checked execution, analyser, and LSP libraries for $applepie_target"
    cargo build --locked --release --lib \
        -p applepie-analyser -p applepie-checker -p applepie-lsp \
        -p applepie-bytecode -p applepie-compiler -p applepie-vm -p applepie-cli \
        --target "$applepie_target"
done
