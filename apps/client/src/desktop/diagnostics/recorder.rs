//! Buffered writer shared by event producers and the viewer. No disk I/O on the audio or input path.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, ensure};
use urg_client::diagnostics::{Event, Policy, Record};

use super::store::{self, Request, Snapshot};

const BATCH: usize = 64;
const BACKLOG: usize = 256;
const FLUSH: Duration = Duration::from_millis(25);
const IN_MEMORY: usize = 2048;

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
}

enum Work {
    Record(Record),
    Request(Request),
}

pub(super) struct Recorder {
    sender: Option<SyncSender<Work>>,
    worker: Option<JoinHandle<()>>,
    replies: Receiver<Snapshot>,
    pub pending: bool,
    pub dropped: usize,
}

impl Recorder {
    pub fn start(root: Option<PathBuf>) -> Result<Self> {
        let (sender, incoming) = mpsc::sync_channel(BACKLOG);
        let (response, replies) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("urg-journal".into())
            .spawn(move || writer(root, incoming, response))?;
        Ok(Self {
            sender: Some(sender),
            worker: Some(worker),
            replies,
            pending: false,
            dropped: 0,
        })
    }

    pub fn record(&mut self, event: Event) {
        let record = Record { event, at: now() };
        if self
            .sender
            .as_ref()
            .is_none_or(|sender| sender.try_send(Work::Record(record)).is_err())
        {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    pub fn request(&mut self, request: Request) -> Result<()> {
        ensure!(!self.pending, "journal busy");
        ensure!(
            self.sender
                .as_ref()
                .is_some_and(|sender| sender.try_send(Work::Request(request)).is_ok()),
            "journal unavailable"
        );
        self.pending = true;
        Ok(())
    }

    pub fn poll(&mut self) -> Option<Snapshot> {
        if !self.pending {
            return None;
        }
        let snapshot = match self.replies.try_recv() {
            Ok(snapshot) => snapshot,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => unavailable(),
        };
        self.pending = false;
        Some(snapshot)
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("URG: local log writer failed");
        }
    }
}

fn unavailable() -> Snapshot {
    Snapshot {
        unavailable: true,
        // An unreadable policy might have explicitly disabled recording.
        policy: Policy {
            level: None,
            ..Policy::default()
        },
        ..Snapshot::default()
    }
}

fn temporary(state: &mut Snapshot, at: i64, batch: &[Record], request: Option<Request>) -> Option<Snapshot> {
    let current = state.policy;
    state
        .records
        .extend(batch.iter().copied().filter(|r| current.includes(r.event)));
    let mut conflict = false;
    match request {
        Some(Request::Clear) => state.records.clear(),
        Some(Request::Save { expected, next }) => {
            conflict = current != expected || !next.valid();
            if !conflict {
                state.policy = next;
            }
        }
        _ => {}
    }
    state.records.retain(|record| record.at >= state.policy.since(at));
    state.records.drain(..state.records.len().saturating_sub(IN_MEMORY));
    request.map(|request| Snapshot {
        startup: request == Request::Startup,
        records: state.records.clone(),
        policy: state.policy,
        unavailable: state.unavailable,
        conflict,
        ..Snapshot::default()
    })
}

fn writer(mut root: Option<PathBuf>, incoming: Receiver<Work>, response: mpsc::Sender<Snapshot>) {
    let mut memory = Snapshot::default();
    let mut batch = Vec::with_capacity(BATCH);
    while let Ok(first) = incoming.recv() {
        let mut request = None;
        let mut next = Some(first);
        while let Some(work) = next {
            match work {
                Work::Record(record) => batch.push(record),
                Work::Request(action) => {
                    request = Some(action);
                    break;
                }
            }
            if batch.len() == BATCH {
                break;
            }
            next = incoming.recv_timeout(FLUSH).ok();
        }

        let at = now();
        let reply = if let Some(folder) = &root {
            match store::transact(folder, at, &batch, request) {
                Ok(result) => result,
                Err(_) => {
                    root = None;
                    memory = unavailable();
                    temporary(&mut memory, at, &[], request)
                }
            }
        } else {
            temporary(&mut memory, at, &batch, request)
        };
        if let Some(reply) = reply
            && response.send(reply).is_err()
        {
            break;
        }
        batch.clear();
    }
}
