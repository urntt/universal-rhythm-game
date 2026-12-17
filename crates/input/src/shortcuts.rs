//! Shortcuts and gestures for the app's interface, per scene, as VISION's interaction settings list them (D159).
//!
//! A [`Shortcuts`] binds each [`Trigger`] (a key with modifiers, a gamepad button or a touch gesture) to one
//! [`Command`] in one [`Scene`]. [`Shortcuts::defaults`] gives every scene something on the keyboard, the gamepad
//! and, where it makes sense, the touch screen. [`check`] finds what VISION asks to prevent: two commands on one
//! trigger in a scene, a device that cannot move around the whole interface on its own, gestures during play other
//! than pausing, and play-scene keys that the play bindings already use.
//!
//! Arcade controllers show up to the system as a keyboard or a gamepad, so they use those triggers.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Bindings;

/// Where a shortcut applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scene {
    /// Moving around the interface: the song list, settings and dialogs.
    Navigation,
    /// The chart preview.
    Preview,
    /// The chart editor.
    Editor,
    /// A run being played, where only pausing is bound besides the play keys.
    Play,
}

/// What a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Move the focus up.
    FocusUp,
    /// Move the focus down.
    FocusDown,
    /// Move the focus left.
    FocusLeft,
    /// Move the focus right.
    FocusRight,
    /// Use the focused item.
    Confirm,
    /// Go back or close.
    Back,
    /// Go to the next page or tab.
    NextPage,
    /// Go to the previous page or tab.
    PreviousPage,
    /// Open or close the menu.
    Menu,
    /// Show or hide the playback controls.
    ToggleControls,
    /// Play or pause.
    PlayPause,
    /// Skip forward.
    Forward,
    /// Skip back.
    Rewind,
    /// Move one frame forward.
    NextFrame,
    /// Move one frame back.
    PreviousFrame,
    /// Play faster.
    Faster,
    /// Play slower.
    Slower,
    /// Turn the volume up.
    VolumeUp,
    /// Turn the volume down.
    VolumeDown,
    /// Zoom the timeline or canvas in.
    ZoomIn,
    /// Zoom the timeline or canvas out.
    ZoomOut,
    /// Set the start of the A–B loop.
    SetA,
    /// Set the end of the A–B loop.
    SetB,
    /// Enter or leave full screen.
    Fullscreen,
    /// Undo.
    Undo,
    /// Redo.
    Redo,
    /// Save.
    Save,
    /// Play the chart from here to test it.
    TestPlay,
    /// Open the context menu.
    ContextMenu,
    /// Pause the run.
    Pause,
}

/// The commands every device has to reach on its own, so that one device can move around the whole interface.
pub const NAVIGATION: [Command; 7] = [
    Command::FocusUp,
    Command::FocusDown,
    Command::FocusLeft,
    Command::FocusRight,
    Command::Confirm,
    Command::Back,
    Command::Menu,
];

/// A key held with the key that triggers a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    /// Command on Apple systems and Control elsewhere, so that one binding follows each system's habit.
    Primary,
    /// Shift.
    Shift,
    /// Alt, or Option on Apple systems.
    Alt,
}

/// A touch gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gesture {
    /// One tap.
    Tap,
    /// Two quick taps.
    DoubleTap,
    /// A press held in place.
    LongPress,
    /// A swipe to the left.
    SwipeLeft,
    /// A swipe to the right.
    SwipeRight,
    /// A swipe up.
    SwipeUp,
    /// A swipe down.
    SwipeDown,
    /// Two fingers moving together.
    PinchIn,
    /// Two fingers moving apart.
    PinchOut,
    /// A tap with two fingers.
    TwoFingerTap,
    /// A tap with three fingers.
    ThreeFingerTap,
}

/// The kind of device a trigger comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    /// A keyboard, or an arcade controller that acts as one.
    Keyboard,
    /// A gamepad, or an arcade controller that acts as one.
    Gamepad,
    /// A touch screen.
    Touch,
}

/// What sets a shortcut off.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "device")]
pub enum Trigger {
    /// A physical key, as `KeyboardEvent.code` names it, with the modifiers held.
    Keyboard {
        /// The physical key.
        code: String,
        /// The modifiers held.
        #[serde(default)]
        modifiers: BTreeSet<Modifier>,
    },
    /// A gamepad button by its place in the standard gamepad layout: `a`, `b`, `x`, `y` (bottom, right, left and top
    /// face buttons), `lb`, `rb`, `lt`, `rt`, `back`, `start`, `ls`, `rs`, `up`, `down`, `left`, `right` and `home`.
    Gamepad {
        /// The button.
        button: String,
    },
    /// A touch gesture.
    Touch {
        /// The gesture.
        gesture: Gesture,
    },
}

