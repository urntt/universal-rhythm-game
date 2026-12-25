//! Choose an explicit presentation mode for this window, including substitutions.

use urg_platform::graphics::{PresentMode, VSync, present_mode};
use wgpu::PresentMode as Native;

pub struct Modes(Vec<PresentMode>);

impl Modes {
    pub fn new(available: &[Native]) -> Self {
        let modes = available.iter().filter_map(|mode| match mode {
            Native::Fifo => Some(PresentMode::Fifo),
            Native::FifoRelaxed => Some(PresentMode::FifoRelaxed),
            Native::Immediate => Some(PresentMode::Immediate),
            Native::Mailbox => Some(PresentMode::Mailbox),
            // Automatic choices do not describe what the surface actually supports.
            Native::AutoVsync | Native::AutoNoVsync => None,
        });
        Self(modes.collect())
    }

    pub fn supported(&self) -> &[PresentMode] {
        &self.0
    }

    pub fn select(&self, wanted: VSync) -> (Native, VSync) {
        match present_mode(wanted, &self.0) {
            PresentMode::Fifo => (Native::Fifo, VSync::On),
            PresentMode::FifoRelaxed => (Native::FifoRelaxed, VSync::Adaptive),
            PresentMode::Immediate => (Native::Immediate, VSync::Off),
            PresentMode::Mailbox => (Native::Mailbox, VSync::Fast),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_only_supported_concrete_modes() {
        use Native::*;
        let choices = [
            (VSync::On, Fifo),
            (VSync::Off, Immediate),
            (VSync::Fast, Mailbox),
            (VSync::Adaptive, FifoRelaxed),
        ];
        for mask in 0..8 {
            let mut supported = vec![AutoVsync, AutoNoVsync, Fifo];
            for (bit, (_, mode)) in choices[1..].iter().enumerate() {
                if (mask >> bit) & 1 != 0 {
                    supported.push(*mode);
                }
            }
            let modes = Modes::new(&supported);
            for (wanted, preferred) in choices {
                let (mode, actual) = modes.select(wanted);
                assert!(supported.contains(&mode));
                assert!(choices.contains(&(actual, mode)));
                if supported.contains(&preferred) {
                    assert_eq!((mode, actual), (preferred, wanted));
                } else if wanted == VSync::Off && supported.contains(&Mailbox) {
                    assert_eq!(actual, VSync::Fast);
                } else {
                    assert_eq!(actual, VSync::On);
                }
            }
        }
    }
}
