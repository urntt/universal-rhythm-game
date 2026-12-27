//! Prepare uncached layouts off the window thread. The live player owns the only transport.

use std::thread::{Builder, JoinHandle};

use anyhow::{Result, anyhow};
use urg_client::PreparedView;
use urg_client::audio::Plan;
use urg_client::diagnostics::Event;

use super::Model;
use crate::Field;

struct Job {
    handle: JoinHandle<Result<(PreparedView, Vec<u32>)>>,
    retired: bool,
}

// Paired with the player's single alternate view. Model::sync refreshes the clock,
// mix controls and output profile before a cached plan can reach the audio worker.
struct Cached {
    density: Vec<u32>,
    plan: Option<Plan>,
}

#[derive(Default)]
pub(super) struct Layout {
    job: Option<Job>,
    requested: Option<Field>,
    other: Option<Cached>,
}

impl Layout {
    pub(super) fn retire(&mut self) {
        self.other = None;
        self.requested = None;
        if let Some(job) = &mut self.job {
            job.retired = true;
        }
    }
}

impl Model {
    /// The target can be cleared even before the running job returns.
    pub fn requested_layout(&self) -> Option<Field> {
        self.layout.requested
    }

    pub fn layout_busy(&self) -> bool {
        self.layout.job.is_some()
    }

    pub(super) fn request_layout(&mut self, field: Field) {
        let Some(song) = &mut self.song else { return };
        if song.player.view().field() == field.kind() {
            self.layout.requested = None;
            return;
        }
        if self.layout.requested == Some(field) {
            return;
        }
        let Some(request) = song.player.begin_switch(field.kind()) else {
            self.layout.requested = None;
            // A view selected at startup may be cached in the player before its first interactive switch.
            let next = self.layout.other.take().unwrap_or_else(|| Cached {
                density: song.player.view().notes().density(song.bucket),
                plan: None,
            });
            self.switched(next);
            return;
        };
        self.layout.requested = Some(field);
        // There are two layouts. Until another song is installed, a pending job can only
        // be for this same target. A cancelled request may be wanted again.
        if self.layout.job.is_some() {
            return;
        }
        let bucket = song.bucket;
        let result = Builder::new().name("urg-layout".into()).spawn(move || {
            let ready = request.prepare()?;
            let density = ready.view().notes().density(bucket);
            Ok((ready, density))
        });
        match result {
            Ok(handle) => self.layout.job = Some(Job { handle, retired: false }),
            Err(error) => self.layout_failed(error.into()),
        }
    }

    pub(super) fn poll_layout(&mut self) -> bool {
        if !self.layout.job.as_ref().is_some_and(|job| job.handle.is_finished()) {
            return false;
        }
        let Some(job) = self.layout.job.take() else {
            return false;
        };
        let result = job
            .handle
            .join()
            .unwrap_or_else(|_| Err(anyhow!("layout worker failed")));
        let Some(field) = self.layout.requested.take() else {
            return false;
        };
        if job.retired {
            // A new song was installed. Only now may the next request start a worker.
            self.request_layout(field);
            return true;
        }
        match result {
            Ok((ready, density)) => {
                if let Some(song) = &mut self.song
                    && song.player.finish_switch(ready)
                {
                    self.switched(Cached { density, plan: None });
                }
            }
            Err(error) => self.layout_failed(error),
        }
        true
    }

    fn layout_failed(&mut self, error: anyhow::Error) {
        self.layout.requested = None;
        self.logs.record(Event::LoadFailed);
        let message = if error.is::<urg_client::PlayerError>() {
            self.t(
                "无法切换视图，已保留原视图。请检查谱面后重试。",
                "Could not switch views. Kept the previous view. Check the chart and retry.",
            )
        } else {
            self.t(
                "视图准备中断，已保留原视图。请重试。",
                "View preparation stopped. Kept the previous view. Please retry.",
            )
        };
        self.tell(message);
    }

    fn switched(&mut self, next: Cached) {
        let Some(song) = &mut self.song else { return };
        self.layout.other = Some(Cached {
            density: std::mem::replace(&mut song.density, next.density),
            plan: std::mem::replace(&mut self.plan, next.plan),
        });
        self.logs.record(Event::Layout);
        if song.player.view().report().is_some() {
            self.logs.record(Event::Approximation);
        }
        // Never restart music or replace a newer seek, loop or mixer change.
        let at = self.audible();
        if let Err(error) = self.sync(at, false, true) {
            self.output_failure(at, error);
        }
    }

