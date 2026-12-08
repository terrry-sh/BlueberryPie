use std::env;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use applepie_checker::PythonVersion;
use applepie_cli::{
    check_project_with_manifest_and_options, check_project_with_options,
    disassemble_checked_project, run_checked_source_outcome, CheckedSession,
};
use applepie_token::TokenKind;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-v" | "--version") => {
            println!("applepie {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("-h" | "--help") => {
            print_help();
            ExitCode::SUCCESS
        }
        Some("check") => match parse_check_args(args.get(1..).unwrap_or_default()) {
            Ok((path, manifest, version)) => run_check(&path, manifest.as_deref(), version),
            Err(error) => {
                eprintln!("applepie: {error}");
                eprintln!(
                    "usage: applepie check [--python-version 3.15] [--manifest PATH] FILE|DIR"
                );
                ExitCode::FAILURE
            }
        },
        Some("run") => match args.get(1..).unwrap_or_default() {
            [file] => run_checked_file(Path::new(file), None),
            [option, manifest, file] if option == "--manifest" => {
                run_checked_file(Path::new(file), Some(Path::new(manifest)))
            }
            _ => {
                eprintln!("usage: applepie run [--manifest PATH] FILE");
                ExitCode::FAILURE
            }
        },
        Some("repl") if args.len() == 1 => checked_repl(),
        Some("--dis") => match args.get(1) {
            Some(file) => run_disassembly(file),
            None => {
                eprintln!("usage: applepie --dis FILE");
                ExitCode::FAILURE
            }
        },
        Some("-") => run_stdin(),
        Some(file) => run_checked_file(Path::new(file), None),
        None => checked_repl(),
    }
}

fn print_help() {
    println!(
        "applepie {} — an embeddable Python-like language and strict static type checker",
        env!("CARGO_PKG_VERSION")
    );
    println!("usage:");
    println!("  applepie run [--manifest PATH] FILE    run a checked file and its imports");
    println!("  applepie [FILE]        run a checked file and its imports");
    println!("  applepie -             run checked source from standard input");
    println!("  applepie check FILE    statically type-check a file");
    println!("  applepie check DIR     check one source or configured project graph");
    println!("  applepie check [--python-version 3.15] [--manifest PATH] FILE|DIR");
    println!("  applepie --dis FILE    print bytecode disassembly and exit");
    println!("  applepie repl         start the checked REPL");
    println!("  applepie               start the checked REPL");
    println!("  applepie -v | --version");
    println!("  applepie -h | --help");
}

/// Run the static type checker over a file or directory. A clean result exits
/// 0; any diagnostic prints as `file:line:col: APxxxx: message` and exits
/// non-zero.
fn parse_check_args(
    args: &[String],
) -> Result<(String, Option<String>, Option<PythonVersion>), String> {
    let mut path = None;
    let mut manifest = None;
    let mut version = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--manifest" => {
                if manifest.is_some() {
                    return Err("--manifest specified more than once".into());
                }
                index += 1;
                manifest = Some(args.get(index).ok_or("--manifest requires a path")?.clone());
            }
            "--python-version" => {
                if version.is_some() {
                    return Err("--python-version specified more than once".into());
                }
                index += 1;
                version = Some(PythonVersion::try_from(
                    args.get(index)
                        .ok_or("--python-version requires 3.15")?
                        .clone(),
                )?);
            }
            value if value.starts_with('-') => {
                return Err(format!("unknown check option '{value}'"))
            }
            value => {
                if path.replace(value.to_string()).is_some() {
                    return Err("check accepts exactly one file or directory".into());
                }
            }
        }
        index += 1;
    }
    Ok((
        path.ok_or("check requires a file or directory")?,
        manifest,
        version,
    ))
}

