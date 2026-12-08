//! The `applepie-lsp` binary: wire the portable server actions to stdio, a
//! dedicated reader, and one bounded/coalescing analysis worker.
//!
//! Editors launch the language server with `stdin`/`stdout` connected to the
//! process; all LSP traffic travels as Content-Length-framed JSON-RPC.
//!
//! ```text
//! applepie-lsp < in.jsonrpc > out.jsonrpc
//! ```

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;
use std::sync::mpsc::{self, SyncSender};

use applepie_lsp::jsonrpc::{read_message, write_message, Message, Notification};
use applepie_lsp::server::{AnalysisCompletion, AnalysisJob, JobId, Server, ServerAction};

const MAX_QUEUED_ANALYSIS_JOBS: usize = 256;
const MAX_QUEUED_INPUT_MESSAGES: usize = 64;

enum HostEvent {
    Incoming(io::Result<Option<Message>>),
    Completed(Box<AnalysisCompletion>),
}

fn main() -> ExitCode {
    let stdin = io::stdin();
    let stdout = io::stdout();

    let mut server = Server::new();
    match run_desktop(&mut server, io::BufReader::new(stdin), &mut stdout.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("applepie-lsp: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_desktop<R: BufRead + Send, W: Write>(
    server: &mut Server,
    mut reader: R,
    writer: &mut W,
) -> io::Result<()> {
    std::thread::scope(|scope| {
        let (event_sender, events) = mpsc::sync_channel(MAX_QUEUED_INPUT_MESSAGES);
        let (job_sender, jobs) = mpsc::sync_channel::<AnalysisJob>(1);

        let reader_events = event_sender.clone();
        scope.spawn(move || read_events(&mut reader, reader_events));
        let worker_events = event_sender.clone();
        scope.spawn(move || {
            while let Ok(job) = jobs.recv() {
                if worker_events
                    .send(HostEvent::Completed(Box::new(job.execute())))
                    .is_err()
                {
                    return;
                }
            }
        });
        drop(event_sender);

        let mut queued = VecDeque::new();
        let mut worker_busy = false;
        let result = loop {
            let event = match events.recv() {
                Ok(event) => event,
                Err(_) => break Ok(()),
            };
            let actions = match event {
                HostEvent::Incoming(Ok(Some(message))) => server.receive(message),
                HostEvent::Incoming(Ok(None)) => server.stop(),
                HostEvent::Incoming(Err(error)) => {
                    let stop = server.stop();
                    let _ = drive_actions(
                        server,
                        writer,
                        &job_sender,
                        &mut queued,
                        &mut worker_busy,
                        stop,
                    );
                    break Err(error);
                }
                HostEvent::Completed(completion) => {
                    worker_busy = false;
                    server.complete(*completion)
                }
            };
            match drive_actions(
                server,
                writer,
                &job_sender,
                &mut queued,
                &mut worker_busy,
                actions,
            ) {
                Ok(true) => break Ok(()),
                Ok(false) => {}
                Err(error) => break Err(error),
            }
        };
        drop(job_sender);
        result
    })
}

fn read_events<R: BufRead>(reader: &mut R, sender: SyncSender<HostEvent>) {
    loop {
        let event = match read_message(reader) {
            Ok(Some(body)) => match serde_json::from_str::<Message>(&body) {
                Ok(message) => {
                    let should_stop = matches!(
                        &message,
                        Message::Notification(Notification { method, .. }) if method == "exit"
                    );
                    if sender.send(HostEvent::Incoming(Ok(Some(message)))).is_err() || should_stop {
                        return;
                    }
                    continue;
                }
                Err(error) => Err(io::Error::new(io::ErrorKind::InvalidData, error)),
            },
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        let _ = sender.send(HostEvent::Incoming(event));
        return;
    }
}

fn drive_actions<W: Write>(
    server: &mut Server,
    writer: &mut W,
    job_sender: &SyncSender<AnalysisJob>,
    queued: &mut VecDeque<AnalysisJob>,
    worker_busy: &mut bool,
    actions: Vec<ServerAction>,
) -> io::Result<bool> {
    let mut actions = VecDeque::from(actions);
    let mut should_stop = false;
    while let Some(action) = actions.pop_front() {
        match action {
            ServerAction::Send(message) => write_message(writer, &message)?,
            ServerAction::Analyse(job) if !*worker_busy && !should_stop => {
                send_job(job_sender, job)?;
                *worker_busy = true;
            }
            ServerAction::Analyse(job) if !should_stop => {
                if let Some(index) = queued.iter().position(|queued| queued.uri() == job.uri()) {
                    if let Some(superseded) = queued.remove(index) {
                        superseded.cancellation_token().cancel();
                    }
                }
                if queued.len() < MAX_QUEUED_ANALYSIS_JOBS {
                    queued.push_back(job);
                } else {
                    job.cancellation_token().cancel();
                    actions.extend(server.complete(job.execute()));
                }
            }
            ServerAction::Analyse(job) => job.cancellation_token().cancel(),
            ServerAction::Cancel(id) => cancel_queued(queued, id),
            ServerAction::Stop => {
                should_stop = true;
                for job in queued.drain(..) {
                    job.cancellation_token().cancel();
                }
            }
        }
    }
    if !should_stop && !*worker_busy {
        if let Some(job) = queued.pop_front() {
            send_job(job_sender, job)?;
            *worker_busy = true;
        }
    }
    Ok(should_stop)
}

fn send_job(sender: &SyncSender<AnalysisJob>, job: AnalysisJob) -> io::Result<()> {
    sender.send(job).map_err(|_| {
        io::Error::new(
            io::ErrorKind::BrokenPipe,
            "analysis worker stopped unexpectedly",
        )
    })
}

fn cancel_queued(queued: &mut VecDeque<AnalysisJob>, id: JobId) {
    if let Some(index) = queued.iter().position(|job| job.id() == id) {
        if let Some(job) = queued.remove(index) {
            job.cancellation_token().cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applepie_lsp::jsonrpc::{Id, Request};
    use serde_json::{json, Value};
    use std::io::Cursor;

    fn framed(value: &Value) -> String {
        let body = value.to_string();
        format!("Content-Length: {}\r\n\r\n{body}", body.len())
    }

    #[test]
    fn desktop_adapter_preserves_framed_control_messages() {
        let input = format!(
            "{}{}",
            framed(&json!({"id": 1, "method": "initialize", "params": {}})),
            framed(&json!({"method": "exit"})),
        );
        let mut server = Server::new();
        let mut output = Vec::new();
        run_desktop(&mut server, Cursor::new(input.into_bytes()), &mut output).unwrap();
        let response = read_message(&mut Cursor::new(output)).unwrap().unwrap();
        let response: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["id"], 1);
        assert_eq!(response["result"]["capabilities"]["hoverProvider"], true);
    }

    #[test]
    fn desktop_scheduler_keeps_only_the_current_revision_queued() {
        let uri = "file:///desktop-queue.py";
        let mut server = Server::new();
        let (jobs, worker) = mpsc::sync_channel(1);
        let mut queued = VecDeque::new();
        let mut worker_busy = false;
        let mut output = Vec::new();

        let opened = server.receive(Message::Notification(Notification {
            method: "textDocument/didOpen".into(),
            params: json!({
                "textDocument": {"uri": uri, "version": 1, "text": "value: int = 1\n"}
            }),
        }));
        assert!(!drive_actions(
            &mut server,
            &mut output,
            &jobs,
            &mut queued,
            &mut worker_busy,
            opened,
        )
        .unwrap());
        let old = worker.recv().unwrap();
        let old_id = old.id();
        let old_token = old.cancellation_token();

        let changed = server.receive(Message::Notification(Notification {
            method: "textDocument/didChange".into(),
            params: json!({
                "textDocument": {"uri": uri, "version": 2},
                "contentChanges": [{"text": "value: int = 2\n"}],
            }),
        }));
        assert!(!drive_actions(
            &mut server,
            &mut output,
            &jobs,
            &mut queued,
            &mut worker_busy,
            changed,
        )
        .unwrap());
        assert!(old_token.is_cancelled());
        assert_eq!(queued.len(), 1);
        assert_ne!(queued.front().unwrap().id(), old_id);
        assert!(server.complete(old.execute()).is_empty());

        worker_busy = false;
        drive_actions(
            &mut server,
            &mut output,
            &jobs,
            &mut queued,
            &mut worker_busy,
            Vec::new(),
        )
        .unwrap();
        let current = worker.recv().unwrap();
        assert!(current.id().get() > old_id.get());

        let waiting = server.receive(Message::Request(Request {
            id: Id::Number(9),
            method: "textDocument/hover".into(),
            params: json!({
                "textDocument": {"uri": uri},
                "position": {"line": 0, "character": 1},
            }),
        }));
        assert!(waiting.is_empty());
        let completed = server.complete(current.execute());
        assert_eq!(completed.len(), 2);
    }
}
