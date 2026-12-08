//! C interface to the checked compiler and VM, shared by Apple host apps.

#![deny(unsafe_op_in_unsafe_fn)]

use std::path::Path;

use applepie_checker::{project::analyze_project_for_execution, AnalysisLimits};
use applepie_cli::{
    run_checked_project_with_limits, run_checked_source_with_limits, CliError, ProjectRunError,
};
use applepie_vm::{ExecutionLimits, VmErrorKind};

const LIMITS: ExecutionLimits = ExecutionLimits {
    instructions: 10_000_000,
    output_bytes: 64 * 1024,
};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplePieStatus {
    Success = 0,
    InvalidInput = 1,
    AdmissionError = 2,
    CapabilityError = 3,
    RuntimeError = 4,
    LimitExceeded = 5,
    InternalError = 6,
}

/// A borrowed UTF-8 byte buffer. Copy it before freeing the result.
/// Empty buffers have a null pointer. Buffers do not have a NUL terminator.
#[repr(C)]
pub struct ApplePieBytes {
    pub data: *const u8,
    pub len: usize,
}

impl ApplePieBytes {
    fn view(bytes: &[u8]) -> Self {
        Self {
            data: if bytes.is_empty() {
                std::ptr::null()
            } else {
                bytes.as_ptr()
            },
            len: bytes.len(),
        }
    }
}

/// An opaque, immutable owned result. Release it with `applepie_result_free`.
pub struct ApplePieResult {
    status: ApplePieStatus,
    stdout: String,
    error: String,
}

impl ApplePieResult {
    fn error(status: ApplePieStatus, error: impl Into<String>) -> Self {
        Self {
            status,
            stdout: String::new(),
            error: error.into(),
        }
    }

    fn success(stdout: String) -> Self {
        Self {
            status: ApplePieStatus::Success,
            stdout,
            error: String::new(),
        }
    }
}

fn status(error: &CliError) -> ApplePieStatus {
    match error {
        CliError::Check(_) => ApplePieStatus::AdmissionError,
        CliError::Unsupported(_) => ApplePieStatus::CapabilityError,
        CliError::Vm(error) => match error.kind {
            VmErrorKind::InstructionLimit | VmErrorKind::OutputLimit => {
                ApplePieStatus::LimitExceeded
            }
            _ => ApplePieStatus::RuntimeError,
        },
        _ => ApplePieStatus::InternalError,
    }
}

fn owned(run: impl FnOnce() -> ApplePieResult + std::panic::UnwindSafe) -> *mut ApplePieResult {
    let result = std::panic::catch_unwind(run).unwrap_or_else(|_| {
        ApplePieResult::error(
            ApplePieStatus::InternalError,
            "ApplePie encountered an internal error",
        )
    });
    Box::into_raw(Box::new(result))
}

/// The caller supplies readable bytes for the returned lifetime when len > 0.
unsafe fn utf8<'a>(data: *const u8, len: usize) -> Result<&'a str, ApplePieResult> {
    if len == 0 {
        return Ok("");
    }
    if data.is_null() || len > isize::MAX as usize {
        return Err(ApplePieResult::error(
            ApplePieStatus::InvalidInput,
            "invalid byte buffer",
        ));
    }
    // SAFETY: the caller guarantees validity of the nonempty byte buffer.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }).map_err(|_| {
        ApplePieResult::error(ApplePieStatus::InvalidInput, "input must be valid UTF-8")
    })
}

/// Returns the ApplePie FFI ABI version.
#[no_mangle]
pub extern "C" fn applepie_version() -> i32 {
    1
}

/// Check, compile, and run UTF-8 source synchronously in a fresh VM.
/// The result retains any output emitted before a runtime error or VM limit.
///
/// # Safety
/// When length is nonzero, source must point to that many readable bytes for
/// the duration of the call. A null source with zero length is valid.
#[no_mangle]
pub unsafe extern "C" fn applepie_run_checked(
    source: *const u8,
    length: usize,
) -> *mut ApplePieResult {
    owned(|| {
        if length > AnalysisLimits::default().max_source_bytes {
            return ApplePieResult::error(
                ApplePieStatus::LimitExceeded,
                "source byte limit exceeded",
            );
        }
        // SAFETY: this call inherits the caller's byte buffer contract.
        let source = match unsafe { utf8(source, length) } {
            Ok(source) => source,
            Err(result) => return result,
        };
        let outcome = run_checked_source_with_limits(source, Some(LIMITS));
        match outcome.error {
            Some(error) => ApplePieResult {
                status: status(&error),
                stdout: outcome.stdout,
                error: error.render("<source>"),
            },
            None => ApplePieResult::success(outcome.stdout),
        }
    })
}

