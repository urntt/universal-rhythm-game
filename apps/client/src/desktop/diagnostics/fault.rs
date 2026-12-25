//! Fatal desktop error boundary. Install the panic hook only for an interactive executable.
//! The hook captures structured information. File I/O happens after unwinding, outside the hook.

use std::backtrace::Backtrace;
use std::cell::Cell;
use std::panic::{self, PanicHookInfo, UnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::Result;
use urg_client::diagnostics::{Cause, Crash, Frame, MAX_FRAMES, Renderer};

use super::{now, store};

thread_local! {
    static RENDERER: Cell<Renderer> = const { Cell::new(Renderer::Unknown) };
}

pub fn renderer(label: &str) {
    RENDERER.set(Renderer::from_label(label));
}

pub fn record(root: Option<&Path>, cause: Cause, frames: Vec<Frame>) {
    let Some(folder) = root else { return };
    let saved = Crash::native(now(), cause, RENDERER.get(), frames)
        .is_some_and(|entry| store::save_crash(folder, &entry).is_ok());
    if !saved {
        eprintln!("URG: could not save the local crash report");
    }
}

type Hook = Arc<dyn Fn(&PanicHookInfo<'_>) + Sync + Send>;

/// Observe only a panic escaping the main host boundary. Some background jobs recover their
/// own failures and some libraries catch panics internally. Neither is a fatal player error.
pub fn guard(root: Option<&Path>, run: impl FnOnce() -> Result<()> + UnwindSafe) -> Result<()> {
    if root.is_none() {
        return run();
    }
    let main = thread::current().id();
    let original = Hook::from(panic::take_hook());
    let previous = original.clone();
    let pending = Arc::new(Mutex::new(None));
    let captured = pending.clone();
    panic::set_hook(Box::new(move |info| {
        if thread::current().id() != main {
            previous(info);
            return;
        }
        if let Ok(mut slot) = captured.try_lock() {
            let location = info
                .location()
                .and_then(|loc| Frame::native(loc.file(), loc.line(), loc.column()));
            *slot = Some((location, Backtrace::force_capture()));
        }
    }));
    let result = panic::catch_unwind(run);
    panic::set_hook(Box::new(move |info| original(info)));
    match result {
        Ok(status) => status,
        Err(payload) => {
            let mut frames = Vec::new();
            if let Ok(mut slot) = pending.lock()
                && let Some((location, trace)) = slot.take()
            {
                frames.extend(location);
                for frame in trace.to_string().lines().filter_map(Frame::location) {
                    if frames.last() != Some(&frame) {
                        frames.push(frame);
                    }
                    if frames.len() >= MAX_FRAMES {
                        break;
                    }
                }
            }
            record(root, Cause::Panic, frames);
            eprintln!("URG: the player stopped unexpectedly");
            panic::resume_unwind(payload);
        }
    }
}
