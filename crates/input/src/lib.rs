//! Keyboard bindings for Universal Rhythm Game, for VISION's keyboard modes: which physical key plays which ring
//! key or zone, and which pauses or retries.
//!
//! Keys are named by the physical key, as the web's `KeyboardEvent.code` names them (`KeyW`, `Numpad8`, `Space`),
//! so a binding stays on the same place of the keyboard whatever its layout. A [`Bindings`] maps each key to one
//! [`Action`]; several keys may share an action, which the judges count as separate fingers. [`Bindings::check`]
//! finds what would make a chart unplayable, such as a ring key with no key bound.
//!
//! A [`Keyboard`] turns the host's key events into actions: it drops the repeats the system sends while a key is
//! held, since a held key is not a new press, and [`Keyboard::release_all`] lets go of every key when the window
//! loses focus, so that no hold stays down without a key.
//!
//! [`focus`] moves the keyboard and gamepad focus between controls and lists them in reading order.
//!
//! [`shortcuts`] binds keys, gamepad buttons and touch gestures to interface commands per scene, and checks them.
//!
//! [`touch`] corrects where touches land and how far judgment areas reach, per device, and fits the correction to
//! targets the player touched.
//!
//! ```
//! use urg_input::{Action, Bindings, Keyboard};
//!
//! let bindings = Bindings::ring_letters();
//! let mut keyboard = Keyboard::new();
//! assert_eq!(keyboard.press(&bindings, "KeyD"), Some(Action::Ring { key: 3 }));
//! // The system repeats the held key: not a new press.
//! assert_eq!(keyboard.press(&bindings, "KeyD"), None);
//! assert_eq!(keyboard.release("KeyD"), Some(Action::Ring { key: 3 }));
//! ```

pub mod focus;
pub mod shortcuts;
pub mod touch;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The most zones a zone binding can name, as the falling judge's zone mode takes them.
pub const MAX_ZONES: u16 = 16;

/// The most zones [`Bindings::zones`] binds.
pub const MAX_PRESET_ZONES: u16 = 9;

/// What a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum Action {
    /// Plays a ring key, 1 to 8 clockwise from the top right.
    Ring {
        /// The ring key.
        key: u8,
    },
    /// Plays a zone of the zone mode, counted from 0 at the left.
    Zone {
        /// The zone.
        zone: u16,
    },
    /// Plays in the full-screen key mode, where any key hits the earliest note.
    Any,
    /// Pauses or resumes.
    Pause,
    /// Starts the run again.
    Retry,
}

/// One key and what it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    /// The physical key, as `KeyboardEvent.code` names it.
    pub code: String,
    /// What it does.
    #[serde(flatten)]
    pub action: Action,
}

/// What [`Bindings::check`] finds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// A ring binding names a key outside 1 to 8.
    #[error("the key `{code}` plays ring key {key}, which is not between 1 and 8")]
    NoSuchRingKey {
        /// The physical key.
        code: String,
        /// The ring key it names.
        key: u8,
    },
    /// A zone binding names a zone past the most zones.
    #[error("the key `{code}` plays zone {zone}, past the last zone")]
    NoSuchZone {
        /// The physical key.
        code: String,
        /// The zone it names.
        zone: u16,
    },
    /// A ring key has no physical key, so its notes cannot be played.
    #[error("no key plays ring key {key}")]
    RingKeyUnbound {
        /// The ring key.
        key: u8,
    },
    /// A zone below the highest bound zone has no physical key.
    #[error("no key plays zone {zone}")]
    ZoneUnbound {
        /// The zone.
        zone: u16,
    },
}

/// Every key binding, one action to a key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bindings {
    list: Vec<Binding>,
}

impl Bindings {
    /// No bindings.
    pub const fn new() -> Self {
        Self { list: Vec::new() }
    }

    /// Bindings from a saved list. A key that appears more than once keeps its last action.
    pub fn from_list(list: Vec<Binding>) -> Self {
        let mut bindings = Self::new();
        for binding in list {
            bindings.bind(&binding.code, binding.action);
        }
        bindings
    }

    /// The ring keys on the letters around `S`, in ring order from the top right: `W E D C X Z A Q`, the layout
    /// common among maimai simulators, with `Escape` to pause and the backquote to retry.
    pub fn ring_letters() -> Self {
        Self::ring(["KeyW", "KeyE", "KeyD", "KeyC", "KeyX", "KeyZ", "KeyA", "KeyQ"])
    }

    /// The ring keys on the number pad around `5`, in ring order from the top right: `8 9 6 3 2 1 4 7`, with
    /// `Escape` to pause and the backquote to retry.
    pub fn ring_numpad() -> Self {
        Self::ring([
            "Numpad8", "Numpad9", "Numpad6", "Numpad3", "Numpad2", "Numpad1", "Numpad4", "Numpad7",
        ])
    }

    fn ring(codes: [&str; 8]) -> Self {
        let mut bindings = Self::with_controls();
        for (key, code) in (1..=8).zip(codes) {
            bindings.bind(code, Action::Ring { key });
        }
        bindings
    }