    #[cfg(test)]
    pub fn wait_for_layout(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.layout_busy() {
            self.poll_layout();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use urg_urc::PlayfieldKind;

    use crate::{Language, Options};

    #[test]
    fn returning_to_a_layout_reuses_only_its_own_density_and_notes() -> Result<()> {
        use anyhow::Context;
        use urg_client::audio::{Controls, Mixer, Plan};
        use urg_wasm::{Chart, Format};

        // Give the two native views different cue lists, independent of mapping heuristics.
        let source = Chart::read(b"&title=Dual\n&inote_5=(120){4},1,,E\n", None)?;
        let (converted, _) = source.convert(PlayfieldKind::Lines, &urg_converter::Options::default())?;
        let mut document = converted.document().clone();
        for line in &mut document.charts[0].lines.as_mut().context("native lines")?.lines {
            line.notes.clear();
        }
        let bytes = Chart::from_document(document).export(Format::Urc, None)?.0;
        let root = tempfile::tempdir()?;
        let file = root.path().join("dual.urc");
        std::fs::write(&file, bytes)?;

        for start in ["ring", "lines"] {
            let options = Options::try_parse_from([
                "urg-player",
                "--temporary",
                "--view",
                start,
                file.to_str().context("file")?,
            ])?;
            let mut model = Model::new(&options)?;
            let first = if start == "ring" { Field::Ring } else { Field::Lines };
            let other = if first == Field::Ring {
                Field::Lines
            } else {
                Field::Ring
            };
            let mut original = None;
            for (index, field) in [first, other, first, other, first].into_iter().enumerate() {
                model.request_layout(field);
                model.wait_for_layout();
                let song = model.song.as_mut().context("song")?;
                assert_eq!(song.player.view().field(), field.kind());
                assert_eq!(song.density, song.player.view().notes().density(song.bucket));
                if field == first {
                    let storage = song.density.as_ptr();
                    assert_eq!(storage, *original.get_or_insert(storage));
                }
                if index < 2 {
                    assert!(model.plan.is_none());
                    model.plan = Some(Plan::new(&song.player, Controls::default()));
                }
                // The device path always refreshes the current clock and gains before sending.
                let plan = model.plan.as_mut().context("missing cached audio plan")?;
                song.player.seek(0.0, 0.5)?;
                song.player.set_loop(0.0, Some((0.5, 0.5625)))?;
                song.player.play(0.0);
                plan.update(&song.player, Controls::default());
                let mut mixer = Mixer::new(None, 8000)?;
                mixer.apply(plan.clone(), 0.0)?;
                let mut frames = [[0.0; 2]; 1000];
                mixer.render(&mut frames)?;
                assert_eq!(frames[..500], frames[500..]);
                assert_eq!(frames.iter().any(|frame| frame[0] != 0.0), field == Field::Ring);
            }
        }
        Ok(())
    }

    #[test]
    fn switching_difficulties_never_reuses_another_charts_layout_plan() -> Result<()> {
        use crate::model::Action;
        use anyhow::Context;
        use urg_client::audio::{Controls, Plan};

        let options = Options::try_parse_from(["urg-player", "--temporary", "--demo", "adx"])?;
        let mut model = Model::new(&options)?;
        let song = model.song.as_ref().context("song")?;
        let id = song.player.id().to_owned();
        model.plan = Some(Plan::new(&song.player, Controls::default()));
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        model.apply(Action::Difficulty, false, None)?;
        model.wait_for_difficulty()?;
        assert_ne!(model.song.as_ref().context("song")?.player.id(), id);
        for field in [Field::Lines, Field::Ring] {
            model.request_layout(field);
            model.wait_for_layout();
            let song = model.song.as_ref().context("new song")?;
            assert!(model.plan.is_none());
            assert_eq!(song.density, song.player.view().notes().density(song.bucket));
        }
        Ok(())
    }

    #[test]
    fn failed_layout_preserves_the_preview_and_a_cancelled_failure_is_not_shown() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
        let original = model
            .song
            .as_ref()
            .ok_or_else(|| anyhow!("song"))?
            .player
            .frame_at(68.25);
        for (lang, interrupted, expected) in [
            (Language::Chinese, false, Some("无法切换视图")),
            (Language::English, false, Some("Could not switch views")),
            (Language::Chinese, true, Some("视图准备中断")),
            (Language::English, true, Some("View preparation stopped")),
            (Language::English, false, None),
            (Language::Chinese, true, None),
        ] {
            model.settings.language = lang;
            model.notice = None;
            model.layout.requested = Some(Field::Lines);
            model.layout.job = Some(Job {
                handle: std::thread::spawn(move || {
                    if interrupted {
                        Err(anyhow!("worker interrupted"))
                    } else {
                        Err(urg_client::PlayerError::NoPlayfield("private title".into()).into())
                    }
                }),
                retired: false,
            });
            if expected.is_none() {
                model.request_layout(Field::Ring);
            }
            model.wait_for_layout();
            if let Some(text) = expected {
                let message = &model.notice.as_ref().ok_or_else(|| anyhow!("missing notice"))?.0;
                assert!(message.contains(text));
                assert!(!message.contains("private title"));
            } else {
                assert!(model.notice.is_none());
            }
            let song = model.song.as_ref().ok_or_else(|| anyhow!("kept song"))?;
            assert_eq!(song.player.frame_at(68.25), original);
        }
        model.request_layout(Field::Lines);
        model.wait_for_layout();
        let song = model.song.as_ref().ok_or_else(|| anyhow!("retry"))?;
        assert_eq!(song.player.view().field(), PlayfieldKind::Lines);
        Ok(())
    }
}