fn run_check(path: &str, manifest: Option<&str>, version: Option<PythonVersion>) -> ExitCode {
    let result = match manifest {
        Some(manifest) => check_project_with_manifest_and_options(manifest, path, version),
        None => check_project_with_options(path, version),
    };
    let analysis = match result {
        Ok(analysis) => analysis,
        Err(e) => {
            eprintln!("applepie: {e}");
            return ExitCode::FAILURE;
        }
    };
    for file in &analysis.files {
        if file.diagnostics.is_empty() {
            println!("{}: ok", file.path.display());
        }
    }
    for entry in &analysis.diagnostics {
        eprintln!("{}", entry.diagnostic.render(&entry.path.to_string_lossy()));
    }
    println!("profile: Python {}", analysis.python_version);
    use applepie_checker::{Acceptance, AssumptionReason};
    for assumption in analysis.assumptions() {
        let reason = match assumption.reason {
            AssumptionReason::MissingImplementation => "implementation is missing",
            AssumptionReason::InterfaceVerificationDisabled => "interface verification is disabled",
        };
        println!(
            "assumption: {} ({}): {reason}",
            assumption.module,
            assumption.interface_path.display(),
        );
    }
    match analysis.acceptance() {
        Acceptance::Checked => {
            println!("project: checked");
            ExitCode::SUCCESS
        }
        Acceptance::CheckedWithAssumptions => {
            println!("project: checked with interface assumptions");
            ExitCode::SUCCESS
        }
        Acceptance::Rejected => {
            eprintln!("project: rejected");
            ExitCode::FAILURE
        }
    }
}

fn run_checked_file(path: &Path, manifest: Option<&Path>) -> ExitCode {
    let project = match applepie_checker::project::analyze_project_for_execution(path, manifest) {
        Ok(project) => project,
        Err(e) => {
            eprintln!("applepie: {e}");
            return ExitCode::FAILURE;
        }
    };
    let outcome = applepie_cli::run_checked_project(&project);
    print!("{}", outcome.stdout);
    match outcome.error {
        Some(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
        None => ExitCode::SUCCESS,
    }
}

fn run_stdin() -> ExitCode {
    let mut source = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut source) {
        eprintln!("applepie: cannot read standard input: {e}");
        return ExitCode::FAILURE;
    }
    let outcome = run_checked_source_outcome(&source);
    print!("{}", outcome.stdout);
    match outcome.error {
        Some(error) => {
            eprintln!("{}", error.render("<stdin>"));
            ExitCode::FAILURE
        }
        None => ExitCode::SUCCESS,
    }
}

fn run_disassembly(path: &str) -> ExitCode {
    let project =
        match applepie_checker::project::analyze_project_for_execution(Path::new(path), None) {
            Ok(project) => project,
            Err(error) => {
                eprintln!("applepie: {error}");
                return ExitCode::FAILURE;
            }
        };
    match disassemble_checked_project(&project) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn checked_repl() -> ExitCode {
    let mut session = CheckedSession::default();
    let mut buffer = String::new();
    let mut lines = io::stdin().lock().lines();
    loop {
        print!("{}", if buffer.is_empty() { ">>> " } else { "... " });
        let _ = io::stdout().flush();
        let eof = match lines.next() {
            Some(Ok(line)) => {
                let blank = line.trim().is_empty();
                buffer.push_str(&line);
                buffer.push('\n');
                if checked_repl_needs_more(&buffer, blank) {
                    continue;
                }
                false
            }
            Some(Err(error)) => {
                eprintln!("applepie: input error: {error}");
                return ExitCode::FAILURE;
            }
            None => true,
        };
        if !buffer.trim().is_empty() {
            let outcome = session.submit(&buffer);
            print!("{}", outcome.stdout);
            if let Some(error) = outcome.error {
                eprintln!("{}", error.render("<stdin>"));
            }
        }
        buffer.clear();
        if eof {
            return ExitCode::SUCCESS;
        }
    }
}

fn checked_repl_needs_more(source: &str, blank: bool) -> bool {
    let Ok(tokens) = applepie_lexer::lex(source) else {
        return false;
    };
    let mut delimiters = 0i32;
    let mut suite = false;
    let mut last = None;
    for token in &tokens {
        match token.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => delimiters += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => delimiters -= 1,
            TokenKind::Indent(_) => suite = true,
            TokenKind::Newline | TokenKind::Dedent(_) | TokenKind::Eof => continue,
            _ => {}
        }
        last = Some(&token.kind);
    }
    (delimiters > 0
        && tokens
            .first()
            .is_some_and(|token| token.kind == TokenKind::From))
        || (!blank
            && (suite
                || last == Some(&TokenKind::Colon)
                || tokens
                    .first()
                    .is_some_and(|token| token.kind == TokenKind::At)))
}
