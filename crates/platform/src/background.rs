//! What the app does when the player leaves it, as VISION's running in the background and recovering from
//! interruptions describe it.
//!
//! The host reports what happened, an [`Away`] such as the window losing focus or the device locking, or an
//! [`Interruption`] such as a call. [`respond`] says what to do in the current [`Scene`]: pause, save the project,
//! keep the practice range, limit or stop rendering, and whether to pick up again by itself when the player comes
//! back. Resuming after an interruption always resynchronises audio and picture; pausing never affects a personal
//! best, which `urg-gameplay` keeps separately.
//!
//! ```
//! use urg_platform::background::{respond, Away, Rendering, Scene, Settings};
//!
//! let response = respond(Scene::Play, Away::Minimized, &Settings::default());
//! assert!(response.pause && !response.resumes_on_return);
//! assert_eq!(respond(Scene::Menu, Away::Background, &Settings::default()).rendering, Rendering::Limit(10.0));
//! ```

use serde::{Deserialize, Serialize};

/// The background frame rate when the player has not chosen one, in frames per second.
pub const DEFAULT_BACKGROUND_FRAME_RATE: f64 = 10.0;

/// Where the player is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scene {
    /// The main menu, the library or settings.
    Menu,
    /// A chart preview.
    Preview,
    /// Playing a chart for a score.
    Play,
    /// Practice mode.
    Practice,
    /// The chart editor.
    Editor,
}

/// How the player left, from the mildest to the strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Away {
    /// The window lost focus but is still shown.
    FocusLost,
    /// The window was minimised.
    Minimized,
    /// The app went to the background, as on a phone.
    Background,
    /// The device was locked or its screen turned off.
    Locked,
}

/// Something that stops play whatever the settings say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interruption {
    /// A phone call or another app took the audio.
    Call,
    /// The audio device in use was disconnected.
    AudioDeviceLost,
}

/// What the player chose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Whether losing focus counts as leaving.
    pub on_focus_lost: bool,
    /// Whether minimising counts as leaving.
    pub on_minimized: bool,
    /// Whether going to the background counts as leaving.
    pub on_background: bool,
    /// Whether locking the device counts as leaving.
    pub on_locked: bool,
    /// The frame rate to render at while away, or `None` to stop rendering.
    pub frame_rate: Option<f64>,
    /// Whether a chart preview keeps playing while away.
    pub preview_keeps_playing: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on_focus_lost: true,
            on_minimized: true,
            on_background: true,
            on_locked: true,
            frame_rate: Some(DEFAULT_BACKGROUND_FRAME_RATE),
            preview_keeps_playing: false,
        }
    }
}

impl Settings {
    /// Whether `away` counts as leaving.
    pub fn counts(&self, away: Away) -> bool {
        match away {
            Away::FocusLost => self.on_focus_lost,
            Away::Minimized => self.on_minimized,
            Away::Background => self.on_background,
            Away::Locked => self.on_locked,
        }
    }
}

/// How to render while away.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode", content = "frame_rate")]
pub enum Rendering {
    /// As before.
    Unchanged,
    /// At most this many frames per second.
    Limit(f64),
    /// Not at all.
    Stopped,
}

/// What to do.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Response {
    /// Pause playback.
    pub pause: bool,
    /// Keep the practice range for when the player resumes.
    pub keep_practice_range: bool,
    /// Save the editor project.
    pub save_project: bool,
    /// How to render.
    pub rendering: Rendering,
    /// Undo all this by itself when the player comes back. When `false` the player resumes, for play with the
    /// countdown that resuming uses.
    pub resumes_on_return: bool,
    /// Resynchronise audio and picture before playback goes on.
    pub resync: bool,
}

impl Response {
    /// Nothing to do.
    pub const NONE: Response = Response {
        pause: false,
        keep_practice_range: false,
        save_project: false,
        rendering: Rendering::Unchanged,
        resumes_on_return: false,
        resync: false,
    };
}

