//! Exercise the public API as an app host, without a language-server process.

use std::io::{self, Cursor, Write};

use applepie_lsp::jsonrpc::{read_message, Message};
use applepie_lsp::server::{MessageResult, Server};
use serde_json::{json, Value};

fn one(mut result: MessageResult) -> Message {
    assert_eq!(result.outgoing.len(), 1);
    result.outgoing.pop().unwrap()
}

#[test]
fn embedded_session_matches_framed_transport() {
    let messages = [
        json!({"id": 1, "method": "initialize", "params": {}}),
        json!({"method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": "file:///embedded.py", "text": "x: int = \"bad\"\n"}
        }}),
        json!({"method": "textDocument/didChange", "params": {
            "textDocument": {"uri": "file:///embedded.py"},
            "contentChanges": [{"text": "x: int = 1\nx\n"}]
        }}),
        json!({"id": 2, "method": "textDocument/hover", "params": {
            "textDocument": {"uri": "file:///embedded.py"},
            "position": {"line": 1, "character": 0}
        }}),
        json!({"method": "textDocument/didClose", "params": {
            "textDocument": {"uri": "file:///embedded.py"}
        }}),
        json!({"id": 3, "method": "shutdown"}),
        json!({"method": "exit"}),
    ];
    let mut server = Server::new();
    let mut embedded = Vec::new();
    let mut wire = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let body = message.to_string();
        write!(wire, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        let result = server.handle_message(serde_json::from_value(message.clone()).unwrap());
        assert_eq!(result.should_exit, index == messages.len() - 1);
        for outgoing in result.outgoing {
            embedded.push(serde_json::to_value(outgoing).unwrap());
        }
    }
    assert_eq!(embedded.len(), 6);
    assert_eq!(embedded[0]["result"]["capabilities"]["hoverProvider"], true);
    assert_eq!(embedded[1]["params"]["diagnostics"][0]["code"], "AP2010");
    assert_eq!(
        embedded[1]["params"]["applepieAnalysis"]["acceptance"],
        "rejected"
    );
    assert_eq!(embedded[2]["params"]["diagnostics"], json!([]));
    assert_eq!(
        embedded[2]["params"]["applepieAnalysis"],
        json!({
            "scope": "document", "acceptance": "checked", "assumptions": [],
            "pythonVersion": "3.15",
        })
    );
    assert_eq!(
        embedded[3]["result"]["contents"]["value"],
        "```python\nint\n```"
    );
    assert_eq!(embedded[4]["params"]["diagnostics"], json!([]));

    let mut output = Vec::new();
    Server::new()
        .run(&mut Cursor::new(wire), &mut output)
        .unwrap();
    let mut reader = Cursor::new(output);
    let mut framed = Vec::new();
    while let Some(body) = read_message(&mut reader).unwrap() {
        framed.push(serde_json::from_str::<Value>(&body).unwrap());
    }
    assert_eq!(embedded, framed);
}

#[test]
fn slice_and_comprehension_types_reach_embedded_hover() {
    let uri = "file:///slice-comprehension.py";
    let source = "values: list[int] = [1, 2]\npart: list[int] = values[1:]\nout: list[int] = [x + 1 for x in values]\n";
    let mut server = Server::new();
    let open = json!({"method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": uri, "text": source}
    }});
    let published = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(open).unwrap())
    ))
    .unwrap();
    assert_eq!(published["params"]["diagnostics"], json!([]));
    for (line, character) in [(1, 24), (2, 17)] {
        let hover = json!({"id": line + 1, "method": "textDocument/hover", "params": {
            "textDocument": {"uri": uri}, "position": {"line": line, "character": character}
        }});
        let response = serde_json::to_value(one(
            server.handle_message(serde_json::from_value(hover).unwrap())
        ))
        .unwrap();
        assert_eq!(
            response["result"]["contents"]["value"],
            "```python\nlist[int]\n```"
        );
    }

    let change = json!({"method": "textDocument/didChange", "params": {
        "textDocument": {"uri": uri},
        "contentChanges": [{"text": "pair: tuple[int, str] = (1, \"a\")\nbound: int = 1\nprint(pair[bound:])\n"}]
    }});
    let published = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(change).unwrap())
    ))
    .unwrap();
    assert_eq!(published["params"]["diagnostics"][0]["code"], "AP2060");
}