impl Trigger {
    /// A key without modifiers.
    pub fn key(code: &str) -> Self {
        Self::Keyboard {
            code: code.to_owned(),
            modifiers: BTreeSet::new(),
        }
    }

    /// A key with modifiers.
    pub fn chord(code: &str, modifiers: &[Modifier]) -> Self {
        Self::Keyboard {
            code: code.to_owned(),
            modifiers: modifiers.iter().copied().collect(),
        }
    }

    /// A gamepad button.
    pub fn button(button: &str) -> Self {
        Self::Gamepad {
            button: button.to_owned(),
        }
    }

    /// A touch gesture.
    pub fn gesture(gesture: Gesture) -> Self {
        Self::Touch { gesture }
    }

    /// The kind of device it comes from.
    pub fn device(&self) -> Device {
        match self {
            Self::Keyboard { .. } => Device::Keyboard,
            Self::Gamepad { .. } => Device::Gamepad,
            Self::Touch { .. } => Device::Touch,
        }
    }
}

/// One trigger and what it does in one scene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    /// Where it applies.
    pub scene: Scene,
    /// What sets it off.
    pub trigger: Trigger,
    /// What it does.
    pub command: Command,
}

/// Every shortcut, as a preset to save, switch, import and export.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shortcuts {
    list: Vec<Shortcut>,
}

impl Shortcuts {
    /// Shortcuts from a saved list, kept as they are so that [`check`] can report conflicts in it.
    pub fn from_list(list: Vec<Shortcut>) -> Self {
        Self { list }
    }

    /// The shortcuts in order.
    pub fn list(&self) -> &[Shortcut] {
        &self.list
    }

    /// The command `trigger` sets off in `scene`: the first bound, if there are conflicts.
    pub fn command(&self, scene: Scene, trigger: &Trigger) -> Option<Command> {
        self.list
            .iter()
            .find(|shortcut| shortcut.scene == scene && shortcut.trigger == *trigger)
            .map(|shortcut| shortcut.command)
    }

    /// The triggers of `command` in `scene`.
    pub fn triggers(&self, scene: Scene, command: Command) -> Vec<&Trigger> {
        self.list
            .iter()
            .filter(|shortcut| shortcut.scene == scene && shortcut.command == command)
            .map(|shortcut| &shortcut.trigger)
            .collect()
    }

    /// Binds `trigger` to `command` in `scene`, replacing what it did there. Returns the command it replaced.
    pub fn bind(&mut self, scene: Scene, trigger: Trigger, command: Command) -> Option<Command> {
        let old = self.unbind(scene, &trigger);
        self.list.push(Shortcut {
            scene,
            trigger,
            command,
        });
        old
    }

    /// Removes what `trigger` does in `scene`. Returns the command it did.
    pub fn unbind(&mut self, scene: Scene, trigger: &Trigger) -> Option<Command> {
        let index = self
            .list
            .iter()
            .position(|shortcut| shortcut.scene == scene && shortcut.trigger == *trigger)?;
        Some(self.list.remove(index).command)
    }