/// What to do in `scene` when the player leaves by `away`.
pub fn respond(scene: Scene, away: Away, settings: &Settings) -> Response {
    if !settings.counts(away) {
        return Response::NONE;
    }
    // A window that only lost focus is still on screen, so it keeps drawing; anything stronger hides it.
    let rendering = match (away, settings.frame_rate) {
        (Away::FocusLost, _) => Rendering::Unchanged,
        (_, Some(rate)) if rate > 0.0 => Rendering::Limit(rate),
        _ => Rendering::Stopped,
    };
    let pause = match scene {
        Scene::Menu => false,
        Scene::Preview => !settings.preview_keeps_playing,
        Scene::Play | Scene::Practice | Scene::Editor => true,
    };
    Response {
        pause,
        keep_practice_range: scene == Scene::Practice,
        save_project: scene == Scene::Editor,
        rendering,
        resumes_on_return: matches!(scene, Scene::Menu | Scene::Preview),
        resync: pause,
    }
}

/// What to do in `scene` when `interruption` happens: pause anything that plays, whatever the settings say, and
/// resynchronise before going on.
pub fn interrupt(scene: Scene, interruption: Interruption) -> Response {
    let _ = interruption;
    let plays = scene != Scene::Menu;
    Response {
        pause: plays,
        keep_practice_range: scene == Scene::Practice,
        save_project: scene == Scene::Editor,
        rendering: Rendering::Unchanged,
        resumes_on_return: false,
        resync: plays,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_and_practice_pause_and_wait_for_the_player() {
        let settings = Settings::default();
        for away in [Away::FocusLost, Away::Minimized, Away::Background, Away::Locked] {
            let play = respond(Scene::Play, away, &settings);
            assert!(play.pause && play.resync && !play.resumes_on_return && !play.keep_practice_range);
            assert!(respond(Scene::Practice, away, &settings).keep_practice_range);
        }
    }

    #[test]
    fn the_menu_renders_slower_and_picks_up_again() {
        let mut settings = Settings::default();
        let menu = respond(Scene::Menu, Away::Minimized, &settings);
        assert_eq!(menu.rendering, Rendering::Limit(DEFAULT_BACKGROUND_FRAME_RATE));
        assert!(!menu.pause && menu.resumes_on_return);
        assert_eq!(
            respond(Scene::Menu, Away::FocusLost, &settings).rendering,
            Rendering::Unchanged
        );
        settings.frame_rate = None;
        assert_eq!(
            respond(Scene::Menu, Away::Locked, &settings).rendering,
            Rendering::Stopped
        );
        settings.frame_rate = Some(0.0);
        assert_eq!(
            respond(Scene::Menu, Away::Locked, &settings).rendering,
            Rendering::Stopped
        );
    }

    #[test]
    fn a_preview_pauses_unless_the_player_keeps_it_playing() {
        let mut settings = Settings::default();
        assert!(respond(Scene::Preview, Away::Background, &settings).pause);
        settings.preview_keeps_playing = true;
        let preview = respond(Scene::Preview, Away::Background, &settings);
        assert!(!preview.pause && !preview.resync);
    }

    #[test]
    fn the_editor_saves_the_project() {
        let editor = respond(Scene::Editor, Away::Background, &Settings::default());
        assert!(editor.save_project && editor.pause && !editor.resumes_on_return);
    }

    #[test]
    fn leaving_that_does_not_count_changes_nothing() {
        let settings = Settings {
            on_focus_lost: false,
            ..Settings::default()
        };
        assert_eq!(respond(Scene::Play, Away::FocusLost, &settings), Response::NONE);
        assert!(respond(Scene::Play, Away::Minimized, &settings).pause);
    }

    #[test]
    fn interruptions_pause_whatever_the_settings_say() {
        for interruption in [Interruption::Call, Interruption::AudioDeviceLost] {
            let preview = interrupt(Scene::Preview, interruption);
            assert!(preview.pause && preview.resync);
            assert!(!interrupt(Scene::Menu, interruption).pause);
            assert!(interrupt(Scene::Editor, interruption).save_project);
        }
    }

    #[test]
    fn settings_and_responses_use_plain_json() {
        let settings: Settings = serde_json::from_str(r#"{"frame_rate": null}"#).unwrap();
        assert_eq!((settings.frame_rate, settings.on_locked), (None, true));
        let response = respond(Scene::Menu, Away::Locked, &Settings::default());
        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains(r#""rendering":{"mode":"limit","frame_rate":10.0}"#));
    }
}
