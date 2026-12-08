use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use applepie_checker::project::analyze_snapshot_for_execution;
use applepie_checker::{
    capture_configured_project, load_project_config, AnalysisLimits, AnalysisOutcome,
    CancellationToken,
};

struct TempProject(PathBuf);

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn check_snapshot() -> Result<bool, String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "applepie-functional-project-{}-{nonce}-{serial}",
        std::process::id(),
    ));
    fs::create_dir(&root).map_err(|error| error.to_string())?;
    let project = TempProject(root);
    let package = project.0.join("src/orchard");
    fs::create_dir_all(&package).map_err(|error| error.to_string())?;
    let manifest = project.0.join("applepie.toml");
    let entry = package.join("main.py");
    let library = package.join("values.py");
    for (path, source) in [
        (
            &manifest,
            "[project]\nname = \"orchard\"\nsource-root = \"src\"\n",
        ),
        (
            &entry,
            concat!(
                "print('entry')\n",
                "import orchard.values as values\n",
                "from orchard.values import step\n",
                "print(step(), values.counter, step())\n",
            ),
        ),
        (
            &library,
            concat!(
                "print('library')\n",
                "counter: int = 40\n",
                "def step() -> int:\n",
                "    global counter\n",
                "    counter += 1\n",
                "    return counter\n",
            ),
        ),
        (&package.join("__init__.py"), "print('package')\n"),
    ] {
        fs::write(path, source).map_err(|error| error.to_string())?;
    }
    let config = load_project_config(&manifest).map_err(|error| error.to_string())?;
    let limits = AnalysisLimits::default();
    let cancellation = CancellationToken::new();
    let capture = capture_configured_project(
        &config,
        Some(&entry),
        &BTreeMap::new(),
        None,
        &limits,
        &cancellation,
    );
    let AnalysisOutcome::Complete(snapshot) = capture else {
        return Err(format!("functional project capture: {capture:?}"));
    };
    fs::remove_file(library).map_err(|error| error.to_string())?;
    let checked = analyze_snapshot_for_execution(&snapshot, &limits, &cancellation)
        .map_err(|error| error.to_string())?;
    let outcome = applepie_cli::run_checked_project(&checked);
    Ok(outcome.error.is_none() && outcome.stdout == "entry\npackage\nlibrary\n41 41 42\n")
}
