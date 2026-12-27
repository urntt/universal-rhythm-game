//! Cooperative cancellation of desktop reads. Only a job's owner may replace the selection.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, ensure};

const BLOCK_BYTES: u64 = 256 * 1024;

#[derive(Default)]
pub struct ReadControl {
    cancelled: AtomicBool,
}

impl ReadControl {
    pub fn cancel(&self) {
        // This flag only stops work. Joining the thread still synchronizes the result.
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn check(&self) -> Result<()> {
        ensure!(!self.cancelled(), "read cancelled");
        Ok(())
    }

    /// Read up to one byte beyond the allowance so the caller can detect files that grow after the size check.
    pub fn read(&self, mut file: impl Read, allowance: u64) -> Result<Vec<u8>> {
        let mut left = allowance.saturating_add(1);
        let mut contents = Vec::new();
        while left > 0 {
            self.check()?;
            let block = left.min(BLOCK_BYTES);
            let read = file.by_ref().take(block).read_to_end(&mut contents)? as u64;
            if read < block {
                break;
            }
            left -= read;
        }
        self.check()?;
        Ok(contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor, ErrorKind};

    #[test]
    fn bounded_reads_preserve_eof_and_only_consume_one_excess_byte() -> Result<()> {
        let input = vec![23; BLOCK_BYTES as usize * 2 + 17];
        let control = ReadControl::default();
        for n in [
            0,
            BLOCK_BYTES - 1,
            BLOCK_BYTES,
            BLOCK_BYTES + 1,
            input.len() as u64,
            u64::MAX,
        ] {
            let mut reader = Cursor::new(&input);
            let bytes = control.read(&mut reader, n)?;
            let taken = n.saturating_add(1).min(input.len() as u64);
            assert_eq!(reader.position(), taken);
            assert_eq!(bytes, input[..taken as usize]);
        }
        Ok(())
    }

    #[test]
    fn a_replaced_read_stops_before_the_next_block_and_never_returns_partial_bytes() {
        struct Source<'a> {
            control: &'a ReadControl,
            consumed: usize,
        }
        impl Read for Source<'_> {
            fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
                assert!(!self.control.cancelled());
                let n = output.len().min(4096);
                output[..n].fill(7);
                self.consumed += n;
                if self.consumed as u64 == BLOCK_BYTES {
                    self.control.cancel();
                }
                Ok(n)
            }
        }
        let control = ReadControl::default();
        let mut source = Source {
            control: &control,
            consumed: 0,
        };
        assert!(control.read(&mut source, BLOCK_BYTES * 3).is_err());
        assert_eq!(source.consumed as u64, BLOCK_BYTES);
        assert!(control.read(&mut source, 0).is_err());
    }

    #[test]
    fn interrupted_reads_retry_but_permanent_failures_discard_the_prefix() -> Result<()> {
        struct Flaky(u8);
        impl Read for Flaky {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => Err(ErrorKind::Interrupted.into()),
                    2 => {
                        out[0] = 42;
                        Ok(1)
                    }
                    _ => Err(ErrorKind::PermissionDenied.into()),
                }
            }
        }
        let control = ReadControl::default();
        assert_eq!(control.read(Flaky(0), 0)?, [42]);
        let error = control.read(Flaky(0), 1).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().map(io::Error::kind),
            Some(ErrorKind::PermissionDenied)
        );
        Ok(())
    }
}
