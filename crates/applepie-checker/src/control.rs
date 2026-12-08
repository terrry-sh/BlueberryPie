//! Shared resource limits and cancellation for checker entry points.

#![forbid(unsafe_code)]

use std::fmt;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};

#[cfg(test)]
use std::sync::Condvar;

/// Deterministic limits for one analysis run.
///
/// These are safeguards rather than wall-clock or process-memory promises.
/// The work-unit budget is charged at explicit analysis checkpoints.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct AnalysisLimits {
    pub max_source_bytes: usize,
    pub max_project_source_bytes: usize,
    pub max_project_files: usize,
    pub max_work_units: u64,
    pub max_diagnostics: usize,
}

impl Default for AnalysisLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 1024 * 1024,
            max_project_source_bytes: 16 * 1024 * 1024,
            max_project_files: 256,
            max_work_units: 1_000_000,
            max_diagnostics: 100,
        }
    }
}

impl AnalysisLimits {
    pub(crate) fn validate(self) -> Result<Self, AnalysisFailure> {
        if self.max_source_bytes > u32::MAX as usize {
            return Err(AnalysisFailure::new(format!(
                "max_source_bytes {} exceeds the checker's u32 source-offset capacity",
                self.max_source_bytes
            )));
        }
        Ok(self)
    }
}

/// A clonable cooperative cancellation signal owned by the host.
#[derive(Debug, Clone)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
    #[cfg(test)]
    checkpoint_gate: Option<Arc<TestCheckpointGate>>,
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            #[cfg(test)]
            checkpoint_gate: None,
        }
    }
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    #[cfg(test)]
    fn with_checkpoint_gate(target: u64) -> (Self, Arc<TestCheckpointGate>) {
        let gate = Arc::new(TestCheckpointGate::new(target));
        (
            Self {
                cancelled: Arc::new(AtomicBool::new(false)),
                checkpoint_gate: Some(gate.clone()),
            },
            gate,
        )
    }

    #[cfg(test)]
    fn reach_checkpoint(&self) {
        if let Some(gate) = &self.checkpoint_gate {
            gate.reach();
        }
    }
}

#[cfg(test)]
#[derive(Debug)]
struct TestCheckpointGate {
    target: u64,
    state: Mutex<TestCheckpointState>,
    changed: Condvar,
}

#[cfg(test)]
#[derive(Debug, Default)]
struct TestCheckpointState {
    count: u64,
    reached: bool,
    released: bool,
}

#[cfg(test)]
impl TestCheckpointGate {
    fn new(target: u64) -> Self {
        Self {
            target,
            state: Mutex::new(TestCheckpointState::default()),
            changed: Condvar::new(),
        }
    }

    fn reach(&self) {
        let mut state = self.state.lock().expect("checkpoint gate is not poisoned");
        state.count = state.count.saturating_add(1);
        if state.count == self.target {
            state.reached = true;
            self.changed.notify_all();
            while !state.released {
                state = self
                    .changed
                    .wait(state)
                    .expect("checkpoint gate is not poisoned");
            }
        }
    }

    fn wait_until_reached(&self) {
        let state = self.state.lock().expect("checkpoint gate is not poisoned");
        let (state, _) = self
            .changed
            .wait_timeout_while(state, std::time::Duration::from_secs(5), |state| {
                !state.reached
            })
            .expect("checkpoint gate is not poisoned");
        assert!(
            state.reached,
            "analysis never reached checkpoint {}",
            self.target
        );
    }

    fn release(&self) {
        let mut state = self.state.lock().expect("checkpoint gate is not poisoned");
        state.released = true;
        self.changed.notify_all();
    }
}

/// The resource whose configured bound stopped an analysis.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum LimitKind {
    SourceBytes,
    ProjectSourceBytes,
    ProjectFiles,
    WorkUnits,
    Diagnostics,
}

