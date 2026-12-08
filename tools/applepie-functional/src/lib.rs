//! One portable checked-execution worker, shared by host and simulator adapters.
use applepie_cli::{compile_checked_source_staged, CliError};
use applepie_vm::{Vm, VmError, VmErrorKind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::{c_char, CStr};
use std::fs;
use std::path::Path;

mod project;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub schema: u8,
    pub run_id: String,
    pub case_id: String,
    pub milestone: u8,
    pub platform: String,
    pub source: String,
    #[serde(default)]
    pub supplements: Vec<String>,
}

#[derive(Serialize)]
pub struct Observation {
    pub schema: u8,
    pub run_id: String,
    pub case_id: String,
    pub milestone: u8,
    pub platform: String,
    pub stage: &'static str,
    pub outcome: &'static str,
    pub vm_started: bool,
    pub stdout: String,
    pub detail: Value,
    pub supplements: Value,
}

fn vm_detail(error: &VmError) -> Value {
    let (cause, suppress_context) = match &error.kind {
        VmErrorKind::Raised {
            cause,
            suppress_context,
            ..
        } => (cause.as_ref().map(|e| vm_detail(e)), *suppress_context),
        _ => (None, false),
    };
    json!({"class":error.class(),"message":error.to_string(),"line":error.span.line,
        "column":error.span.col,"cause":cause,"suppress_context":suppress_context})
}

fn check_limits() -> Result<bool, String> {
    let looping = compile_checked_source_staged(
        "try:\n    while True:\n        print('x')\nexcept Exception:\n    print('caught')\n",
    )
    .map_err(|e| format!("limit supplement compilation: {e:?}"))?;
    let mut vm = Vm::new();
    vm.set_test_limits(12, 64 * 1024);
    let instruction = matches!(
        vm.run_module(&looping).err().map(|e| e.kind),
        Some(VmErrorKind::InstructionLimit)
    ) && !vm.output().contains("caught");
    let output = compile_checked_source_staged("print('long')\n")
        .map_err(|e| format!("output supplement compilation: {e:?}"))?;
    let mut vm = Vm::new();
    vm.set_test_limits(1000, 3);
    let overflow = matches!(
        vm.run_module(&output).err().map(|e| e.kind),
        Some(VmErrorKind::OutputLimit)
    ) && vm.output().is_empty();
    Ok(instruction && overflow)
}

fn check_execution_input_limit() -> Result<bool, String> {
    let mut source = String::from("print('must not run')\ndef crowded() -> None:\n");
    for index in 0..260 {
        source.push_str(&format!("    value_{index}: int = {index}\n"));
    }
    source.push_str("crowded()\n");
    let result = observe(Request {
        schema: 1,
        run_id: "execution-input-limit".into(),
        case_id: "admission.execution_input_limit".into(),
        milestone: 61,
        platform: "host".into(),
        source,
        supplements: Vec::new(),
    })?;
    Ok(result.stage == "execution_input"
        && result.outcome == "harness_error"
        && !result.vm_started
        && result.stdout.is_empty())
}

fn check_isolation() -> Result<bool, String> {
    let first = compile_checked_source_staged("marker: int = 7\n")
        .map_err(|e| format!("isolation compilation: {e:?}"))?;
    let second = compile_checked_source_staged("print('fresh')\n")
        .map_err(|e| format!("isolation compilation: {e:?}"))?;
    let mut original = Vm::new();
    original.run_module(&first).map_err(|e| e.to_string())?;
    let mut fresh = Vm::new();
    fresh.run_module(&second).map_err(|e| e.to_string())?;
    Ok(original.global_names().any(|name| name == "marker")
        && !fresh.global_names().any(|name| name == "marker")
        && fresh.output() == "fresh\n")
}

