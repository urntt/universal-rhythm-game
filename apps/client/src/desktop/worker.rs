//! Deliver one background result before waking a sleeping desktop event loop.

use std::io;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::Builder;

use anyhow::{Result, anyhow};
use winit::event_loop::EventLoopProxy;

/// Command-line and snapshot paths can wait for work without owning a window.
#[derive(Clone, Default)]
pub(crate) enum Wake {
    #[default]
    Manual,
    Window(EventLoopProxy<()>),
    #[cfg(test)]
    Test(mpsc::Sender<()>),
}

impl Wake {
    fn notify(&self) {
        // An already closed event loop has no remaining interactive work.
        match self {
            Self::Manual => {}
            Self::Window(proxy) => {
                let _ = proxy.send_event(());
            }
            #[cfg(test)]
            Self::Test(events) => {
                let _ = events.send(());
            }
        }
    }

    pub fn spawn<T: Send + 'static>(
        &self,
        name: &'static str,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> io::Result<Worker<T>> {
        let wake = self.clone();
        let (send, result) = mpsc::sync_channel(1);
        Builder::new().name(name.into()).spawn(move || {
            // A JoinHandle may still report an unfinished thread when the event arrives.
            // Publish the value first. A superseded window can discard its receiver.
            if send.send(work()).is_ok() {
                wake.notify();
            }
        })?;
        Ok(Worker { name, result })
    }
}

/// The receiver owns the result. If a worker panics, disconnection is reported on the next poll.
pub(crate) struct Worker<T> {
    name: &'static str,
    result: Receiver<Result<T>>,
}

impl<T> Worker<T> {
    /// Tests without an event loop can block until this worker publishes its result.
    /// A timeout leaves the value available to a later wait or a normal poll.
    #[cfg(test)]
    fn wait(&self, timeout: std::time::Duration) -> Option<Result<T>> {
        use mpsc::RecvTimeoutError;

        match self.result.recv_timeout(timeout) {
            Ok(done) => Some(done),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Err(anyhow!("{} worker stopped", self.name))),
        }
    }

    /// Guard manual test drivers against a stuck worker, not a slow sequence of unrelated jobs.
    #[cfg(test)]
    pub fn finish(&self) -> Result<T> {
        self.wait(std::time::Duration::from_secs(60))
            .unwrap_or_else(|| panic!("{} worker did not publish a result in 60 seconds", self.name))
    }

    pub fn poll(&self) -> Option<Result<T>> {
        match self.result.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!("{} worker stopped", self.name))),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use anyhow::{Context, Result};

    use super::Wake;

    #[test]
    fn a_success_or_failure_is_ready_when_the_window_is_notified() -> Result<()> {
        let timeout = Duration::from_secs(5);
        let (events, wakeups) = mpsc::channel();
        let wake = Wake::Test(events);
        let (finish, start) = mpsc::channel();
        let task = wake.spawn("test", move || {
            start.recv_timeout(timeout)?;
            Ok(42)
        })?;
        assert!(task.poll().is_none() && wakeups.try_recv().is_err());
        finish.send(())?;
        wakeups.recv_timeout(timeout)?;
        assert_eq!(task.poll().context("notification without result")??, 42);
        let task = wake.spawn::<()>("test", || anyhow::bail!("test error"))?;
        wakeups.recv_timeout(timeout)?;
        assert!(task.poll().context("notification without error")?.is_err());
        assert!(wakeups.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn bounded_waits_leave_pending_results_intact_and_surface_disconnection() -> Result<()> {
        let timeout = Duration::from_secs(5);
        let (send, result) = mpsc::sync_channel(1);
        let worker = super::Worker::<u8> { name: "gate", result };
        assert!(worker.wait(Duration::ZERO).is_none());
        assert!(worker.poll().is_none());
        send.send(Ok(37))?;
        assert_eq!(worker.wait(timeout).context("missing result")??, 37);
        drop(send);
        let error = worker.wait(timeout).context("missing disconnect")?.unwrap_err();
        assert_eq!(error.to_string(), "gate worker stopped");
        Ok(())
    }

    #[test]
    fn losing_the_only_sender_finishes_with_an_error() -> Result<()> {
        let (sender, result) = mpsc::sync_channel(1);
        let worker = super::Worker::<()> { name: "test", result };
        assert!(worker.poll().is_none());
        drop(sender);
        assert!(worker.poll().context("stopped worker")?.is_err());
        Ok(())
    }
}