impl LimitKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SourceBytes => "source bytes",
            Self::ProjectSourceBytes => "project source bytes",
            Self::ProjectFiles => "project files",
            Self::WorkUnits => "analysis work units",
            Self::Diagnostics => "diagnostics",
        }
    }
}

/// A deterministic resource-limit failure.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct LimitExceeded {
    pub kind: LimitKind,
    pub limit: u64,
    pub observed: u64,
}

impl fmt::Display for LimitExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} limit exceeded: observed {}, limit {}",
            self.kind.as_str(),
            self.observed,
            self.limit
        )
    }
}

/// An infrastructure or invalid-configuration failure, distinct from a
/// completed analysis that rejected its input.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct AnalysisFailure {
    message: String,
}

impl AnalysisFailure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for AnalysisFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AnalysisFailure {}

/// Explicit completion state for controlled analysis.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum AnalysisOutcome<T> {
    Complete(T),
    Cancelled,
    Limited(LimitExceeded),
    Failed(AnalysisFailure),
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) enum ControlError {
    Cancelled,
    Limited(LimitExceeded),
}

#[derive(Debug)]
struct WorkState {
    limit: u64,
    units: AtomicU64,
    stopped: AtomicBool,
    terminal: Mutex<Option<ControlError>>,
    cancellation: CancellationToken,
}

/// Cloneable work/cancellation handle for recursive checker relations.
///
/// The outer analysis control owns project/source counters, while every
/// recursive relation receives a clone of this shared handle so all modules
/// and phases charge the same request-wide work budget.
#[derive(Debug, Clone)]
pub(crate) struct WorkControl {
    state: Arc<WorkState>,
}

impl WorkControl {
    fn new(limit: u64, cancellation: &CancellationToken) -> Self {
        Self {
            state: Arc::new(WorkState {
                limit,
                units: AtomicU64::new(0),
                stopped: AtomicBool::new(false),
                terminal: Mutex::new(None),
                cancellation: cancellation.clone(),
            }),
        }
    }

    pub(crate) fn checkpoint(&self, units: u64) -> Result<(), ControlError> {
        #[cfg(test)]
        self.state.cancellation.reach_checkpoint();
        self.poll()?;
        let mut observed = 0;
        let charged =
            self.state
                .units
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                    observed = current.saturating_add(units);
                    (observed <= self.state.limit).then_some(observed)
                });
        match charged {
            Ok(_) => Ok(()),
            Err(current) => self.stop(ControlError::Limited(LimitExceeded {
                kind: LimitKind::WorkUnits,
                limit: self.state.limit,
                observed: current.saturating_add(units),
            })),
        }
    }

    pub(crate) fn poll(&self) -> Result<(), ControlError> {
        if self.state.stopped.load(Ordering::Acquire) {
            return Err(self
                .terminal()
                .expect("stopped analysis must have a terminal outcome"));
        }
        if self.state.cancellation.is_cancelled() {
            self.stop(ControlError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn terminal(&self) -> Option<ControlError> {
        self.state
            .terminal
            .lock()
            .expect("analysis control is not poisoned")
            .clone()
    }

    fn stop<T>(&self, error: ControlError) -> Result<T, ControlError> {
        let mut terminal = self
            .state
            .terminal
            .lock()
            .expect("analysis control is not poisoned");
        let error = terminal.get_or_insert(error).clone();
        self.state.stopped.store(true, Ordering::Release);
        Err(error)
    }
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("analysis was cancelled"),
            Self::Limited(limit) => write!(f, "analysis resource limit exceeded: {limit}"),
        }
    }
}

pub(crate) struct AnalysisControl<'a> {
    limits: AnalysisLimits,
    work: WorkControl,
    project_source_bytes: u64,
    project_files: u64,
    _cancellation: std::marker::PhantomData<&'a CancellationToken>,
}

impl<'a> AnalysisControl<'a> {
    pub(crate) fn new(
        limits: &AnalysisLimits,
        cancellation: &'a CancellationToken,
    ) -> Result<Self, AnalysisFailure> {
        Ok(Self {
            limits: limits.validate()?,
            work: WorkControl::new(limits.max_work_units, cancellation),
            project_source_bytes: 0,
            project_files: 0,
            _cancellation: std::marker::PhantomData,
        })
    }