    /// `count` zones, at most [`MAX_PRESET_ZONES`], on the home row from the middle out, left to right: `F J` for
    /// two, `D F J K` for four, `A S D F J K L ;` for eight, with the space bar in the middle for an odd count. With
    /// `Escape` to pause and the backquote to retry. More zones than the preset has are bound by the player.
    pub fn zones(count: u16) -> Self {
        const LEFT: [&str; 4] = ["KeyF", "KeyD", "KeyS", "KeyA"];
        const RIGHT: [&str; 4] = ["KeyJ", "KeyK", "KeyL", "Semicolon"];
        let count = usize::from(count.min(MAX_PRESET_ZONES));
        let side = count / 2;
        let mut codes: Vec<&str> = LEFT[..side].iter().rev().copied().collect();
        if count % 2 == 1 {
            codes.push("Space");
        }
        codes.extend(&RIGHT[..side]);
        let mut bindings = Self::with_controls();
        for (zone, code) in (0..).zip(codes) {
            bindings.bind(code, Action::Zone { zone });
        }
        bindings
    }

    /// The space bar and the letters `D F J K` for the full-screen key mode, with `Escape` to pause and the
    /// backquote to retry.
    pub fn full_screen() -> Self {
        let mut bindings = Self::with_controls();
        for code in ["Space", "KeyD", "KeyF", "KeyJ", "KeyK"] {
            bindings.bind(code, Action::Any);
        }
        bindings
    }

    fn with_controls() -> Self {
        let mut bindings = Self::new();
        bindings.bind("Escape", Action::Pause);
        bindings.bind("Backquote", Action::Retry);
        bindings
    }

    /// Every binding, in the order the keys were first bound.
    pub fn list(&self) -> &[Binding] {
        &self.list
    }

    /// What `code` does, if anything.
    pub fn action(&self, code: &str) -> Option<Action> {
        self.list
            .iter()
            .find(|binding| binding.code == code)
            .map(|binding| binding.action)
    }

    /// The keys that do `action`, in the order they were bound.
    pub fn keys_for(&self, action: Action) -> Vec<&str> {
        self.list
            .iter()
            .filter(|binding| binding.action == action)
            .map(|binding| binding.code.as_str())
            .collect()
    }

    /// Binds `code` to `action`, and returns what it did before.
    pub fn bind(&mut self, code: &str, action: Action) -> Option<Action> {
        if let Some(binding) = self.list.iter_mut().find(|binding| binding.code == code) {
            return Some(std::mem::replace(&mut binding.action, action));
        }
        self.list.push(Binding {
            code: code.to_owned(),
            action,
        });
        None
    }

    /// Takes the binding off `code`, and returns what it did.
    pub fn unbind(&mut self, code: &str) -> Option<Action> {
        let index = self.list.iter().position(|binding| binding.code == code)?;
        Some(self.list.remove(index).action)
    }

    /// What would make a chart unplayable with these bindings: ring keys and zones that do not exist, and, when any
    /// ring key or zone is bound, the ring keys or the lower zones with no key. Empty when the bindings are fine.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut ring = BTreeSet::new();
        let mut zones = BTreeSet::new();
        for binding in &self.list {
            match binding.action {
                Action::Ring { key } if !(1..=8).contains(&key) => problems.push(Problem::NoSuchRingKey {
                    code: binding.code.clone(),
                    key,
                }),
                Action::Ring { key } => {
                    ring.insert(key);
                }
                Action::Zone { zone } if zone >= MAX_ZONES => problems.push(Problem::NoSuchZone {
                    code: binding.code.clone(),
                    zone,
                }),
                Action::Zone { zone } => {
                    zones.insert(zone);
                }
                Action::Any | Action::Pause | Action::Retry => {}
            }
        }
        if !ring.is_empty() {
            problems.extend(
                (1..=8)
                    .filter(|key| !ring.contains(key))
                    .map(|key| Problem::RingKeyUnbound { key }),
            );
        }
        if let Some(&last) = zones.last() {
            problems.extend(
                (0..last)
                    .filter(|zone| !zones.contains(zone))
                    .map(|zone| Problem::ZoneUnbound { zone }),
            );
        }
        problems
    }
}

/// Which keys are down, for turning key events into actions. Each key keeps the action it pressed, so that a key
/// bound to something else while it is held still lets go of what it pressed (D363).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Keyboard {
    down: BTreeMap<String, Option<Action>>,
}

impl Keyboard {
    /// No key down.
    pub const fn new() -> Self {
        Self { down: BTreeMap::new() }
    }

    /// A press of `code`: the action of a key that was up, or `None` for a key the system repeats while it is held
    /// and for a key with no binding.
    pub fn press(&mut self, bindings: &Bindings, code: &str) -> Option<Action> {
        if self.down.contains_key(code) {
            return None;
        }
        let action = bindings.action(code);
        self.down.insert(code.to_owned(), action);
        action
    }

    /// A release of `code`: the action the key pressed when it went down, or `None` for a key that was not down or
    /// pressed nothing.
    pub fn release(&mut self, code: &str) -> Option<Action> {
        self.down.remove(code).flatten()
    }

    /// Lets go of every key, as when the window loses focus and stops sending key releases, and returns the
    /// action each one that was down pressed.
    pub fn release_all(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.down).into_values().flatten().collect()
    }

    /// Whether `code` is down.
    pub fn is_down(&self, code: &str) -> bool {
        self.down.contains_key(code)
    }

    /// The ring keys the keys held down now pressed, each once, for a judge's `hold_keys` when play resumes.
    pub fn ring_keys_down(&self) -> Vec<u8> {
        let keys: BTreeSet<u8> = self
            .down
            .values()
            .filter_map(|action| match action {
                Some(Action::Ring { key }) => Some(*key),
                _ => None,
            })
            .collect();
        keys.into_iter().collect()
    }
}

#[cfg(test)]
mod tests;
