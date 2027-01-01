//! Compare live Re:Master frames with direct draws while a private output loops.

mod device;
mod output;

use std::thread;

use anyhow::ensure;
use urg_client::Player;
use urg_client::audio::Controls;
use urg_client::stage::Stage;
use winit::platform::x11::EventLoopBuilderExtX11;

use self::device::Device;
use self::output::OutputCheck;
use super::*;
use crate::Field;
use crate::private_audio;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    chart: String,
    start: f64,
    stop: f64,
    seek: f64,
    rate: f64,
    offset_ms: i32,
    fps: u32,
    switch_seconds: f64,
    controls: Controls,
}

// A short-period retry changes the time origin and restarts stretching, while the
// selected device, source position and user preference must all survive.
#[derive(Clone, Copy)]
struct Restart {
    after_seek: bool,
    head: urg_playback::Playhead,
}

impl Case {
    fn load() -> Result<Self> {
        Ok(serde_json::from_str(include_str!("../../../../tests/playback.json"))?)
    }

    fn check_progress(&self, prior: urg_playback::Playhead, head: urg_playback::Playhead, elapsed: f64) -> Result<u64> {
        ensure!(
            (head.laps, head.position) >= (prior.laps, prior.position),
            "playhead regressed"
        );
        let laps = head.laps - prior.laps;
        let change = head.position - prior.position + laps as f64 * (self.stop - self.start);
        let error = (change - elapsed * self.rate).abs();
        ensure!(error < 1e-6, "clock disagreement of {error}s");
        Ok(laps)
    }
}

#[test]
fn clock_check_accepts_a_wrap_but_rejects_drift_and_regressions() -> Result<()> {
    let case = Case::load()?;
    let head = |laps, position| urg_playback::Playhead {
        laps,
        position,
        has_ended: false,
    };
    let prior = head(1, case.stop - 0.25);
    let next = head(2, case.start + 0.5);
    let elapsed = 0.75 / case.rate;
    assert_eq!(case.check_progress(prior, next, elapsed)?, 1);
    assert!(case.check_progress(prior, next, elapsed + 0.001).is_err());
    assert!(case.check_progress(next, prior, elapsed).is_err());
    assert!(case.check_progress(next, head(2, case.start), 0.0).is_err());
    Ok(())
}

#[test]
#[ignore = "needs X11, software OpenGL and a private PulseAudio server"]
fn live_loops_keep_their_view_clock_and_direct_frames() -> Result<()> {
    let name = "window::tests::playback::live_loops_keep_their_view_clock_and_direct_frames";
    private_audio::isolated(name, |_| {
        let mut builder = EventLoop::builder();
        builder.with_x11().with_any_thread(true);
        let mut trial = Trial(None);
        builder.build()?.run_app(&mut trial)?;
        trial.0.context("no playback window")?
    })
}

struct Trial(Option<Result<()>>);

