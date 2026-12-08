default: check

# Build and open the current analyser in VS Code with its LSP and demo loaded.
dev:
    ./scripts/dev.sh

# Run the full workspace test suite.
test:
    cargo test --workspace

# Lint all targets with warnings as errors.
clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# Check formatting (read-only).
fmt:
    cargo fmt --all --check

# Apply formatting.
fmt-fix:
    cargo fmt --all

# Formatting + lint + tests, in that order.
check: fmt clippy test
    python3 ./scripts/test-interpreter-audit.py
    python3 ./scripts/interpreter-audit.py --inventory-only --json target/interpreter-audit/inventory.json

# Versioned rule/evidence validation (exact CPython 3.15.0 required).
spec-check:
    "${APPLEPIE_PY315:-python3.15}" ./scripts/spec-check.py

# Exact checked-runtime comparison, without rerunning the checker catalogue.
runtime-check:
    "${APPLEPIE_PY315:-python3.15}" ./scripts/spec-check.py --runtime-only

# Portable checked interpreter functional suite. The combined gate requires iOS Simulator.
functional-check *ARGS:
    python3 ./scripts/test-functional.py
    python3 ./scripts/functional.py {{ARGS}}

functional-check-host *ARGS:
    python3 ./scripts/test-functional.py
    python3 ./scripts/functional.py --platform host {{ARGS}}

functional-check-simulator *ARGS:
    python3 ./scripts/functional.py --platform simulator {{ARGS}}

functional-case ID *ARGS:
    python3 ./scripts/functional.py --case {{ID}} {{ARGS}}

functional-coverage *ARGS:
    python3 ./scripts/functional.py --coverage {{ARGS}}

functional-check-all *ARGS:
    python3 ./scripts/functional.py --all {{ARGS}}

# Compile-only inventory; use --collect for fresh host/simulator/oracle evidence.
interpreter-audit *ARGS:
    python3 ./scripts/interpreter-audit.py {{ARGS}}

# Strict evidence closure; accepts --through and either --collect or receipt paths.
interpreter-audit-all *ARGS:
    python3 ./scripts/interpreter-audit.py --strict {{ARGS}}

# Explicitly regenerate the public rule index.
spec-doc:
    "${APPLEPIE_PY315:-python3.15}" ./scripts/spec-check.py --catalogue-only --write-doc

# Check the controlled reference projects under Python 3.15 and exercise
# their documented behavior with the pinned interpreter.
reference-check:
    cargo run -q -p applepie-cli -- check examples/strict/configuration
    cargo run -q -p applepie-cli -- check examples/strict/transitions
    cargo run -q -p applepie-cli -- check examples/strict/transforms
    cargo run -q -p applepie-cli -- check examples/strict/transform_client
    "${APPLEPIE_PY315:-python3.15}" -B examples/strict/tests/run_examples.py
    "${APPLEPIE_PY315:-python3.15}" -B examples/strict/tests/check_negative.py
    "${APPLEPIE_PY315:-python3.15}" -B examples/strict/tests/check_metadata.py
    cargo test -q -p applepie-lsp --test reference_projects

# Reproduce the host-specific reference latency report (not a quality gate).
reference-measure:
    cargo build --release -p applepie-cli
    "${APPLEPIE_PY315:-python3.15}" -B examples/strict/tests/measure.py --runs 100
    /usr/bin/time -l target/release/applepie check examples/strict/configuration
    /usr/bin/time -l target/release/applepie check examples/strict/transform_client

