use applepie_checker::ast::Stmt;
use applepie_checker::{Diagnostic, DiagnosticCode};
use applepie_token::Span;
use applepie_vm::Vm;

use crate::{checked_compile_error, input_error, CheckedRunOutcome, CliError};

/// A persistent checked interpreter session. Each command is checked in the
/// context of the admitted commands, but earlier code runs only once.
#[derive(Default)]
pub struct CheckedSession {
    source: String,
    statements: Vec<Stmt>,
    vm: Vm,
}

impl CheckedSession {
    pub fn submit(&mut self, command: &str) -> CheckedRunOutcome {
        match self.run(command) {
            Ok(()) => CheckedRunOutcome {
                stdout: self.vm.take_output(),
                error: None,
            },
            Err(error) => CheckedRunOutcome {
                stdout: self.vm.take_output(),
                error: Some(error),
            },
        }
    }

    fn run(&mut self, command: &str) -> Result<(), CliError> {
        let mut source = self.source.clone();
        source.push_str(command);
        if !source.ends_with('\n') {
            source.push('\n');
        }
        let checked = applepie_checker::analyze_for_execution(&source);
        if !checked.analysis.diagnostics.is_empty() {
            return Err(CliError::Check(checked.analysis.diagnostics));
        }
        let input = checked.execution_input().map_err(input_error)?;
        if !input.module().stmts.starts_with(&self.statements) {
            return Err(CliError::Check(vec![Diagnostic::new(
                DiagnosticCode::Ap0001,
                "a new command cannot extend a previous suite".to_owned(),
                Span::new(
                    self.source.lines().count() as u32 + 1,
                    1,
                    self.source.len() as u32,
                ),
            )]));
        }
        let (program, entry) =
            applepie_compiler::checked::compile_continuation(&input, self.statements.len())
                .map_err(|error| checked_compile_error(error).1)?;
        self.source = source;
        self.statements = checked
            .module
            .expect("checked session input has a tree")
            .stmts;
        self.vm
            .run_module_from(&program, entry)
            .map_err(CliError::Vm)
    }
}
