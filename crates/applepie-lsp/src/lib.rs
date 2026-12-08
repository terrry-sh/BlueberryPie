//! ApplePie LSP (Language Server Protocol): an embeddable language server
//! that feeds open documents to the static type checker (`applepie-checker`)
//! and publishes the `APxxxx` diagnostics live.
//!
//! The library builds for iOS and exposes host-scheduled actions through
//! [`server::Server::receive`] and [`server::Server::complete`], an inline
//! convenience path through [`server::Server::handle_message`], and framed
//! inline streams through [`server::Server::run`]. The desktop executable alone
//! owns stdio, worker threads, logging, and process exit codes. No ApplePie VM
//! or Python process is required.
//!
//! Scope (LSP milestone): JSON-RPC 2.0 over Content-Length framing,
//! `initialize`/`shutdown`/`exit`, full-sync `textDocument/didOpen|didChange|
//! didSave|didClose`, `textDocument/publishDiagnostics`, and branch-local
//! type hover. Go-to-definition is a future milestone.

#![forbid(unsafe_code)]

pub mod diagnostics;
pub mod jsonrpc;
pub mod server;
