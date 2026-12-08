#!/usr/bin/env bash
# Launch the checked-out VS Code client and freshly built language server.
set -euo pipefail

applepie_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$applepie_root"

applepie_code=${APPLEPIE_CODE:-code}
if ! command -v "$applepie_code" >/dev/null 2>&1; then
    # The macOS app works even when its shell command hasn't been installed.
    applepie_mac_code="/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code"
    if [[ -z "${APPLEPIE_CODE:-}" && -x "$applepie_mac_code" ]]; then
        applepie_code=$applepie_mac_code
    else
        echo "VS Code not found. Install its 'code' shell command or set APPLEPIE_CODE to the editor CLI path." >&2
        exit 1
    fi
fi

for applepie_tool in cargo npm; do
    if ! command -v "$applepie_tool" >/dev/null 2>&1; then
        echo "Missing $applepie_tool. Install Rust and Node.js/npm, then run just dev again." >&2
        exit 1
    fi
done

# Keep the output location in sync with extension.js, even with CARGO_TARGET_DIR set.
cargo build --locked -p applepie-lsp --target-dir "$applepie_root/target"
npm ci --prefix "$applepie_root/editors/vscode" --no-audit --no-fund

exec "$applepie_code" --new-window --disable-extensions \
    --extensionDevelopmentPath="$applepie_root/editors/vscode" \
    "$applepie_root" "$applepie_root/editors/vscode/demo.applepy"
