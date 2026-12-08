use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use applepie_checker::project::analyze_snapshot_for_execution;
use applepie_checker::{
    capture_configured_project, load_project_config, AnalysisLimits, AnalysisOutcome,
    CancellationToken,
};
use applepie_cli::run_checked_project;

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "applepie-execution-{}-{nonce}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn run(&self, entry: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_applepie"))
            .current_dir(&self.0)
            .args(["run", entry])
            .output()
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn project_imports_run_once_in_source_order_and_keep_defining_globals() {
    let project = Project::new();
    project.write(
        "main.py",
        concat!(
            "value: int = 100\n",
            "print('entry')\n",
            "import orchard.tools as tools\n",
            "from orchard.tools import advance, value as initial\n",
            "import orchard.tools\n",
            "print(advance())\n",
            "print(orchard.tools.value, tools.value, initial, value)\n",
        ),
    );
    project.write("orchard/__init__.py", "print('package')\nvalue: int = 4\n");
    project.write(
        "orchard/tools.py",
        concat!(
            "from . import value as seed\n",
            "print('tools')\n",
            "value: int = seed\n",
            "def advance() -> int:\n",
            "    global value\n",
            "    value += 1\n",
            "    return value\n",
        ),
    );
    let output = project.run("main.py");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "entry\npackage\ntools\n5\n5 5 4 100\n"
    );
}

#[test]
fn dependencies_are_checked_against_stubs_before_the_entry_runs() {
    let project = Project::new();
    project.write(
        "main.py",
        "print('entry')\nfrom api import get_value\nprint(get_value())\n",
    );
    project.write("api.pyi", "def get_value() -> int:\n    ...\n");
    let missing = project.run("main.py");
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("missingImplementation"));

    project.write("api.py", "def get_value() -> str:\n    return 'wrong'\n");
    let mismatch = project.run("main.py");
    assert!(!mismatch.status.success());
    assert!(mismatch.stdout.is_empty());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("api.py:1:"));

    project.write(
        "api.py",
        "print('dependency')\ndef get_value() -> int:\n    raise ValueError('broken')\n",
    );
    project.write(
        "main.py",
        concat!(
            "print('entry')\n",
            "from api import get_value\n",
            "try:\n",
            "    print(get_value())\n",
            "finally:\n",
            "    print('cleanup')\n",
        ),
    );
    let failure = project.run("main.py");
    assert!(!failure.status.success());
    let stderr = String::from_utf8_lossy(&failure.stderr);
    assert_eq!(
        String::from_utf8_lossy(&failure.stdout),
        "entry\ndependency\ncleanup\n",
        "{stderr}"
    );
    assert!(
        stderr.contains("api.py:3:") && stderr.contains("ValueError"),
        "{stderr}"
    );
}

#[test]
fn cyclic_imports_expose_only_names_already_initialized() {
    let project = Project::new();
    project.write("main.py", "from left import answer\nprint(answer())\n");
    project.write(
        "left.py",
        concat!(
            "print('left start')\n",
            "from right import number\n",
            "def answer() -> int:\n",
            "    return number() + 1\n",
            "print('left done')\n",
        ),
    );
    project.write(
        "right.py",
        concat!(
            "import left\n",
            "print('right')\n",
            "def number() -> int:\n",
            "    return 41\n",
        ),
    );
    let output = project.run("main.py");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "left start\nright\nleft done\n42\n"
    );

    project.write(
        "right.py",
        concat!(
            "from left import answer\n",
            "def number() -> int:\n",
            "    return 41\n",
        ),
    );
    let output = project.run("main.py");
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "left start\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("right.py:1:") && stderr.contains("ImportError"),
        "{stderr}"
    );
}

#[test]
fn type_only_imports_initialize_the_defining_module() {
    let project = Project::new();
    project.write(
        "main.py",
        concat!(
            "from model import Count, Counts\n",
            "number: Count = 2\n",
            "numbers: Counts = [number]\n",
            "print(numbers)\n",
        ),
    );
    project.write(
        "model.py",
        "print('model')\ntype Count = int\nCounts = list[int]\n",
    );
    let output = project.run("main.py");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "model\n[2]\n");
}

#[test]
fn imported_generic_constructor_uses_the_expected_class_arguments() {
    let project = Project::new();
    project.write(
        "model.py",
        concat!(
            "class Box[T]:\n",
            "    value: T\n",
            "    def __init__(self, value: T) -> None:\n",
            "        self.value = value\n",
        ),
    );
    project.write(
        "main.py",
        concat!(
            "from model import Box as Imported\n",
            "box: Imported[int | None] = Imported(None)\n",
            "print(box.value)\n",
        ),
    );
    let output = project.run("main.py");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "None\n");
}

#[test]
fn a_dataclass_can_extend_an_imported_class_and_use_its_factory() {
    let project = Project::new();
    project.write(
        "model.py",
        concat!(
            "from dataclasses import dataclass, field\n",
            "def create() -> list[int]:\n",
            "    return [42]\n",
            "@dataclass\n",
            "class Base:\n",
            "    values: list[int] = field(default_factory=create, kw_only=True)\n",
        ),
    );
    project.write(
        "main.py",
        concat!(
            "from dataclasses import dataclass\n",
            "from model import Base as Imported\n",
            "@dataclass\n",
            "class Child(Imported):\n",
            "    label: str\n",
            "print(Child('example'))\n",
        ),
    );
    let output = project.run("main.py");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Child(values=[42], label='example')\n"
    );
}

#[test]
fn configured_execution_uses_the_frozen_project_after_sources_change() {
    let project = Project::new();
    project.write(
        "applepie.toml",
        "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
    );
    project.write("src/orchard/__init__.py", "");
    project.write(
        "src/orchard/main.py",
        "from orchard.api import value\nprint(value)\n",
    );
    project.write("src/orchard/api.py", "value: int = 42\n");
    let config = load_project_config(project.0.join("applepie.toml")).unwrap();
    let entry = project.0.join("src/orchard/main.py");
    let limits = AnalysisLimits::default();
    let cancellation = CancellationToken::new();
    let outcome = capture_configured_project(
        &config,
        Some(&entry),
        &BTreeMap::new(),
        None,
        &limits,
        &cancellation,
    );
    let AnalysisOutcome::Complete(snapshot) = outcome else {
        panic!("{outcome:?}")
    };
    project.write("src/orchard/api.py", "value: str = 'changed'\n");
    fs::remove_file(&entry).unwrap();
    let checked = analyze_snapshot_for_execution(&snapshot, &limits, &cancellation).unwrap();
    let result = run_checked_project(&checked);
    assert!(result.error.is_none(), "{:?}", result.error);
    assert_eq!(result.stdout, "42\n");
}
