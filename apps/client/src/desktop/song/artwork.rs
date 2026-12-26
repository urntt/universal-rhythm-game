//! One cover decode per window. The current song owns the only pending selection.

use std::sync::Arc;
use std::thread::{Builder, JoinHandle};

use anyhow::{Result, anyhow};
use image::RgbaImage;

use super::{COVER, Song, decode_cover, sample_cover};

struct Job {
    // None denotes the built-in library artwork, which is independent of song changes.
    source: Option<Arc<[u8]>>,
    worker: JoinHandle<Result<Arc<RgbaImage>>>,
}

#[derive(Default)]
pub struct Artwork {
    pub sample: Option<Arc<RgbaImage>>,
    attempted_sample: bool,
    job: Option<Job>,
}

impl Artwork {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn poll(&mut self, mut song: Option<&mut Song>, library: bool) -> Result<bool> {
        if self.job.as_ref().is_some_and(|job| !job.worker.is_finished()) {
            return Ok(false);
        }
        let changed = match self.job.take() {
            Some(job) => self.finish(job, song.as_deref_mut())?,
            None => false,
        };
        if let Some(current) = song
            && let Some(data) = &current.pending_cover
        {
            // The library uses Unary.pez's cover. Only share it on an exact byte match.
            if let Some(image) = &self.sample
                && data.as_ref() == COVER
            {
                current.cover = Some(image.clone());
                current.pending_cover = None;
                return Ok(true);
            }
            let bytes = data.clone();
            let worker = Builder::new()
                .name("urg-artwork".into())
                .spawn(move || decode_cover(&bytes));
            match worker {
                Ok(worker) => {
                    self.job = Some(Job {
                        source: Some(data.clone()),
                        worker,
                    })
                }
                Err(error) => {
                    current.pending_cover = None;
                    current.issues.artwork = Some(error.into());
                    return Ok(true);
                }
            }
        } else if library && !self.attempted_sample && self.sample.is_none() {
            self.attempted_sample = true;
            self.job = Some(Job {
                source: None,
                worker: Builder::new().name("urg-library-cover".into()).spawn(sample_cover)?,
            });
        }
        Ok(changed)
    }

    fn finish(&mut self, job: Job, song: Option<&mut Song>) -> Result<bool> {
        let result = job
            .worker
            .join()
            .unwrap_or_else(|_| Err(anyhow!("artwork worker stopped")));
        let Some(bytes) = job.source else {
            self.sample = Some(result?);
            return Ok(true);
        };
        // Compare the exact immutable input. Neither a reused file name nor an old
        // failure can change the current preview after another file was selected.
        let Some(current) = song.filter(|s| s.pending_cover.as_ref().is_some_and(|data| Arc::ptr_eq(data, &bytes)))
        else {
            return Ok(false);
        };
        current.pending_cover = None;
        match result {
            Ok(image) => {
                if bytes.as_ref() == COVER {
                    self.sample = Some(image.clone());
                }
                current.cover = Some(image);
            }
            Err(error) => current.issues.artwork = Some(error),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sample;
    use crate::song::Input;
    use anyhow::Context;

    #[test]
    fn only_the_library_and_matching_cover_share_the_decoded_image() -> Result<()> {
        let mut decoder = Artwork::default();
        assert!(!decoder.poll(None, false)?);
        assert!(!decoder.busy());
        assert!(decoder.sample.is_none());
        assert!(!decoder.poll(None, true)?);
        let job = decoder.job.take().context("library worker")?;
        assert!(decoder.finish(job, None)?);
        let image = decoder.sample.clone().context("library image")?;
        assert!(!decoder.poll(None, true)?);
        assert!(!decoder.busy());

        let mut song = Song::open(Input::demo(Sample::Pez), None, false, Default::default())?;
        assert!(decoder.poll(Some(&mut song), false)?);
        assert!(!decoder.busy());
        assert!(Arc::ptr_eq(&image, song.cover.as_ref().context("PEZ image")?));

        let mut song = Song::open(Input::demo(Sample::Adx), None, false, Default::default())?;
        assert!(!decoder.poll(Some(&mut song), false)?);
        assert!(song.cover.is_none());
        let job = decoder.job.take().context("separate ADX worker")?;
        // Changing songs drops the old recipient, even if its image decoded successfully.
        assert!(!decoder.finish(job, None)?);
        assert!(Arc::ptr_eq(
            &image,
            decoder.sample.as_ref().context("unchanged sample")?
        ));
        Ok(())
    }
}
