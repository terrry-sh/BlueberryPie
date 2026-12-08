#!/usr/bin/env bash
set -euo pipefail

applepie_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
typing_revision=44f42629df028aebb783917a393172e4234ad2e7
python3 "$applepie_root/scripts/update-typing-spec.py" --check

typing_worktree=$(mktemp -d "${TMPDIR:-/tmp}/applepie-typing.XXXXXX")
typing_checkout="$typing_worktree/typing"

cleanup() {
    rm -rf -- "$typing_worktree"
}
trap cleanup EXIT

git init -q "$typing_checkout"
git -C "$typing_checkout" remote add origin https://github.com/python/typing.git
git -C "$typing_checkout" fetch -q --depth=1 origin "$typing_revision"
git -C "$typing_checkout" checkout -q --detach FETCH_HEAD

python3 "$applepie_root/scripts/typing-report.py" \
    --check --no-verify --upstream "$typing_checkout"

APPLEPIE_TYPING_CONFORMANCE_DIR="$typing_checkout" \
    cargo test --manifest-path "$applepie_root/Cargo.toml" -p applepie-checker
