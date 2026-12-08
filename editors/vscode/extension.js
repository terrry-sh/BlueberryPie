// ApplePie language server client: launches the applepie-lsp binary and wires
// it to .applpy, .applepy, and .applepie.py files. Hover types and live
// diagnostics come from the static type checker.

const path = require("path");
const fs = require("fs");
const { LanguageClient } = require("vscode-languageclient/node");

// `just dev` builds into the repository's target/debug directory. Prefer that
// fresh build over any older release binary; if neither has been built, fall
// back to `cargo run` (slower; builds on first request).
const workspaceRoot = path.join(__dirname, "..", "..");
const workspaceTarget = path.join(workspaceRoot, "target");

function serverOptions() {
  const candidates = [
    path.join(workspaceTarget, "debug", "applepie-lsp"),
    path.join(workspaceTarget, "release", "applepie-lsp"),
  ];
  const found = candidates.find((p) => fs.existsSync(p));
  if (found) {
    return {
      run: { command: found },
      debug: { command: found },
    };
  }
  const fallback = {
    command: "cargo",
    args: ["run", "-q", "-p", "applepie-lsp", "--"],
    options: { cwd: workspaceRoot },
  };
  return { run: fallback, debug: fallback };
}

let client;

async function activate() {
  const options = {
    documentSelector: [{ scheme: "file", language: "applepie" }],
    synchronize: {
      configurationSection: "applepie",
    },
  };
  client = new LanguageClient("applepie", "ApplePie", serverOptions(), options);
  await client.start();
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
