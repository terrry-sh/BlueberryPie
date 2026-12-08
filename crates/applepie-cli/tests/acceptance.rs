use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn run_command_checks_before_interpreting() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("applepie-checked-run-{nonce}.py"));
    fs::write(
        &path,
        "def double(x: int) -> int:\n    return x + x\nprint(double(4))\n",
    )
    .unwrap();
    let run = |explicit: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_applepie"));
        if explicit {
            command.arg("run");
        }
        command.arg(&path).output().unwrap()
    };
    let valid = run(true);
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    assert_eq!(String::from_utf8(valid.stdout).unwrap(), "8\n");

    fs::write(&path, "value: int = \"wrong\"\nprint(\"must not run\")\n").unwrap();
    let rejected = run(false);
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("AP2010"));

    let values = vec!["1"; 256].join(", ");
    fs::write(
        &path,
        format!("print('must not run')\ndef unused() -> list[int]:\n    return [{values}]\n"),
    )
    .unwrap();
    let unsupported = run(true);
    assert!(!unsupported.status.success());
    assert!(unsupported.stdout.is_empty());
    assert!(String::from_utf8_lossy(&unsupported.stderr)
        .contains("unsupported interpreter capability: container, call, or unpack arity over 255"));
    fs::remove_file(path).unwrap();
}

#[test]
fn check_reports_conditional_checked_and_rejected_projects() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("applepie-cli-acceptance-{nonce}"));
    fs::create_dir_all(&dir).unwrap();
    let entry = dir.join("main.py");
    fs::write(&entry, "from api import fetch\nvalue: int = fetch()\n").unwrap();
    fs::write(dir.join("api.pyi"), "def fetch() -> int:\n    ...\n").unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_applepie"))
            .arg("check")
            .arg(&entry)
            .output()
            .unwrap()
    };
    let conditional = run();
    assert!(conditional.status.success());
    let stdout = String::from_utf8(conditional.stdout).unwrap();
    assert!(stdout.contains("assumption: api ("), "{stdout}");
    assert!(stdout.contains("implementation is missing"));
    assert!(stdout.contains("project: checked with interface assumptions"));

    fs::write(dir.join("api.py"), "def fetch() -> int:\n    return 1\n").unwrap();
    let checked = run();
    assert!(checked.status.success());
    let stdout = String::from_utf8(checked.stdout).unwrap();
    assert!(stdout.contains("project: checked\n"));
    assert!(!stdout.contains("assumption:"));

    fs::write(
        dir.join("api.py"),
        "def fetch() -> str:\n    return \"bad\"\n",
    )
    .unwrap();
    let rejected = run();
    assert!(!rejected.status.success());
    let stderr = String::from_utf8(rejected.stderr).unwrap();
    assert!(stderr.contains("AP2010"), "{stderr}");
    assert!(stderr.contains("project: rejected"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn check_3_15_profile_and_required_implementations_reach_cli() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("applepie-cli-profile-{nonce}"));
    let package = dir.join("src/orchard");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("__init__.py"), "").unwrap();
    fs::write(package.join("api.pyi"), "value: int\n").unwrap();
    fs::write(
        dir.join("applepie.toml"),
        "[project]\nname = \"orchard\"\nsource-root = \"src\"\npython-version = \"3.15\"\nrequire-implementations = true\n",
    )
    .unwrap();
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_applepie"))
            .arg("check")
            .args(extra)
            .arg(&dir)
            .output()
            .unwrap()
    };
    let declared = run(&[]);
    assert!(!declared.status.success());
    let stdout = String::from_utf8(declared.stdout).unwrap();
    assert!(stdout.contains("profile: Python 3.15"), "{stdout}");
    assert!(stdout.contains("implementation is missing"), "{stdout}");

    let overridden = Command::new(env!("CARGO_BIN_EXE_applepie"))
        .args(["check", "--python-version", "3.15", "--manifest"])
        .arg(dir.join("applepie.toml"))
        .arg(&dir)
        .output()
        .unwrap();
    assert!(!overridden.status.success());
    let stdout = String::from_utf8(overridden.stdout).unwrap();
    assert!(stdout.contains("profile: Python 3.15"), "{stdout}");

    let invalid = run(&["--python-version", "3.14"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8(invalid.stderr)
        .unwrap()
        .contains("unsupported Python version"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn m40_soundness_regressions_and_controls_reach_cli() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("applepie-cli-m40-{nonce}"));
    fs::create_dir_all(&dir).unwrap();
    let entry = dir.join("main.py");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_applepie"))
            .arg("check")
            .arg(&entry)
            .output()
            .unwrap()
    };

    fs::write(
        &entry,
        concat!(
            "from typing import TypeIs\n",
            "def is_int(value: int | str) -> TypeIs[int]:\n",
            "    return True\n",
            "def use(value: int | str) -> int:\n",
            "    if is_int(value):\n",
            "        return value + 1\n",
            "    return 0\n",
        ),
    )
    .unwrap();
    let predicate = run();
    assert!(!predicate.status.success());
    let stderr = String::from_utf8(predicate.stderr).unwrap();
    assert!(stderr.contains("AP1014"), "{stderr}");
    assert!(stderr.contains("AP2050"), "{stderr}");

    fs::write(
        &entry,
        concat!(
            "class Box:\n",
            "    value: int | None\n",
            "    def __init__(self, value: int | None) -> None:\n",
            "        self.value = value\n",
            "def clear(box: Box) -> None:\n",
            "    box.value = None\n",
            "def use(box: Box) -> int:\n",
            "    alias = box\n",
            "    if box.value != None:\n",
            "        clear(alias)\n",
            "        return box.value + 1\n",
            "    return 0\n",
        ),
    )
    .unwrap();
    let alias = run();
    assert!(!alias.status.success());
    let stderr = String::from_utf8(alias.stderr).unwrap();
    assert!(stderr.contains("AP2050"), "{stderr}");

    fs::write(
        &entry,
        concat!(
            "from typing import TypeIs\n",
            "def is_int(value: int | str) -> TypeIs[int]:\n",
            "    return isinstance(value, int)\n",
            "class Box:\n",
            "    value: int | None\n",
            "def clear(box: Box) -> None:\n",
            "    box.value = None\n",
            "def use(box: Box, value: int | str) -> int:\n",
            "    snapshot: int | None = box.value\n",
            "    if snapshot != None:\n",
            "        clear(box)\n",
            "        return snapshot\n",
            "    if is_int(value):\n",
            "        return value + 1\n",
            "    return 0\n",
        ),
    )
    .unwrap();
    let controls = run();
    assert!(controls.status.success(), "{controls:?}");
    let stdout = String::from_utf8(controls.stdout).unwrap();
    assert!(stdout.contains("project: checked"), "{stdout}");
    fs::remove_dir_all(dir).unwrap();
}
