//! Move asynchronous device errors onto the window thread and bound transient surface retries.

use std::sync::{Arc, OnceLock, Weak};

use anyhow::Result;
use wgpu::{Device, SurfaceError};
use winit::window::Window;

const TRANSIENT_RETRIES: u8 = 3;

#[derive(Clone, Debug, thiserror::Error)]
pub enum Fault {
    #[error("graphics device lost")]
    Lost,
    #[error("graphics command failed")]
    Command(#[source] Arc<wgpu::Error>),
}

#[derive(Clone, Default)]
pub struct Watch(Arc<OnceLock<Fault>>);

impl Watch {
    pub fn new(device: &Device, window: Weak<Window>) -> Self {
        // Do not keep a window or device alive for its own error callbacks. Wake a paused window too.
        let watch = Self::default();
        let alarm = watch.clone();
        let wake = window.clone();
        device.on_uncaptured_error(Box::new(move |error| {
            alarm.signal(Fault::Command(Arc::new(error)), &wake);
        }));
        let alarm = watch.clone();
        device.set_device_lost_callback(move |_, _| alarm.signal(Fault::Lost, &window));
        watch
    }

    fn signal(&self, error: Fault, window: &Weak<Window>) {
        if self.0.set(error).is_ok()
            && let Some(window) = window.upgrade()
        {
            window.request_redraw();
        }
    }

    pub fn check(&self) -> Result<()> {
        match self.0.get() {
            Some(error) => Err(error.clone().into()),
            None => Ok(()),
        }
    }
}

#[derive(Default)]
pub struct Retries(u8);

impl Retries {
    pub fn reset(&mut self) {
        self.0 = 0;
    }

    // A timeout does not invalidate the swapchain. Lost and outdated surfaces do.
    pub fn reconfigure(&mut self, error: SurfaceError) -> Result<bool> {
        let recreate = match error {
            SurfaceError::Lost | SurfaceError::Outdated => true,
            SurfaceError::Timeout => false,
            _ => return Err(error.into()),
        };
        if self.0 == TRANSIENT_RETRIES {
            return Err(error.into());
        }
        self.0 += 1;
        Ok(recreate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_consecutive_transient_losses_reach_the_limit() -> Result<()> {
        let mut retries = Retries::default();
        for _ in 0..4 {
            assert!(retries.reconfigure(SurfaceError::Lost)?);
            assert!(!retries.reconfigure(SurfaceError::Timeout)?);
            retries.reset();
        }
        for _ in 0..TRANSIENT_RETRIES {
            assert!(retries.reconfigure(SurfaceError::Outdated)?);
        }
        assert!(retries.reconfigure(SurfaceError::Timeout).is_err());
        retries.reset();
        assert!(retries.reconfigure(SurfaceError::Other).is_err());
        assert!(retries.reconfigure(SurfaceError::OutOfMemory).is_err());
        Ok(())
    }

    #[test]
    fn reads_never_clear_a_device_loss() -> Result<()> {
        let watcher = Watch::default();
        watcher.check()?;
        let sender = watcher.clone();
        std::thread::spawn(move || sender.signal(Fault::Lost, &Weak::new()))
            .join()
            .unwrap();
        for _ in 0..2 {
            assert!(watcher.check().unwrap_err().is::<Fault>());
        }
        Ok(())
    }
}