/// Check and run an entry file and its verified local project imports.
/// Pass a zero manifest length to discover the nearest applepie.toml.
/// Paths must be UTF-8 and readable by the host process.
///
/// # Safety
/// Each nonempty path must point to its stated number of readable bytes for
/// the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn applepie_run_project(
    entry: *const u8,
    entry_length: usize,
    manifest: *const u8,
    manifest_length: usize,
) -> *mut ApplePieResult {
    owned(|| {
        // SAFETY: both buffers inherit the caller's byte buffer contract.
        let entry = match unsafe { utf8(entry, entry_length) } {
            Ok(entry) if !entry.is_empty() && !entry.contains('\0') => Path::new(entry),
            Ok(_) => {
                return ApplePieResult::error(ApplePieStatus::InvalidInput, "invalid entry path")
            }
            Err(result) => return result,
        };
        let manifest = match unsafe { utf8(manifest, manifest_length) } {
            Ok("") => None,
            Ok(manifest) if !manifest.contains('\0') => Some(Path::new(manifest)),
            Ok(_) => {
                return ApplePieResult::error(ApplePieStatus::InvalidInput, "invalid manifest path")
            }
            Err(result) => return result,
        };
        let project = match analyze_project_for_execution(entry, manifest) {
            Ok(project) => project,
            Err(error) => {
                return ApplePieResult::error(ApplePieStatus::AdmissionError, error.to_string())
            }
        };
        let outcome = run_checked_project_with_limits(&project, Some(LIMITS));
        match outcome.error {
            Some(error) => ApplePieResult {
                status: match &error {
                    ProjectRunError::Diagnostics(_) | ProjectRunError::Assumptions(_) => {
                        ApplePieStatus::AdmissionError
                    }
                    ProjectRunError::File { error, .. } => status(error),
                },
                stdout: outcome.stdout,
                error: error.to_string(),
            },
            None => ApplePieResult::success(outcome.stdout),
        }
    })
}

/// Read the execution status. A null result returns InvalidInput.
///
/// # Safety
/// The result must be null or a live result returned by ApplePie.
#[no_mangle]
pub unsafe extern "C" fn applepie_result_status(result: *const ApplePieResult) -> ApplePieStatus {
    // SAFETY: the caller guarantees the result is live or null.
    unsafe { result.as_ref() }.map_or(ApplePieStatus::InvalidInput, |result| result.status)
}

/// Borrow captured output. Valid until the result is freed.
///
/// # Safety
/// The result must be null or a live result returned by ApplePie.
#[no_mangle]
pub unsafe extern "C" fn applepie_result_stdout(result: *const ApplePieResult) -> ApplePieBytes {
    // SAFETY: the caller guarantees the result is live or null.
    ApplePieBytes::view(unsafe { result.as_ref() }.map_or(&[], |result| result.stdout.as_bytes()))
}

/// Borrow the rendered error, including source locations where available.
///
/// # Safety
/// The result must be null or a live result returned by ApplePie.
#[no_mangle]
pub unsafe extern "C" fn applepie_result_error(result: *const ApplePieResult) -> ApplePieBytes {
    // SAFETY: the caller guarantees the result is live or null.
    ApplePieBytes::view(unsafe { result.as_ref() }.map_or(&[], |result| result.error.as_bytes()))
}

/// Free an owned result. Passing null is valid.
///
/// # Safety
/// A non-null pointer must come from ApplePie and must be freed only once.
/// The result and any borrowed buffers must no longer be in use.
#[no_mangle]
pub unsafe extern "C" fn applepie_result_free(result: *mut ApplePieResult) {
    if !result.is_null() {
        // SAFETY: the caller transfers ownership of this exact allocation.
        drop(unsafe { Box::from_raw(result) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &[u8]) -> ApplePieResult {
        // SAFETY: source is a live slice and the result is immediately owned.
        unsafe { *Box::from_raw(applepie_run_checked(source.as_ptr(), source.len())) }
    }

    #[test]
    fn checked_results_separate_output_and_diagnostics() {
        let valid = run("print('café')\n".as_bytes());
        assert_eq!(valid.status, ApplePieStatus::Success);
        assert_eq!(valid.stdout, "café\n");
        assert!(valid.error.is_empty());

        let rejected = run(b"print('never')\nvalue: int = 'bad'\n");
        assert_eq!(rejected.status, ApplePieStatus::AdmissionError);
        assert!(rejected.stdout.is_empty());
        assert!(rejected.error.contains("AP2010"));

        let failed = run(b"print('first')\nraise ValueError('broken')\n");
        assert_eq!(failed.status, ApplePieStatus::RuntimeError);
        assert_eq!(failed.stdout, "first\n");
        assert!(failed.error.contains("ValueError: broken"));
    }

    #[test]
    fn invalid_input_and_output_limit_are_reported() {
        assert_eq!(run(&[0xff]).status, ApplePieStatus::InvalidInput);
        let limited = run(b"while True:\n    print('lots of output')\n");
        assert_eq!(limited.status, ApplePieStatus::LimitExceeded);
        assert!(!limited.stdout.is_empty() && limited.stdout.len() <= LIMITS.output_bytes);
        assert_eq!(run(b"").status, ApplePieStatus::Success);
    }
}