    /// The default shortcuts.
    pub fn defaults() -> Self {
        use Command as C;
        use Gesture as G;
        use Modifier::{Primary, Shift};
        let mut list = Vec::new();
        let mut add = |scene, trigger, command| {
            list.push(Shortcut {
                scene,
                trigger,
                command,
            })
        };
        let navigation = [
            ("ArrowUp", "up", C::FocusUp),
            ("ArrowDown", "down", C::FocusDown),
            ("ArrowLeft", "left", C::FocusLeft),
            ("ArrowRight", "right", C::FocusRight),
            ("Enter", "a", C::Confirm),
            ("Escape", "b", C::Back),
            ("PageDown", "rb", C::NextPage),
            ("PageUp", "lb", C::PreviousPage),
            ("KeyM", "start", C::Menu),
        ];
        for (key, button, command) in navigation {
            add(Scene::Navigation, Trigger::key(key), command);
            add(Scene::Navigation, Trigger::button(button), command);
        }
        add(Scene::Navigation, Trigger::gesture(G::SwipeRight), C::Back);

        let preview = [
            (Some("Space"), Some("a"), C::PlayPause),
            (Some("ArrowRight"), Some("right"), C::Forward),
            (Some("ArrowLeft"), Some("left"), C::Rewind),
            (Some("Period"), Some("rb"), C::NextFrame),
            (Some("Comma"), Some("lb"), C::PreviousFrame),
            (Some("BracketRight"), Some("rt"), C::Faster),
            (Some("BracketLeft"), Some("lt"), C::Slower),
            (Some("ArrowUp"), Some("up"), C::VolumeUp),
            (Some("ArrowDown"), Some("down"), C::VolumeDown),
            (Some("Equal"), None, C::ZoomIn),
            (Some("Minus"), None, C::ZoomOut),
            (Some("KeyA"), Some("x"), C::SetA),
            (Some("KeyB"), Some("y"), C::SetB),
            (Some("KeyF"), None, C::Fullscreen),
            (Some("KeyH"), Some("back"), C::ToggleControls),
            (Some("Escape"), Some("b"), C::Back),
        ];
        for (key, button, command) in preview {
            if let Some(key) = key {
                add(Scene::Preview, Trigger::key(key), command);
            }
            if let Some(button) = button {
                add(Scene::Preview, Trigger::button(button), command);
            }
        }
        for (gesture, command) in [
            (G::Tap, C::ToggleControls),
            (G::DoubleTap, C::PlayPause),
            (G::PinchOut, C::ZoomIn),
            (G::PinchIn, C::ZoomOut),
        ] {
            add(Scene::Preview, Trigger::gesture(gesture), command);
        }

        let editor = [
            (Trigger::chord("KeyZ", &[Primary]), C::Undo),
            (Trigger::chord("KeyZ", &[Primary, Shift]), C::Redo),
            (Trigger::chord("KeyY", &[Primary]), C::Redo),
            (Trigger::chord("KeyS", &[Primary]), C::Save),
            (Trigger::key("F5"), C::TestPlay),
            (Trigger::chord("F10", &[Shift]), C::ContextMenu),
            (Trigger::key("Space"), C::PlayPause),
            (Trigger::key("Equal"), C::ZoomIn),
            (Trigger::key("Minus"), C::ZoomOut),
            (Trigger::key("Escape"), C::Back),
            (Trigger::gesture(G::TwoFingerTap), C::Undo),
            (Trigger::gesture(G::ThreeFingerTap), C::Redo),
            (Trigger::gesture(G::LongPress), C::ContextMenu),
            (Trigger::gesture(G::PinchOut), C::ZoomIn),
            (Trigger::gesture(G::PinchIn), C::ZoomOut),
        ];
        for (trigger, command) in editor {
            add(Scene::Editor, trigger, command);
        }

        add(Scene::Play, Trigger::button("start"), C::Pause);
        Self { list }
    }
}

/// What [`check`] finds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// One trigger sets off two commands in one scene.
    Conflict {
        /// The scene.
        scene: Scene,
        /// The trigger.
        trigger: Trigger,
        /// The commands, in the order they were bound.
        commands: Vec<Command>,
    },
    /// A device has no trigger for a command it needs to move around the interface on its own.
    Unreachable {
        /// The device.
        device: Device,
        /// The command.
        command: Command,
    },
    /// A gesture during play does something other than pausing, so it could get in the way of the notes.
    GestureInPlay {
        /// The gesture.
        gesture: Gesture,
        /// What it does.
        command: Command,
    },
    /// A play-scene key is also a play key, so pressing it would do both.
    TakenByPlay {
        /// The physical key.
        code: String,
    },
}