pub fn observe(request: Request) -> Result<Observation, String> {
    if request.schema != 1
        || request.run_id.is_empty()
        || request.case_id.is_empty()
        || request.source.len() > 1024 * 1024
        || !matches!(request.platform.as_str(), "host" | "simulator")
        || request.supplements.iter().any(|s| {
            !matches!(
                s.as_str(),
                "recovery"
                    | "forced_gc"
                    | "limits"
                    | "execution_input"
                    | "isolation"
                    | "project_snapshot"
            )
        })
    {
        return Err("invalid worker request".into());
    }
    let mut result = Observation {
        schema: 1,
        run_id: request.run_id,
        case_id: request.case_id,
        milestone: request.milestone,
        platform: request.platform,
        stage: "runtime",
        outcome: "success",
        vm_started: false,
        stdout: String::new(),
        detail: Value::Null,
        supplements: Value::Null,
    };
    let program = match compile_checked_source_staged(&request.source) {
        Ok(program) => program,
        Err((stage, error)) => {
            result.stage = stage;
            result.outcome = match stage {
                "analysis" => "analysis_error",
                "capability" => "capability_error",
                _ => "harness_error",
            };
            result.detail = match error {
                CliError::Check(diagnostics) => json!({"diagnostics": diagnostics.iter().map(|d|
                    json!({"code":d.code.to_string(),"line":d.span.line,"column":d.span.col,"message":d.message})
                ).collect::<Vec<_>>() }),
                CliError::Unsupported(capability) => json!({"feature":capability.feature,
                    "line":capability.span.line,"column":capability.span.col}),
                other => json!({"message":other.message(),"line":other.span().line}),
            };
            return Ok(result);
        }
    };
    let mut vm = Vm::new();
    vm.set_test_limits(10_000_000, 64 * 1024);
    result.vm_started = true;
    let error = vm.run_module(&program).err();
    result.stdout = vm.output().to_owned();
    if let Some(ref error) = error {
        result.outcome = if matches!(
            error.kind,
            VmErrorKind::InstructionLimit | VmErrorKind::OutputLimit
        ) {
            "harness_error"
        } else {
            "runtime_error"
        };
        result.detail = vm_detail(error);
    }
    let mut supplements = serde_json::Map::new();
    if request.supplements.iter().any(|s| s == "recovery") {
        let next = compile_checked_source_staged(
            "try:\n    raise ValueError('fresh')\nexcept ValueError:\n    print('recovered')\n",
        )
        .map_err(|e| format!("recovery compilation: {e:?}"))?;
        let before = vm.output().to_owned();
        let globals_before: std::collections::HashSet<String> =
            vm.global_names().map(str::to_owned).collect();
        let recovered = vm.run_module(&next).is_ok()
            && vm.output() == format!("{before}recovered\n")
            && globals_before == vm.global_names().map(str::to_owned).collect();
        supplements.insert("recovery".into(), json!(recovered));
    }
    if request.supplements.iter().any(|s| s == "forced_gc") {
        let mut pressured = Vm::new();
        pressured.set_test_limits(10_000_000, 64 * 1024);
        pressured.set_test_force_gc();
        let pressured_error = pressured.run_module(&program).err();
        let same = pressured.output() == result.stdout
            && pressured_error.as_ref().map(vm_detail) == error.as_ref().map(vm_detail);
        supplements.insert("forced_gc".into(), json!(same));
    }
    if request.supplements.iter().any(|s| s == "limits") {
        supplements.insert("limits".into(), json!(check_limits()?));
    }
    if request.supplements.iter().any(|s| s == "execution_input") {
        supplements.insert(
            "execution_input".into(),
            json!(check_execution_input_limit()?),
        );
    }
    if request.supplements.iter().any(|s| s == "isolation") {
        supplements.insert("isolation".into(), json!(check_isolation()?));
    }
    if request.supplements.iter().any(|s| s == "project_snapshot") {
        supplements.insert("project_snapshot".into(), json!(project::check_snapshot()?));
    }
    if !supplements.is_empty() {
        result.supplements = Value::Object(supplements);
    }
    Ok(result)
}

pub fn run_files(request_path: &Path, result_path: &Path) -> Result<(), String> {
    let bytes = fs::read(request_path).map_err(|e| e.to_string())?;
    if bytes.len() > 1024 * 1024 + 4096 {
        return Err("request too large".into());
    }
    let request: Request = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let result = observe(request)?;
    let bytes = serde_json::to_vec(&result).map_err(|e| e.to_string())?;
    if bytes.len() > 1024 * 1024 {
        return Err("result too large".into());
    }
    let temp = result_path.with_extension("tmp");
    fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    fs::rename(temp, result_path).map_err(|e| e.to_string())
}

/// Test-only C entry point for the iOS app. Paths must refer to its container.
///
/// # Safety
/// Both pointers must be valid NUL-terminated UTF-8 path strings for the
/// duration of this call. The app owns the request and result paths.
#[no_mangle]
pub unsafe extern "C" fn applepie_functional_run(
    request: *const c_char,
    result: *const c_char,
) -> i32 {
    if request.is_null() || result.is_null() {
        return 2;
    }
    let Ok(request) = CStr::from_ptr(request).to_str() else {
        return 2;
    };
    let Ok(result) = CStr::from_ptr(result).to_str() else {
        return 2;
    };
    if run_files(Path::new(request), Path::new(result)).is_ok() {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_bypass_python_handlers_and_vm_recovers() {
        let program = compile_checked_source_staged(
            "try:\n    while True:\n        print('x')\nexcept Exception:\n    print('caught')\n",
        )
        .unwrap();
        let mut vm = Vm::new();
        vm.set_test_limits(12, 64 * 1024);
        assert!(matches!(
            vm.run_module(&program).unwrap_err().kind,
            VmErrorKind::InstructionLimit
        ));
        assert!(!vm.output().contains("caught"));
        vm.take_output();
        vm.set_test_limits(1000, 64 * 1024);
        let next = compile_checked_source_staged("print('recovered')\n").unwrap();
        vm.run_module(&next).unwrap();
        assert_eq!(vm.output(), "recovered\n");

        let mut vm = Vm::new();
        vm.set_test_limits(1000, 3);
        let output = compile_checked_source_staged("print('long')\n").unwrap();
        assert!(matches!(
            vm.run_module(&output).unwrap_err().kind,
            VmErrorKind::OutputLimit
        ));
        assert!(vm.output().is_empty());
    }

    #[test]
    fn execution_input_limit_stops_before_vm_entry() {
        assert!(check_execution_input_limit().unwrap());
    }
}