    pub(crate) fn check_source_bytes(&mut self, bytes: usize) -> Result<(), ControlError> {
        self.poll()?;
        if bytes > self.limits.max_source_bytes {
            return self.stop(ControlError::Limited(LimitExceeded {
                kind: LimitKind::SourceBytes,
                limit: self.limits.max_source_bytes as u64,
                observed: bytes as u64,
            }));
        }
        Ok(())
    }

    pub(crate) fn register_project_file(&mut self) -> Result<(), ControlError> {
        self.poll()?;
        let observed = self.project_files.saturating_add(1);
        if observed > self.limits.max_project_files as u64 {
            return self.stop(ControlError::Limited(LimitExceeded {
                kind: LimitKind::ProjectFiles,
                limit: self.limits.max_project_files as u64,
                observed,
            }));
        }
        self.project_files = observed;
        Ok(())
    }

    pub(crate) fn register_project_source(&mut self, bytes: usize) -> Result<(), ControlError> {
        self.check_source_bytes(bytes)?;
        let observed = self.project_source_bytes.saturating_add(bytes as u64);
        if observed > self.limits.max_project_source_bytes as u64 {
            return self.stop(ControlError::Limited(LimitExceeded {
                kind: LimitKind::ProjectSourceBytes,
                limit: self.limits.max_project_source_bytes as u64,
                observed,
            }));
        }
        self.project_source_bytes = observed;
        Ok(())
    }

    pub(crate) fn checkpoint(&mut self, units: u64) -> Result<(), ControlError> {
        self.work.checkpoint(units)
    }

    pub(crate) fn check_diagnostics(&mut self, count: usize) -> Result<(), ControlError> {
        self.poll()?;
        if count > self.limits.max_diagnostics {
            return self.stop(ControlError::Limited(LimitExceeded {
                kind: LimitKind::Diagnostics,
                limit: self.limits.max_diagnostics as u64,
                observed: count as u64,
            }));
        }
        Ok(())
    }

    pub(crate) fn poll(&mut self) -> Result<(), ControlError> {
        self.work.poll()
    }

    pub(crate) fn terminal(&self) -> Option<ControlError> {
        self.work.terminal()
    }

    pub(crate) fn work_control(&self) -> WorkControl {
        self.work.clone()
    }

    fn stop<T>(&mut self, error: ControlError) -> Result<T, ControlError> {
        self.work.stop(error)
    }
}

impl<T> From<ControlError> for AnalysisOutcome<T> {
    fn from(error: ControlError) -> Self {
        match error {
            ControlError::Cancelled => Self::Cancelled,
            ControlError::Limited(limit) => Self::Limited(limit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analyze_controlled, AnalysisOptions};

    #[test]
    fn cancellation_interrupts_at_an_in_progress_checkpoint_and_recovers() {
        // Six stage checkpoints admit this source through parser, validation,
        // resolution, and checker entry. The seventh is the first recursive
        // type-relation checkpoint for the incompatible nested-list value.
        let (cancellation, gate) = CancellationToken::with_checkpoint_gate(7);
        let worker_token = cancellation.clone();
        let worker = std::thread::spawn(move || {
            analyze_controlled(
                "value: list[list[int]] = [[\"bad\"]]\n",
                &AnalysisOptions::default(),
                &AnalysisLimits::default(),
                &worker_token,
            )
        });
        gate.wait_until_reached();
        cancellation.cancel();
        gate.release();
        assert!(matches!(worker.join().unwrap(), AnalysisOutcome::Cancelled));

        assert!(matches!(
            analyze_controlled(
                "value: int = 1\n",
                &AnalysisOptions::default(),
                &AnalysisLimits::default(),
                &CancellationToken::new(),
            ),
            AnalysisOutcome::Complete(_)
        ));
    }
}
