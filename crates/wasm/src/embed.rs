//! The attributes of the `<urg-player>` Web Component that other sites embed (D158), as VISION's web embedding
//! describes it.
//!
//! A site writes `<urg-player src="song.urc" gameplay="falling" start="30" controls>`. The component hands its
//! attributes to [`options`], which reads them the way HTML reads attributes: a boolean attribute is on when it is
//! present, whatever its value, and a value that cannot be read is ignored with a [`Warning`] so that the player still
//! shows. Only `src` is required.

use std::collections::BTreeMap;

use serde::Serialize;

/// The tag name of the Web Component.
pub const TAG: &str = "urg-player";

/// What an embedded player does with the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Auto Play shows the chart being played. The default, since most embeds are there to be watched.
    #[default]
    Demo,
    /// The visitor plays with their own input. Judgements show, but no score is saved anywhere.
    Play,
}

/// The options read from the attributes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Options {
    /// The address of the chart file or package, as the page wrote it.
    pub src: String,
    /// The chart in a package, by ID, or the first.
    pub chart: Option<String>,
    /// The play style to show, such as `ring` or `falling`, or the chart's own.
    pub gameplay: Option<String>,
    /// Demo or play.
    pub mode: Mode,
    /// Where playback starts, in song seconds.
    pub start: f64,
    /// Where it stops, in song seconds, or the end of the song.
    pub end: Option<f64>,
    /// The playback rate.
    pub rate: f64,
    /// Whether to start playing as soon as the chart loads. Browsers may only allow this while muted.
    pub autoplay: bool,
    /// Whether to start without sound.
    pub muted: bool,
    /// Whether to play again from `start` after `end`.
    pub is_looping: bool,
    /// Whether to show the built-in controls, as for `<video>`.
    pub controls: bool,
}

/// An attribute that was ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    /// The attribute's name.
    pub attribute: String,
    /// Why, in English for the page's developer.
    pub reason: String,
}

/// The options and the attributes ignored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Embed {
    /// The options, or `None` without `src`.
    pub options: Option<Options>,
    /// The attributes ignored, in name order.
    pub warnings: Vec<Warning>,
}

/// The attributes the component reads.
pub const ATTRIBUTES: [&str; 11] = [
    "autoplay", "chart", "controls", "end", "gameplay", "loop", "mode", "muted", "rate", "src", "start",
];

/// Reads the component's attributes, by name. Names are matched without regard to case, as HTML does.
pub fn options(attributes: &BTreeMap<String, String>) -> Embed {
    let attributes: BTreeMap<String, &str> = attributes
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value.as_str()))
        .collect();
    let mut warnings = Vec::new();
    let mut warn = |attribute: &str, reason: &str| {
        warnings.push(Warning {
            attribute: attribute.to_owned(),
            reason: reason.to_owned(),
        });
    };
    for name in attributes.keys() {
        if !ATTRIBUTES.contains(&name.as_str()) && !name.starts_with("data-") && !is_global(name) {
            warn(name, "not an attribute of urg-player");
        }
    }
    let text = |name: &str| {
        attributes
            .get(name)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let flag = |name: &str| attributes.contains_key(name);
    let seconds = |name: &str, warn: &mut dyn FnMut(&str, &str)| -> Option<f64> {
        let value = text(name)?;
        match value.parse::<f64>() {
            Ok(seconds) if seconds.is_finite() && seconds >= 0.0 => Some(seconds),
            _ => {
                warn(name, "not a number of seconds from 0");
                None
            }
        }
    };
    let start = seconds("start", &mut warn).unwrap_or(0.0);
    let mut end = seconds("end", &mut warn);
    if end.is_some_and(|end| end <= start) {
        warn("end", "not after start");
        end = None;
    }
    let rate = match text("rate").map(|rate| rate.parse::<f64>()) {
        None => 1.0,
        Some(Ok(rate)) if (urg_audio::speed::MIN_RATE..=urg_audio::speed::MAX_RATE).contains(&rate) => rate,
        Some(_) => {
            warn("rate", "not a rate from 0.25 to 4");
            1.0
        }
    };
    let mode = match text("mode").map(|mode| mode.to_ascii_lowercase()).as_deref() {
        None | Some("demo") => Mode::Demo,
        Some("play") => Mode::Play,
        Some(_) => {
            warn("mode", "neither demo nor play");
            Mode::Demo
        }
    };
    let src = text("src");
    if src.is_none() {
        warn("src", "missing, so there is no chart to show");
    }
    warnings.sort_by(|a, b| a.attribute.cmp(&b.attribute));
    Embed {
        options: src.map(|src| Options {
            src,
            chart: text("chart"),
            gameplay: text("gameplay").map(|gameplay| gameplay.to_ascii_lowercase()),
            mode,
            start,
            end,
            rate,
            autoplay: flag("autoplay"),
            muted: flag("muted"),
            is_looping: flag("loop"),
            controls: flag("controls"),
        }),
        warnings,
    }
}

/// Attributes every HTML element takes, which the component leaves to the browser.
fn is_global(name: &str) -> bool {
    name.starts_with("aria-")
        || matches!(
            name,
            "class" | "hidden" | "id" | "lang" | "dir" | "role" | "slot" | "style" | "tabindex" | "title"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pairs: &[(&str, &str)]) -> Embed {
        options(
            &pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn attributes_read_as_html_does() {
        let embed = read(&[
            ("SRC", " song.urc "),
            ("gameplay", "Falling"),
            ("start", "30"),
            ("end", "45.5"),
            ("rate", "0.75"),
            ("controls", ""),
            ("loop", "false"),
            ("class", "wide"),
            ("data-song", "x"),
        ]);
        assert!(embed.warnings.is_empty());
        let options = embed.options.unwrap();
        assert_eq!(options.src, "song.urc");
        assert_eq!(options.gameplay.as_deref(), Some("falling"));
        assert_eq!((options.start, options.end, options.rate), (30.0, Some(45.5), 0.75));
        assert!(options.controls && options.is_looping && !options.autoplay && !options.muted);
        assert_eq!(options.mode, Mode::Demo);
    }

    #[test]
    fn values_that_cannot_be_read_are_ignored_with_a_warning() {
        let embed = read(&[
            ("src", "a.urc"),
            ("start", "-1"),
            ("end", "0"),
            ("rate", "9"),
            ("mode", "edit"),
            ("colour", "red"),
        ]);
        let names: Vec<_> = embed
            .warnings
            .iter()
            .map(|warning| warning.attribute.as_str())
            .collect();
        assert_eq!(names, ["colour", "end", "mode", "rate", "start"]);
        let options = embed.options.unwrap();
        assert_eq!(
            (options.start, options.end, options.rate, options.mode),
            (0.0, None, 1.0, Mode::Demo)
        );
        assert_eq!(
            read(&[("src", "a"), ("mode", "PLAY")]).options.unwrap().mode,
            Mode::Play
        );
    }

    #[test]
    fn a_player_needs_a_source() {
        let embed = read(&[("src", "  ")]);
        assert!(embed.options.is_none());
        assert_eq!(embed.warnings[0].attribute, "src");
    }
}
