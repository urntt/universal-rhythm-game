//! Ask for one process reading per monitor refresh, without waiting in the render loop.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread;

use crate::gpu::GraphicsMemory;

/// Process residency and renderer allocations can overlap. Never add them together.
#[derive(Clone, Copy)]
pub struct FrameMemory {
    pub resident: Option<u64>,
    pub graphics: GraphicsMemory,
}

#[derive(Default)]
pub(super) enum MemoryProbe {
    #[default]
    Idle,
    Active {
        request: SyncSender<()>,
        bytes: Arc<AtomicU64>,
    },
    Unavailable,
}

impl MemoryProbe {
    fn start(read: impl Fn() -> Option<u64> + Send + 'static) -> Self {
        let (request, pending) = sync_channel(1);
        let bytes = Arc::new(AtomicU64::new(0));
        let latest = bytes.clone();
        let worker = thread::Builder::new().name("urg-memory".into()).spawn(move || {
            while pending.recv().is_ok() {
                latest.store(read().unwrap_or_default(), Ordering::Relaxed);
            }
        });
        // The UI shows a dash on failure. A fresh monitoring session can try again.
        match worker {
            Ok(_) => Self::Active { request, bytes },
            Err(_) => Self::Unavailable,
        }
    }

    pub(super) fn refresh(&mut self) {
        if matches!(self, Self::Idle) {
            *self = Self::start(|| memory_stats::memory_stats().map(|sample| sample.physical_mem as u64));
        }
        // One request may wait behind a slow OS query. Coalesce subsequent requests.
        if let Self::Active { request, .. } = self
            && matches!(request.try_send(()), Err(TrySendError::Disconnected(_)))
        {
            *self = Self::Unavailable;
        }
    }

    pub(super) fn take(&self) -> Option<u64> {
        let Self::Active { bytes, .. } = self else { return None };
        let value = bytes.swap(0, Ordering::Relaxed);
        (value != 0).then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use anyhow::Result;

    use super::*;

    #[test]
    fn a_slow_read_cannot_queue_a_backlog_or_overwrite_a_new_session() -> Result<()> {
        let (began, calls) = channel();
        let (finish, answers) = channel();
        let mut probe = MemoryProbe::start(move || {
            began.send(()).ok()?;
            answers.recv().ok()
        });
        let timeout = Duration::from_secs(5);
        probe.refresh();
        calls.recv_timeout(timeout)?;
        for _ in 0..100 {
            probe.refresh();
        }
        assert_eq!(probe.take(), None);
        finish.send(123)?;
        calls.recv_timeout(timeout)?;
        assert_eq!(probe.take(), Some(123));
        assert_eq!(probe.take(), None);

        // Dropping the sender ends the worker after its one active read.
        probe = MemoryProbe::Idle;
        finish.send(456)?;
        assert_eq!(
            calls.recv_timeout(timeout),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
        assert_eq!(probe.take(), None);
        Ok(())
    }
}