#[test]
fn initialization_profile_reaches_standalone_analysis_and_rejects_invalid_versions() {
    let mut server = Server::new();
    let initialize = json!({
        "id": 1,
        "method": "initialize",
        "params": {"initializationOptions": {"pythonVersion": "3.15"}}
    });
    let response = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(initialize).unwrap())
    ))
    .unwrap();
    assert!(response["error"].is_null());
    let open = json!({"method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": "file:///profile.py", "text": "value: int = 1\n"}
    }});
    let published = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(open).unwrap())
    ))
    .unwrap();
    assert_eq!(
        published["params"]["applepieAnalysis"]["pythonVersion"],
        "3.15"
    );

    let invalid = json!({
        "id": 2,
        "method": "initialize",
        "params": {"initializationOptions": {"pythonVersion": "3.14"}}
    });
    let response = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(invalid).unwrap())
    ))
    .unwrap();
    assert_eq!(response["error"]["code"], -32602);
}

#[test]
fn m40_soundness_regressions_and_controls_reach_embedded_lsp() {
    let uri = "file:///m40-soundness.py";
    let mut server = Server::new();
    let publish = |server: &mut Server, method: &str, text: &str| {
        let message = if method == "textDocument/didOpen" {
            json!({"method": method, "params": {
                "textDocument": {"uri": uri, "text": text}
            }})
        } else {
            json!({"method": method, "params": {
                "textDocument": {"uri": uri}, "contentChanges": [{"text": text}]
            }})
        };
        serde_json::to_value(one(
            server.handle_message(serde_json::from_value(message).unwrap())
        ))
        .unwrap()
    };

    let predicate = publish(
        &mut server,
        "textDocument/didOpen",
        concat!(
            "from typing import TypeIs\n",
            "def is_int(value: int | str) -> TypeIs[int]:\n",
            "    return True\n",
            "def use(value: int | str) -> int:\n",
            "    if is_int(value):\n",
            "        return value + 1\n",
            "    return 0\n",
        ),
    );
    let predicate_codes = predicate["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["code"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(predicate_codes, ["AP1014", "AP2050"]);
    assert_eq!(
        predicate["params"]["applepieAnalysis"]["acceptance"],
        "rejected"
    );

    let alias = publish(
        &mut server,
        "textDocument/didChange",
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
    );
    assert_eq!(alias["params"]["diagnostics"][0]["code"], "AP2050");
    assert_eq!(alias["params"]["diagnostics"].as_array().unwrap().len(), 1);

    let controls = publish(
        &mut server,
        "textDocument/didChange",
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
    );
    assert_eq!(controls["params"]["diagnostics"], json!([]));
    assert_eq!(
        controls["params"]["applepieAnalysis"]["acceptance"],
        "checked"
    );
}

struct BrokenWriter;

impl Write for BrokenWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn response_write_failure_is_returned_to_host() {
    let message: Message =
        serde_json::from_value(json!({"id": 1, "method": "initialize"})).unwrap();
    let body = serde_json::to_string(&message).unwrap();
    let wire = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
    let error = Server::new()
        .run(&mut Cursor::new(wire), &mut BrokenWriter)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
}

#[test]
fn malformed_json_is_returned_to_host() {
    let error = Server::new()
        .run(
            &mut Cursor::new(b"Content-Length: 1\r\n\r\n{"),
            &mut Vec::new(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn project_acceptance_metadata_matches_checker_and_framed_transport() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("applepie-embedded-acceptance-{nonce}"));
    let package = base.join("src/app");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("__init__.py"), "").unwrap();
    fs::write(
        base.join("applepie.toml"),
        "[project]\nname = \"app\"\nsource-root = \"src\"\n",
    )
    .unwrap();
    fs::write(package.join("api.pyi"), "def fetch() -> int:\n    ...\n").unwrap();
    let entry = package.join("main.py");
    let source = "from app.api import fetch\nvalue: int = fetch()\n";
    fs::write(&entry, source).unwrap();
    let uri = format!("file://{}", entry.display());
    let open = json!({"method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": uri, "text": source}
    }});
    let mut server = Server::new();
    let embedded = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(open.clone()).unwrap())
    ))
    .unwrap();
    let config = applepie_checker::load_project_config(base.join("applepie.toml")).unwrap();
    let analysis = applepie_checker::analyze_configured_project(&config, Some(&entry)).unwrap();
    let metadata = &embedded["params"]["applepieAnalysis"];
    assert_eq!(metadata["acceptance"], analysis.acceptance().as_str());
    assert_eq!(metadata["scope"], "project");
    assert_eq!(
        metadata["assumptions"],
        json!([{
            "module": "app.api",
            "interfacePath": analysis.assumptions().next().unwrap().interface_path,
            "reason": "missingImplementation",
        }])
    );
    assert_eq!(embedded["params"]["diagnostics"], json!([]));
    let body = open.to_string();
    let wire = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
    let mut output = Vec::new();
    Server::new()
        .run(&mut Cursor::new(wire), &mut output)
        .unwrap();
    let framed = read_message(&mut Cursor::new(output)).unwrap().unwrap();
    assert_eq!(embedded, serde_json::from_str::<Value>(&framed).unwrap());

    let save = json!({"method": "textDocument/didSave", "params": {"textDocument": {"uri": uri}}});
    // A dependency error rejects the project even with no errors in main.py.
    fs::write(
        package.join("api.py"),
        "def fetch() -> str:\n    return \"bad\"\n",
    )
    .unwrap();
    let rejected = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(save.clone()).unwrap())
    ))
    .unwrap();
    assert_eq!(
        rejected["params"]["applepieAnalysis"]["acceptance"],
        "rejected"
    );
    assert_eq!(rejected["params"]["diagnostics"], json!([]));
    fs::write(
        package.join("api.py"),
        "def fetch() -> int:\n    return 1\n",
    )
    .unwrap();
    let checked = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(save.clone()).unwrap())
    ))
    .unwrap();
    assert_eq!(
        checked["params"]["applepieAnalysis"]["acceptance"],
        "checked"
    );
    assert_eq!(
        checked["params"]["applepieAnalysis"]["assumptions"],
        json!([])
    );

    // A broken configured project must not fall back to a standalone success.
    fs::write(base.join("applepie.toml"), "invalid manifest").unwrap();
    let change = json!({"method": "textDocument/didChange", "params": {
        "textDocument": {"uri": uri}, "contentChanges": [{"text": "value: int = 1\n"}]
    }});
    let failed = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(change).unwrap())
    ))
    .unwrap();
    assert!(failed["params"]["applepieAnalysis"]["acceptance"].is_null());
    assert!(failed["params"]["applepieAnalysis"]["error"]
        .as_str()
        .unwrap()
        .contains("invalid manifest"));
    assert_eq!(
        failed["params"]["diagnostics"][0]["code"],
        "projectAnalysisFailed"
    );
    let hover = json!({"id": 7, "method": "textDocument/hover", "params": {
        "textDocument": {"uri": uri}, "position": {"line": 0, "character": 0}
    }});
    let no_hover = serde_json::to_value(one(
        server.handle_message(serde_json::from_value(hover).unwrap())
    ))
    .unwrap();
    assert!(no_hover["result"].is_null());
    fs::remove_dir_all(base).unwrap();
}