impl ApplicationHandler for Trial {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.0 = Some(run(events));
        events.exit();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

fn duration() -> Result<f64> {
    let input = match std::env::var("URG_PLAYBACK_SECONDS") {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => return Ok(15.0),
        Err(error) => return Err(error.into()),
    };
    let seconds: u32 = input.parse().context("invalid URG_PLAYBACK_SECONDS")?;
    ensure!(seconds >= 15, "allow at least 15 seconds for looping and switching");
    Ok(f64::from(seconds))
}

fn run(events: &ActiveEventLoop) -> Result<()> {
    let limit = duration()?;
    let case = Case::load()?;
    let _server = private_audio::Server::start()?;
    let options = Options::try_parse_from([
        "urg-player",
        "--demo",
        "adx",
        "--chart",
        &case.chart,
        "--language",
        "en",
        "--software",
        "--renderer",
        "opengl",
    ])?;
    let mut model = Model::new(&options)?;
    let device = Device::select(&mut model)?;
    model.settings.monitor = true;
    model.settings.offset_ms = case.offset_ms;
    model.settings.fps = case.fps;
    model.settings.rate = case.rate;
    model.settings.controls = case.controls;
    let player = &mut model.song.as_mut().context("missing sample")?.player;
    ensure!(player.id() == case.chart, "unexpected difficulty");
    player.set_rate(0.0, case.rate)?;
    player.set_loop(0.0, Some((case.start, case.stop)))?;
    player.seek(0.0, case.start)?;
    // Build both reference layouts before the timed run. Only the source package is shared.
    let mut direct = player.for_difficulty(&case.chart)?;
    direct.switch(Field::Lines.kind())?;
    direct.switch(Field::Ring.kind())?;
    direct.seek(0.0, case.start)?;
    direct.play(0.0);
    let mut app = App::new(model, [960, 640]);
    let attrs = Window::default_attributes()
        .with_visible(false)
        .with_inner_size(LogicalSize::new(960, 640));
    app.attach(Arc::new(events.create_window(attrs)?))?;
    ensure!(app.paint()?, "initial presentation failed");
    let mut check = OutputCheck::open()?;
    app.model.apply(Action::Toggle, false, None)?;
    device.check_route(&app.model)?;
    println!("Playback on {} for {limit}s at {}x", app.model.backend, case.rate);
    check.trigger("start")?;
    let restart = exercise(&mut app, &case, &mut direct, limit, &mut check)?;
    let rate = device.pause(&mut app.model, restart.is_some())?;
    ensure!(
        !app.model.is_playing() && app.model.audio_reading.is_none(),
        "pause failed"
    );
    ensure!(app.paint()?, "paused presentation failed");
    app.model.apply(Action::Page(Page::Sync), false, None)?;
    let paired = app
        .model
        .sync_audio
        .context("missing output readings for the last pair")?;
    ensure!(
        paired.rate == rate && paired.queued_ms.is_some() && paired.lead_ms.is_some(),
        "wrong output readings retained after pause"
    );
    let summary = app.model.sync_report.context("no post-seek sync readings")?;
    ensure!(
        summary.rate == case.rate && summary.offset_ms == case.offset_ms,
        "unexpected sync settings"
    );
    ensure!(
        summary.max_lead_ms <= f64::from(case.offset_ms) + 0.1,
        "invalid sync report"
    );
    let span = app
        .model
        .sync_history
        .delivery_span()
        .context("no paired delivery span")?;
    ensure!(span > 0.0 && span <= limit, "invalid post-seek delivery span: {span}");
    let difference = (span - summary.span_seconds) * 1_000.0;
    println!("Paired audio time {span:.3} s, audio minus host {difference:+.1} ms");
    ensure!(app.paint()?, "sync report presentation failed");
    println!("{}", app.model.sync_export()?);
    check.verify(&app, &case, rate, restart)
}

fn exercise(
    app: &mut App,
    case: &Case,
    direct: &mut Player,
    limit: f64,
    check: &mut OutputCheck,
) -> Result<Option<Restart>> {
    let start = Instant::now();
    let step = (limit / 4.0).min(case.switch_seconds);
    let mut switch = step;
    let mut view = Field::Ring;
    let mut ready = true;
    let mut post_seek = None;
    let mut previous: Option<urg_playback::Playhead> = None;
    let mut anchor = case.start;
    let mut restart = None;
    let mut clock = 0.0;
    let mut stats = Measurements::default();
    let mut next = 0.0;
    let mut reference = Stage::default();
    while start.elapsed().as_secs_f64() < limit {
        let now = Instant::now();
        app.model.poll();
        let secs = start.elapsed().as_secs_f64();
        ensure!(app.model.is_playing(), "unexpected pause at {secs}s");
        if let Some((at, old)) = app.model.buffer_retry.take() {
            // Auto reopens with a fresh wall-time anchor. Compare the exact song
            // positions at the handoff before checking the replacement clock.
            ensure!(restart.is_none() && at >= clock, "unexpected output restart");
            let transport = app.model.song.as_ref().context("missing song")?.player.transport();
            anchor = transport.position(0.0).position;
            println!(
                "Retry at {secs:.3}s: old clock {at:.6}, old position {:.9}, new anchor {anchor:.9}",
                old.position
            );
            ensure!(old.position == anchor, "output retry moved the playhead");
            direct.seek(0.0, anchor)?;
            if let Some(prior) = previous {
                stats.laps += case
                    .check_progress(prior, old, at - clock)
                    .context("old output before retry")?;
            }
            restart = Some(Restart {
                after_seek: post_seek.is_some(),
                head: old,
            });
            previous = None;
        }
        if ready && secs >= switch && switch < limit {
            view = if view == Field::Ring { Field::Lines } else { Field::Ring };
            app.model.apply(Action::Switch(view), false, None)?;
            stats.switches += 1;
            switch += step;
            ready = false;
        }
        if post_seek.is_none() && secs >= limit / 2.0 && !app.model.layout_busy() {
            let [a, b] = app.model.timeline;
            app.model.apply(Action::Seek, false, Some((case.seek - a) / (b - a)))?;
            ensure!(app.model.audio_reading.is_none(), "stale audio sample after seek");
            direct.seek(0.0, case.seek)?;
            previous = None;
            anchor = case.seek;
            post_seek = Some(now);
            check.trigger("seek")?;
        }
        ensure!(app.paint()?, "presentation failed at {secs}s");
        let audible = app.model.audible();
        ensure!(audible >= clock, "audio clock regressed at {secs}s");
        let player = &app.model.song.as_ref().context("lost sample")?.player;
        if !app.model.layout_busy() {
            ensure!(player.view().field() == view.kind(), "wrong view at {secs}s");
            ready = true;
        }
        let transport = player.transport();
        let head = transport.position(audible);
        if let Some(prior) = previous {
            stats.laps += case
                .check_progress(prior, head, audible - clock)
                .with_context(|| format!("playback at {secs}s"))?;
        } else {
            // Reading before the anchor gives the exact requested start, independent of output delay.
            let at = transport.position(0.0).position;
            ensure!((at - anchor).abs() < 1e-8, "unexpected seek to {at}s");
            stats.laps += head.laps;
        }
        clock = audible;
        ensure!(
            (case.start..case.stop).contains(&head.position),
            "outside loop at {secs}s"
        );
        previous = Some(head);
        stats.frames += 1;
        // D839: Hold particles are emitted on real updates. Feed the independent stage the
        // same timestamps, not just the sparse monitor frames. No geometry or clocks are shared.
        let scene = &app.ui.scene;
        let visual = scene.drawn_visual.context("missing live stage position")?;
        let area = stage(app)?;
        let field = player.view().field();
        if direct.view().field() != field {
            direct.switch(field)?;
        }
        reference.draw(
            direct,
            visual,
            [area.w.into(), area.h.into()],
            app.model.settings.active_layers(),
        );
        ensure!(
            reference == scene.stage,
            "different direct draw at {secs}s on {field:?} at {visual}"
        );
        if let Some(stamp) = scene.stage_time {
            ensure!(stamp.visual == visual, "performance monitor sampled another frame");
            stats.verified += 1;
            stats.ring += u64::from(field == Field::Ring.kind());
            if let Some(lead) = app.model.audio_reading.and_then(|sample| sample.lead_ms) {
                ensure!(
                    lead <= f64::from(case.offset_ms) + 0.1,
                    "unexpected visual lead at {secs}s"
                );
                stats.lead_sum += lead;
                stats.observed += 1;
                stats.samples += 1;
            }
        }
        stats.slowest = stats.slowest.max(now.elapsed().as_secs_f64() * 1_000.0);
        if secs >= next {
            stats.report(app, secs)?;
            next += 30.0;
        }
        thread::sleep(Duration::from_secs_f64(1.0 / f64::from(case.fps)).saturating_sub(now.elapsed()));
    }
    ensure!(ready && stats.switches > 0, "seek or view switch incomplete");
    ensure!(
        stats.ring > 0 && stats.ring < stats.verified && stats.samples > 0,
        "missing a view or paired audio and video samples"
    );
    ensure!(stats.laps > 0, "no loop completed");
    let segment = app
        .model
        .sync_history
        .report()
        .context("missing post-seek measurements")?;
    let span = post_seek.context("no seek")?.elapsed().as_secs_f64();
    ensure!(segment.span_seconds <= span, "pre-seek measurements included");
    stats.report(app, start.elapsed().as_secs_f64())?;
    Ok(restart)
}

#[derive(Default)]
struct Measurements {
    rate: Option<u32>,
    frames: u64,
    verified: u64,
    ring: u64,
    switches: u64,
    laps: u64,
    slowest: f64,
    lead_sum: f64,
    observed: u32,
    samples: u64,
}

impl Measurements {
    fn report(&mut self, app: &App, secs: f64) -> Result<()> {
        let audio = app.model.frame_audio(None, Instant::now()).context("no audio output")?;
        ensure!(
            audio.rate == *self.rate.get_or_insert(audio.rate),
            "output rate changed during playback"
        );
        let resident = memory_stats::memory_stats().map(|s| s.physical_mem);
        let lead = (self.observed > 0).then(|| self.lead_sum / f64::from(self.observed));
        println!(
            "{secs:.2}s frames={} direct={} ring={} paired={} laps={} switches={} rate={} callback={:?} \
             mixer={} backend={} rss_bytes={resident:?} slowest_ms={:.2} interval_lead_ms={lead:?}",
            self.frames,
            self.verified,
            self.ring,
            self.samples,
            self.laps,
            self.switches,
            audio.rate,
            audio.callback,
            audio.underruns.mixer,
            audio.underruns.backend,
            self.slowest
        );
        self.lead_sum = 0.0;
        self.observed = 0;
        Ok(())
    }
}
