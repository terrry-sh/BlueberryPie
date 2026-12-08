//! End-to-end LSP evidence over the checked M43 reference projects.

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use applepie_lsp::jsonrpc::{read_message, Id, Message, Notification, Request};
use applepie_lsp::server::{Server, ServerAction};
use serde_json::{json, Value};

struct ReferenceProject {
    consumer_source: String,
    dependency_source: String,
    consumer_uri: String,
    dependency_uri: String,
}

fn reference_project() -> ReferenceProject {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let consumer = root.join("examples/strict/transform_client/src/transform_client/demo.py");
    let dependency = root.join("examples/strict/transforms/src/transforms/operations.py");
    ReferenceProject {
        consumer_source: fs::read_to_string(&consumer).unwrap(),
        dependency_source: fs::read_to_string(&dependency).unwrap(),
        consumer_uri: format!("file://{}", consumer.display()),
        dependency_uri: format!("file://{}", dependency.display()),
    }
}

fn open(uri: &str, text: &str) -> Message {
    Message::Notification(Notification {
        method: "textDocument/didOpen".into(),
        params: json!({
            "textDocument": {"uri": uri, "version": 1, "text": text}
        }),
    })
}

fn change(uri: &str, version: i64, text: &str) -> Message {
    Message::Notification(Notification {
        method: "textDocument/didChange".into(),
        params: json!({
            "textDocument": {"uri": uri, "version": version},
            "contentChanges": [{"text": text}],
        }),
    })
}

fn hover(uri: &str) -> Message {
    Message::Request(Request {
        id: Id::Number(91),
        method: "textDocument/hover".into(),
        params: json!({
            "textDocument": {"uri": uri},
            "position": {"line": 8, "character": 21},
        }),
    })
}

fn publication<'a>(messages: &'a [Message], uri: &str) -> &'a Value {
    messages
        .iter()
        .find_map(|message| match message {
            Message::Notification(notification)
                if notification.params["uri"].as_str() == Some(uri) =>
            {
                Some(&notification.params)
            }
            _ => None,
        })
        .expect("publication for open reference document")
}

fn sent(actions: Vec<ServerAction>) -> Vec<Message> {
    actions
        .into_iter()
        .filter_map(|action| match action {
            ServerAction::Send(message) => Some(message),
            _ => None,
        })
        .collect()
}

fn framed(message: &Message) -> String {
    let body = serde_json::to_string(message).unwrap();
    format!("Content-Length: {}\r\n\r\n{body}", body.len())
}

#[test]
fn reference_transform_dependency_edit_matches_embedded_and_framed_hosts() {
    let project = reference_project();
    let bad_dependency = project
        .dependency_source
        .replacen(") -> list[U]:", ") -> list[str]:", 1);
    assert_ne!(bad_dependency, project.dependency_source);
    let messages = vec![
        open(&project.consumer_uri, &project.consumer_source),
        open(&project.dependency_uri, &project.dependency_source),
        change(&project.dependency_uri, 2, &bad_dependency),
        change(&project.dependency_uri, 3, &project.dependency_source),
        hover(&project.consumer_uri),
    ];

    let mut server = Server::new();
    let mut embedded = Vec::new();
    for message in &messages {
        embedded.extend(server.handle_message(message.clone()).outgoing);
    }

    let broken = embedded
        .iter()
        .filter_map(|message| match message {
            Message::Notification(notification)
                if notification.params["uri"].as_str() == Some(&project.consumer_uri)
                    && notification.params["diagnostics"]
                        .as_array()
                        .is_some_and(|diagnostics| !diagnostics.is_empty()) =>
            {
                Some(&notification.params)
            }
            _ => None,
        })
        .next()
        .expect("bad dependency must reject the consumer");
    assert_eq!(broken["diagnostics"][0]["code"], "AP2020");
    let Message::Response(hover) = embedded.last().unwrap() else {
        panic!("latest reference response must be hover")
    };
    assert_eq!(
        hover.result.as_ref().unwrap()["contents"]["value"],
        "```python\nlist[int]\n```"
    );

    let wire = messages.iter().map(framed).collect::<String>();
    let mut output = Vec::new();
    Server::new()
        .run(&mut Cursor::new(wire), &mut output)
        .unwrap();
    let mut cursor = Cursor::new(output);
    let mut from_framed_host = Vec::new();
    while let Some(body) = read_message(&mut cursor).unwrap() {
        from_framed_host.push(serde_json::from_str::<Message>(&body).unwrap());
    }
    assert_eq!(embedded, from_framed_host);
}

#[test]
fn reference_transform_reordered_completions_cancel_stale_dependency_results() {
    let project = reference_project();
    let bad_dependency = project
        .dependency_source
        .replacen(") -> list[U]:", ") -> list[str]:", 1);
    let mut server = Server::new();
    server.handle_message(open(&project.consumer_uri, &project.consumer_source));
    server.handle_message(open(&project.dependency_uri, &project.dependency_source));

    let stale_good = server.begin_analysis(&project.consumer_uri).unwrap();
    let stale_good_token = stale_good.cancellation_token();
    let actions = server.receive(change(&project.dependency_uri, 2, &bad_dependency));
    assert!(stale_good_token.is_cancelled());
    let mut jobs = actions
        .into_iter()
        .filter_map(|action| match action {
            ServerAction::Analyse(job) => Some(job),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(jobs.len(), 2);
    let consumer_index = jobs
        .iter()
        .position(|job| job.uri() == project.consumer_uri)
        .unwrap();
    let consumer_bad = jobs.remove(consumer_index);
    let dependency_bad = jobs.pop().unwrap();

    // Deliberately deliver the dependency completion before the consumer and
    // the superseded good completion after both current jobs.
    server.complete(dependency_bad.execute());
    let broken = sent(server.complete(consumer_bad.execute()));
    assert_eq!(
        publication(&broken, &project.consumer_uri)["diagnostics"][0]["code"],
        "AP2020"
    );
    assert!(server.complete(stale_good.execute()).is_empty());

    let stale_bad = server.begin_analysis(&project.consumer_uri).unwrap();
    let stale_bad_token = stale_bad.cancellation_token();
    let actions = server.receive(change(
        &project.dependency_uri,
        3,
        &project.dependency_source,
    ));
    assert!(stale_bad_token.is_cancelled());
    let mut jobs = actions
        .into_iter()
        .filter_map(|action| match action {
            ServerAction::Analyse(job) => Some(job),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(jobs.len(), 2);
    let consumer_index = jobs
        .iter()
        .position(|job| job.uri() == project.consumer_uri)
        .unwrap();
    let consumer_repaired = jobs.remove(consumer_index);
    let dependency_repaired = jobs.pop().unwrap();

    // Reverse the delivery order for the repaired snapshot. Both orders must
    // converge on the latest generation, and the stale bad result is ignored.
    let repaired = sent(server.complete(consumer_repaired.execute()));
    assert_eq!(
        publication(&repaired, &project.consumer_uri)["diagnostics"],
        json!([])
    );
    server.complete(dependency_repaired.execute());
    assert!(server.complete(stale_bad.execute()).is_empty());

    let hover = sent(server.receive(hover(&project.consumer_uri)));
    let [Message::Response(response)] = hover.as_slice() else {
        panic!("latest repaired snapshot must answer hover exactly once")
    };
    assert_eq!(
        response.result.as_ref().unwrap()["contents"]["value"],
        "```python\nlist[int]\n```"
    );
}