/// What would make the shortcuts confusing or leave a device stuck, with `play` the keys bound for playing. The
/// keyboard and the gamepad each have to reach every [`NAVIGATION`] command; the touch screen can tap what it sees.
pub fn check(shortcuts: &Shortcuts, play: &Bindings) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut bound: BTreeMap<(Scene, &Trigger), Vec<Command>> = BTreeMap::new();
    for shortcut in &shortcuts.list {
        let commands = bound.entry((shortcut.scene, &shortcut.trigger)).or_default();
        if !commands.contains(&shortcut.command) {
            commands.push(shortcut.command);
        }
    }
    for ((scene, trigger), commands) in &bound {
        if commands.len() > 1 {
            problems.push(Problem::Conflict {
                scene: *scene,
                trigger: (*trigger).clone(),
                commands: commands.clone(),
            });
        }
    }
    for device in [Device::Keyboard, Device::Gamepad] {
        for command in NAVIGATION {
            let reachable = shortcuts
                .triggers(Scene::Navigation, command)
                .iter()
                .any(|trigger| trigger.device() == device);
            if !reachable {
                problems.push(Problem::Unreachable { device, command });
            }
        }
    }
    for shortcut in shortcuts.list.iter().filter(|shortcut| shortcut.scene == Scene::Play) {
        match &shortcut.trigger {
            Trigger::Touch { gesture } if shortcut.command != Command::Pause => {
                problems.push(Problem::GestureInPlay {
                    gesture: *gesture,
                    command: shortcut.command,
                });
            }
            Trigger::Keyboard { code, modifiers } if modifiers.is_empty() && play.action(code).is_some() => {
                problems.push(Problem::TakenByPlay { code: code.clone() });
            }
            _ => {}
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_reach_everything_without_conflicts() {
        let shortcuts = Shortcuts::defaults();
        assert_eq!(check(&shortcuts, &Bindings::ring_letters()), []);
        assert_eq!(
            shortcuts.command(Scene::Editor, &Trigger::chord("KeyZ", &[Modifier::Primary])),
            Some(Command::Undo)
        );
        assert_eq!(
            shortcuts.command(Scene::Navigation, &Trigger::button("b")),
            Some(Command::Back)
        );
        assert_eq!(shortcuts.command(Scene::Preview, &Trigger::key("KeyZ")), None);
    }

    #[test]
    fn rebinding_replaces_what_a_trigger_did() {
        let mut shortcuts = Shortcuts::defaults();
        assert_eq!(
            shortcuts.bind(Scene::Navigation, Trigger::key("KeyM"), Command::Back),
            Some(Command::Menu)
        );
        assert_eq!(
            check(&shortcuts, &Bindings::new()),
            [Problem::Unreachable {
                device: Device::Keyboard,
                command: Command::Menu
            }]
        );
        assert_eq!(
            shortcuts.unbind(Scene::Navigation, &Trigger::key("KeyM")),
            Some(Command::Back)
        );
    }

    #[test]
    fn checks_find_conflicts_gestures_in_play_and_play_keys() {
        let list = vec![
            Shortcut {
                scene: Scene::Preview,
                trigger: Trigger::key("KeyQ"),
                command: Command::Faster,
            },
            Shortcut {
                scene: Scene::Preview,
                trigger: Trigger::key("KeyQ"),
                command: Command::Slower,
            },
            Shortcut {
                scene: Scene::Play,
                trigger: Trigger::gesture(Gesture::SwipeDown),
                command: Command::Back,
            },
            Shortcut {
                scene: Scene::Play,
                trigger: Trigger::gesture(Gesture::ThreeFingerTap),
                command: Command::Pause,
            },
            Shortcut {
                scene: Scene::Play,
                trigger: Trigger::key("KeyD"),
                command: Command::Pause,
            },
        ];
        let problems = check(&Shortcuts::from_list(list), &Bindings::ring_letters());
        assert_eq!(
            problems[0],
            Problem::Conflict {
                scene: Scene::Preview,
                trigger: Trigger::key("KeyQ"),
                commands: vec![Command::Faster, Command::Slower]
            }
        );
        assert_eq!(problems.len(), 1 + 14 + 2);
        assert!(problems.contains(&Problem::GestureInPlay {
            gesture: Gesture::SwipeDown,
            command: Command::Back
        }));
        assert_eq!(problems.last(), Some(&Problem::TakenByPlay { code: "KeyD".into() }));
    }

    #[test]
    fn shortcuts_read_as_json() {
        let shortcuts: Shortcuts = serde_json::from_str(
            r#"[{"scene": "editor", "trigger": {"device": "keyboard", "code": "KeyS", "modifiers": ["primary"]},
                 "command": "save"},
                {"scene": "play", "trigger": {"device": "touch", "gesture": "two_finger_tap"}, "command": "pause"}]"#,
        )
        .unwrap();
        assert_eq!(shortcuts.list().len(), 2);
        assert_eq!(
            serde_json::to_string(&Trigger::button("a")).unwrap(),
            r#"{"device":"gamepad","button":"a"}"#
        );
    }
}
