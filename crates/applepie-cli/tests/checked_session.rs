use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn checked_repl_keeps_bindings_and_does_not_replay_commands() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_applepie"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            concat!(
                "value: int = 3\n",
                "print('once')\n",
                "def total(extra: int) -> int:\n",
                "    return value + extra\n",
                "\n",
                "print(total(4))\n",
                "value = 'invalid'\n",
                "if True:\n",
                "    print(total(5))\n",
                "\n",
            )
            .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)
        .unwrap()
        .replace(">>> ", "")
        .replace("... ", "");
    assert_eq!(stdout, "once\n7\n8\n");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert!(stderr.contains("AP2011"), "{stderr}");
}

#[test]
fn stdin_uses_checked_admission() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_applepie"))
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"print('must not run')\nvalue: int = 'invalid'\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("AP2010"));
}
