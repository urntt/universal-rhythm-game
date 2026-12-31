//! Send the player controls to a real ALSA stream and optionally compare both channels digitally.

use super::*;
use crate::model::Setting;

#[path = "../../../../../../tests/support/wav.rs"]
mod wav;

// The opposite channels cancel on downmix, leaving only the two centered synthesized cues.
fn track() -> Vec<u8> {
    const RATE: u32 = 48_000;
    const FRAMES: u32 = RATE * 5;
    let tone = (0..FRAMES).flat_map(|frame| {
        let phase = f64::from(frame) * std::f64::consts::TAU * 1000.0 / f64::from(RATE);
        let sample = (8192.0 * phase.sin()).round() as i16;
        [sample, -sample]
    });
    wav::pcm16(RATE, 2, tone)
}

fn exercise(root: &Path) -> Result<()> {
    let _server = private::Server::start()?;
    let chart = root.join("maidata.txt");
    let music = root.join("track.wav");
    let notes = "1,2,3,4,5,6,7,8,".repeat(5);
    std::fs::write(&chart, format!("&first=0\n&inote_5=(120){{16}}{notes}E\n"))?;
    std::fs::write(&music, track())?;
    let mut options = Options::try_parse_from(["urg-player", "--language", "en"])?;
    options.data_dir = Some(root.join("profile"));
    let mut model = Model::load(&options)?;
    model.open_and_wait(&[chart, music])?;
    ensure!(
        model.song.as_ref().is_some_and(|s| s.audio.is_some()),
        "test music unavailable"
    );
    with_monitors(&["--levels"], || {
        let mut previous = 0.0;
        let deadline = Instant::now() + TIMEOUT;
        let mixes = [
            [1.0, 0.5, 0.0],
            [0.25, 0.0, 0.5],
            [0.5, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.75, 0.5, 0.0],
        ];
        for (index, levels) in mixes.into_iter().enumerate() {
            let before = position(&model)?;
            for (key, gain) in [Setting::Music, Setting::Hits, Setting::Guide].into_iter().zip(levels) {
                model.apply(Action::Adjust(key), false, Some(gain))?;
            }
            if index == 0 {
                model.apply(Action::Toggle, false, None)?;
            }
            println!("Mix {levels:?} requested at {before:.4}s");
            while previous < 0.65 * (index + 1) as f64 {
                model.poll();
                let at = position(&model)?;
                ensure!(
                    model.live_output().is_some() && model.is_playing(),
                    "volume change stopped playback"
                );
                ensure!(
                    at >= previous && Instant::now() < deadline,
                    "audio clock stalled or reversed"
                );
                previous = at;
                thread::sleep(private::POLL);
            }
        }
        println!("{}", model.sound_status());
        model.apply(Action::Toggle, false, None)?;
        ensure!(!model.is_playing(), "pause failed");
        Ok(())
    })
}

#[test]
#[ignore = "requires pulseaudio and libasound2-plugins, checks the private mix while moving the faders"]
fn changing_volume_keeps_the_clock_and_the_other_layers_live() -> Result<()> {
    private::isolated(
        "outputs::tests::levels::changing_volume_keeps_the_clock_and_the_other_layers_live",
        exercise,
    )
}
