//! Compare live Re:Master frames with direct draws while a private output loops.

mod output;

use std::thread;

use anyhow::ensure;
use urg_client::Player;
use urg_client::audio::Controls;
use urg_client::stage::Stage;
use winit::platform::x11::EventLoopBuilderExtX11;

use self::output::OutputCheck;
use super::*;
use crate::Field;
use crate::private_audio;
use crate::profile::devices::{Buffer, Tuning};

const OUTPUT_RATE: u32 = 44_100;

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
    let case: Case = serde_json::from_str(include_str!("../../../../tests/playback.json"))?;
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
    let output = urg_client::audio::available_outputs()?
        .into_iter()
        .find(|endpoint| !endpoint.is_default)
        .and_then(|endpoint| endpoint.key)
        .context("no private output")?;
    let tuning = Tuning {
        sample_rate: Some(OUTPUT_RATE),
        buffer: Some(Buffer::Fixed(1_024)),
        ..Tuning::default()
    };
    model
        .profile
        .set_tuning(output, tuning, Instant::now())
        .map_err(|_| anyhow::anyhow!("unable to set temporary output options"))?;
    model.settings.preferred_output = Some(output);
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
    let mut paused = player.for_difficulty(&case.chart)?;
    paused.switch(Field::Lines.kind())?;
    paused.switch(Field::Ring.kind())?;
    let mut app = App::new(model, [960, 640]);
    let attrs = Window::default_attributes()
        .with_visible(false)
        .with_inner_size(LogicalSize::new(960, 640));
    app.attach(Arc::new(events.create_window(attrs)?))?;
    ensure!(app.paint()?, "initial presentation failed");
    let mut check = OutputCheck::open()?;
    app.model.apply(Action::Toggle, false, None)?;
    ensure!(
        app.model.live_output().and_then(|e| e.key) == Some(output),
        "unexpected output"
    );
    println!("Playback on {} for {limit}s at {}x", app.model.backend, case.rate);
    check.trigger("start")?;
    exercise(&mut app, &case, &mut paused, limit, &mut check)?;
    ensure!(
        app.model.live_output().and_then(|e| e.key) == Some(output),
        "lost output"
    );
    app.model.pause();
    let recent = app.model.outputs.reading(output).context("missing output summary")?;
    ensure!(recent.key == output, "wrong output summary");
    println!(
        "Last queue at backend underrun in frames: {:?}",
        recent.last_underrun_queue
    );
    println!(
        "Frames padded because of mixer underruns: {}",
        recent.mixer_padding_frames
    );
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
        paired.rate == OUTPUT_RATE && paired.queued_ms.is_some() && paired.lead_ms.is_some(),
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
    check.verify(&app, &case)
}

fn exercise(app: &mut App, case: &Case, paused: &mut Player, limit: f64, check: &mut OutputCheck) -> Result<()> {
    let start = Instant::now();
    let step = (limit / 4.0).min(case.switch_seconds);
    let mut switch = step;
    let mut view = Field::Ring;
    let mut ready = true;
    let mut post_seek = None;
    let mut previous: Option<urg_playback::Playhead> = None;
    let mut clock = 0.0;
    let mut stats = Measurements::default();
    let mut next = 0.0;
    let mut reference = Stage::default();
    while start.elapsed().as_secs_f64() < limit {
        let now = Instant::now();
        app.model.poll();
        let secs = start.elapsed().as_secs_f64();
        ensure!(app.model.is_playing(), "unexpected pause at {secs}s");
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
            previous = None;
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
            ensure!(
                (head.laps, head.position) >= (prior.laps, prior.position),
                "playhead regressed at {secs}s"
            );
            let laps = (head.laps - prior.laps) as f64;
            let change = head.position - prior.position + laps * (case.stop - case.start);
            let error = (change - (audible - clock) * case.rate).abs();
            ensure!(error < 1e-6, "clock disagreement of {error}s at {secs}s");
            stats.laps += head.laps - prior.laps;
        } else {
            // Reading before the anchor gives the exact requested start, independent of output delay.
            let at = transport.position(0.0).position;
            let expected = if post_seek.is_some() { case.seek } else { case.start };
            ensure!((at - expected).abs() < 1e-8, "unexpected seek to {at}s");
            stats.laps += head.laps;
        }
        clock = audible;
        ensure!(
            (case.start..case.stop).contains(&head.position),
            "outside loop at {secs}s"
        );
        previous = Some(head);
        stats.frames += 1;
        if let Some(stamp) = app.ui.scene.stage_time {
            let scene = &app.ui.scene;
            let area = scene
                .layers
                .iter()
                .find_map(|layer| match layer {
                    crate::scene::Layer::Stage(r, _) => Some(r),
                    _ => None,
                })
                .context("missing playfield")?;
            let field = player.view().field();
            if paused.view().field() != field {
                paused.switch(field)?;
            }
            paused.seek(0.0, stamp.visual)?;
            let sample = paused.sample(0.0, None, 0.0);
            reference.draw(
                paused,
                sample.visual,
                [area.w.into(), area.h.into()],
                app.model.settings.active_layers(),
            );
            ensure!(reference == scene.stage, "different direct draw at {secs}s");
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
    stats.report(app, start.elapsed().as_secs_f64())
}

#[derive(Default)]
struct Measurements {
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
        ensure!(audio.rate == OUTPUT_RATE, "unexpected sample rate");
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