# Deterministic M42 resource, recovery, cycle, and framed-transport seeds.
robustness-check:
    cargo test -p applepie-checker --test control
    cargo test -p applepie-checker cancellation_interrupts_at_an_in_progress_checkpoint_and_recovers
    cargo test -p applepie-checker recursive_substitution_charges_each_type_node
    cargo test -p applepie-checker recursive_rendering_charges_each_type_node
    cargo test -p applepie-checker recursive_error_audit_charges_each_type_node
    cargo test -p applepie-checker recursive_union_flattening_charges_each_type_node
    cargo test -p applepie-checker recursive_generic_unification_charges_each_type_node
    cargo test -p applepie-checker validation_walk_uses_the_shared_work_control
    cargo test -p applepie-checker import_resolution_walk_uses_the_shared_work_control
    cargo test -p applepie-checker flow_walk_uses_the_shared_work_control
    cargo test -p applepie-checker project_graph_walk_uses_the_shared_work_control
    cargo test -p applepie-checker depth_limits_survive_a_small_stack_subprocess
    cargo test -p applepie-checker manifest_and_module_cycles_terminate_with_canonical_roots
    cargo test -p applepie-lsp jsonrpc::tests
    cargo test -p applepie-lsp source_limit_is_not_published_as_a_completed_rejection
    cargo test -p applepie-lsp configured_source_limit_is_a_project_failure_not_standalone_success
    cargo test -p applepie-lsp standalone_cache_tracks_versions_generations_and_profile_changes
    cargo test -p applepie-lsp completed_analysis_caches_obey_the_session_retained_byte_budget
    cargo test -p applepie-lsp zero_length_sources_cannot_bypass_the_cache_entry_cap
    cargo test -p applepie-lsp dependency_edits_republish_consumers_and_hover_uses_latest_revision
    cargo test -p applepie-lsp owned_jobs_are_send_and_reject_stale_completions
    cargo test -p applepie-lsp configured_job_executes_from_its_frozen_snapshot
    cargo test -p applepie-lsp configured_documents_share_one_exact_project_cache_entry
    cargo test -p applepie-lsp receive_
    cargo test -p applepie-lsp watched_file_changes_cancel_and_recapture_open_projects
    cargo test -p applepie-lsp --bin applepie-lsp desktop_

# Host-only bounded mutation corpus; intentionally separate from the iOS graph.
fuzz-smoke:
    cargo run -q -p applepie-fuzz-smoke -- --cases 512

# Reproduce M42's in-process host baseline (not an ordinary quality gate).
m42-measure:
    cargo build --release -p applepie-m42-measure
    target/release/applepie-m42-measure --runs 100
    /usr/bin/time -l target/release/applepie-m42-measure --runs 100

# Cross-build all analyser and LSP libraries for iOS device and simulators.
ios-build:
    ./scripts/build-ios-core.sh

# Full host quality gate plus required iOS library builds (macOS with Xcode).
check-apple: check ios-build functional-check

# Complete milestone release gate. Missing pinned interpreters or iOS SDKs are
# explicit failures; this target never silently skips a required environment.
release-check: check-apple typing-report spec-check robustness-check reference-check

# Validate the ledger against the exact pinned python/typing inventory and run
# ApplePie's adapted conformance evidence. This is the only networked test path.
typing-conformance:
    ./scripts/typing-conformance.sh

# Validate adapted evidence and print the checked-in conformance audit.
# Pass an upstream filename for its case-level detail.
typing-report *ARGS:
    python3 ./scripts/typing-report.py {{ARGS}}

# Regenerate the two manifest-owned summary tables in TYPING_SPEC.md.
typing-spec-doc:
    python3 ./scripts/update-typing-cases.py --sync-ledger
    python3 ./scripts/update-typing-spec.py

# Run the CLI binary (no ARGS starts the REPL).
run *ARGS:
    cargo run -p applepie-cli -- {{ARGS}}

# Start the interactive REPL.
repl:
    cargo run -p applepie-cli --

# Run a script file.
run-file FILE:
    cargo run -p applepie-cli -- {{FILE}}

# Print a script's bytecode disassembly.
dis FILE:
    cargo run -p applepie-cli -- --dis {{FILE}}

# Statically type-check a file with the M8 checker (APxxxx diagnostics).
check-file FILE:
    cargo run -p applepie-cli -- check {{FILE}}

# Run the Language Server Protocol server on stdio (LSP milestone).
lsp:
    cargo run -p applepie-lsp --

# Build the LSP server binary (used by the VSCode extension client).
lsp-build:
    cargo build -p applepie-lsp

# Build the Apple static libraries and package the iOS XCFramework (release).
staticlib:
    ./scripts/build-staticlib.sh --release

# Link the packaged framework into a Swift app and run it on iOS Simulator.
swift-check: staticlib
    python3 ./scripts/test-swift-embedding.py
