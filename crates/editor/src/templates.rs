//! Presentation templates with parameters the charter chooses (D196), as VISION's presentation templates and
//! imported assets describe them.
//!
//! A [`Template`] keeps a piece of chart content, such as an animation, an effect, a group of judgement lines or a
//! whole presentation section, as JSON, together with the [`Param`]s its maker exposed: colours, durations, repeat
//! counts, textures, sounds and the like. Wherever the content should take a parameter, it holds a placeholder
//! object `{"$param": "name"}`. A number placeholder can also scale and shift the value, `{"$param": "beats",
//! "scale": 0.5}`, so a keyframe halfway through an 8-beat animation stays halfway when the duration becomes 16.
//! `{"$literal": …}` keeps what it holds as it is, for content that itself contains such keys.
//!
//! [`Template::instantiate`] checks the values someone chose, fills the rest from the defaults and gives the content
//! with every placeholder replaced. Placeholders only ever replace a whole JSON value; nothing is evaluated.
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use serde_json::json;
//! use urg_editor::templates::Template;
//!
//! let template: Template = serde_json::from_value(json!({
//!     "name": "Chorus spin",
//!     "params": [
//!         {"name": "beats", "label": "Duration", "kind": {"type": "beats", "default": 8}},
//!         {"name": "color", "label": "Line colour", "kind": {"type": "color", "default": "#FFFFFF"}}
//!     ],
//!     "content": {"color": {"$param": "color"}, "keys": [
//!         {"beat": 0, "angle": 0},
//!         {"beat": {"$param": "beats", "scale": 0.5}, "angle": 180},
//!         {"beat": {"$param": "beats"}, "angle": 360}
//!     ]}
//! }))?;
//! assert!(template.check().is_empty());
//!
//! let content = template.instantiate(&BTreeMap::from([("beats".into(), json!(16))]))?;
//! assert_eq!(content["keys"][1]["beat"], json!(8.0));
//! assert_eq!(content["color"], json!("#FFFFFF"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(test)]
mod tests;

/// The newest template format this version reads.
pub const FORMAT: u32 = 1;

/// The key of a placeholder object.
pub const PARAM_KEY: &str = "$param";

/// The key of an object whose value is kept as it is.
pub const LITERAL_KEY: &str = "$literal";

/// The longest parameter name, in characters.
pub const MAX_NAME: usize = 32;

/// What a parameter takes, with its default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Kind {
    /// Any number, optionally within `min` and `max`.
    Number {
        /// The value used when none is chosen.
        default: f64,
        /// The smallest value allowed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        /// The largest value allowed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
    },
    /// A whole number, such as a repeat count, optionally within `min` and `max`.
    Integer {
        /// The value used when none is chosen.
        default: i64,
        /// The smallest value allowed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        /// The largest value allowed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
    },
    /// A duration in beats, above zero.
    Beats {
        /// The value used when none is chosen.
        default: f64,
    },
    /// A colour, `#RRGGBB` or `#RRGGBBAA`.
    Color {
        /// The value used when none is chosen.
        default: String,
    },
    /// An image in the project or template, by path.
    Texture {
        /// The value used when none is chosen.
        default: String,
    },
    /// A sound in the project or template, by path.
    Sound {
        /// The value used when none is chosen.
        default: String,
    },
    /// Any text.
    Text {
        /// The value used when none is chosen.
        default: String,
    },
    /// On or off.
    Toggle {
        /// The value used when none is chosen.
        default: bool,
    },
}

impl Kind {
    /// The default as JSON.
    pub fn default_value(&self) -> Value {
        match self {
            Self::Number { default, .. } | Self::Beats { default } => Value::from(*default),
            Self::Integer { default, .. } => Value::from(*default),
            Self::Color { default } | Self::Texture { default } | Self::Sound { default } | Self::Text { default } => {
                Value::from(default.as_str())
            }
            Self::Toggle { default } => Value::from(*default),
        }
    }

    /// Whether it takes a number, so its placeholders may scale and shift it.
    pub const fn is_numeric(&self) -> bool {
        matches!(self, Self::Number { .. } | Self::Integer { .. } | Self::Beats { .. })
    }

    /// Whether `value` is one this parameter takes.
    pub fn accepts(&self, value: &Value) -> bool {
        let within = |number: f64, min: Option<f64>, max: Option<f64>| {
            number.is_finite() && min.is_none_or(|min| number >= min) && max.is_none_or(|max| number <= max)
        };
        match self {
            Self::Number { min, max, .. } => value.as_f64().is_some_and(|number| within(number, *min, *max)),
            Self::Integer { min, max, .. } => value
                .as_i64()
                .is_some_and(|number| min.is_none_or(|min| number >= min) && max.is_none_or(|max| number <= max)),
            Self::Beats { .. } => value.as_f64().is_some_and(|number| number.is_finite() && number > 0.0),
            Self::Color { .. } => value.as_str().is_some_and(is_color),
            Self::Texture { .. } | Self::Sound { .. } => value.as_str().is_some_and(is_asset_path),
            Self::Text { .. } => value.is_string(),
            Self::Toggle { .. } => value.is_boolean(),
        }
    }
}

/// Whether `text` is `#RRGGBB` or `#RRGGBBAA`.
pub fn is_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|digits| matches!(digits.len(), 6 | 8) && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Whether `path` is a relative path inside the project or template: not empty, with `/` between parts, no part
/// that is empty, `.` or `..`, and no drive or backslash.
pub fn is_asset_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// A value its maker lets others choose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    /// The name placeholders use: lower-case letters, digits and `_`, starting with a letter.
    pub name: String,
    /// What the editor shows.
    #[serde(default)]
    pub label: String,
    /// What it takes, with its default.
    pub kind: Kind,
}

/// A reusable piece of chart content and the values others can choose for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    /// The template format, [`FORMAT`] when written by this version.
    #[serde(default = "default_format")]
    pub format: u32,
    /// The template's name.
    pub name: String,
    /// What it is for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The values others can choose, in the order the editor shows them.
    #[serde(default)]
    pub params: Vec<Param>,
    /// The content, with placeholders.
    pub content: Value,
}

fn default_format() -> u32 {
    FORMAT
}

/// Something wrong with a template as it was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// The template was written by a newer version.
    #[error("template format {format} is newer than this version reads")]
    Newer {
        /// Its format.
        format: u32,
    },
    /// A parameter name is not lower-case letters, digits and `_` starting with a letter, or is too long.
    #[error("`{name}` is not a valid parameter name")]
    BadName {
        /// The name.
        name: String,
    },
    /// Two parameters share a name.
    #[error("parameter `{name}` is defined twice")]
    DuplicateParam {
        /// The name.
        name: String,
    },
    /// A default the parameter itself does not accept, or a minimum above the maximum.
    #[error("parameter `{name}` has a default or range it does not accept")]
    BadDefault {
        /// The name.
        name: String,
    },
    /// The content uses a parameter that is not defined.
    #[error("the content uses `{name}`, which is not a parameter")]
    UnknownParam {
        /// The name.
        name: String,
    },
    /// A placeholder is not `{"$param": name}` with an optional numeric `scale` and `offset`, or scales a parameter
    /// that is not a number.
    #[error("a placeholder at {path} is not valid")]
    BadPlaceholder {
        /// Where it is, as a JSON pointer.
        path: String,
    },
    /// A parameter the content never uses, so choosing it changes nothing.
    #[error("parameter `{name}` is never used")]
    Unused {
        /// The name.
        name: String,
    },
}

/// Why a template could not be filled in.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TemplateError {
    /// The template itself has a problem other than an unused parameter.
    #[error(transparent)]
    Template(#[from] Problem),
    /// A value was given for a name that is not a parameter.
    #[error("`{0}` is not a parameter of this template")]
    UnknownValue(String),
    /// A value the parameter does not take.
    #[error("`{0}` does not take this value")]
    BadValue(String),
}

fn is_name(name: &str) -> bool {
    name.len() <= MAX_NAME
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A placeholder found in the content.
struct Placeholder<'a> {
    name: &'a str,
    scale: Option<f64>,
    offset: Option<f64>,
}

/// Reads `object` as a placeholder, `Ok(None)` when it has no `$param` key, `Err(())` when it has one but is not
/// a valid placeholder.
fn placeholder(object: &serde_json::Map<String, Value>) -> Result<Option<Placeholder<'_>>, ()> {
    let Some(name) = object.get(PARAM_KEY) else {
        return Ok(None);
    };
    let name = name.as_str().ok_or(())?;
    let number = |key: &str| match object.get(key) {
        None => Ok(None),
        Some(value) => value.as_f64().filter(|number| number.is_finite()).map(Some).ok_or(()),
    };
    let (scale, offset) = (number("scale")?, number("offset")?);
    if object
        .keys()
        .any(|key| !matches!(key.as_str(), PARAM_KEY | "scale" | "offset"))
    {
        return Err(());
    }
    Ok(Some(Placeholder { name, scale, offset }))
}

/// Calls `visit` for each placeholder in `value`, with its JSON pointer, or with `None` for a bad one.
fn walk<'a>(value: &'a Value, path: &mut String, visit: &mut dyn FnMut(Option<&Placeholder<'a>>, &str)) {
    match value {
        Value::Object(object) if object.contains_key(LITERAL_KEY) => {
            if object.len() != 1 {
                visit(None, path);
            }
        }
        Value::Object(object) => match placeholder(object) {
            Ok(Some(found)) => visit(Some(&found), path),
            Err(()) => visit(None, path),
            Ok(None) => {
                for (key, child) in object {
                    let length = path.len();
                    path.push('/');
                    path.push_str(&key.replace('~', "~0").replace('/', "~1"));
                    walk(child, path, visit);
                    path.truncate(length);
                }
            }
        },
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                let length = path.len();
                path.push('/');
                path.push_str(&index.to_string());
                walk(child, path, visit);
                path.truncate(length);
            }
        }
        _ => {}
    }
}

impl Template {
    /// The parameter named `name`.
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|param| param.name == name)
    }

    /// Everything wrong with the template, in order: its format, then each parameter, then the content, then the
    /// parameters it never uses. Only [`Problem::Unused`] still lets it be filled in.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.format > FORMAT {
            problems.push(Problem::Newer { format: self.format });
        }
        let mut names = BTreeSet::new();
        for param in &self.params {
            let name = param.name.clone();
            if !is_name(&name) {
                problems.push(Problem::BadName { name: name.clone() });
            }
            if !names.insert(param.name.as_str()) {
                problems.push(Problem::DuplicateParam { name: name.clone() });
            }
            let bad_range = match param.kind {
                Kind::Number {
                    min: Some(min),
                    max: Some(max),
                    ..
                } => min > max,
                Kind::Integer {
                    min: Some(min),
                    max: Some(max),
                    ..
                } => min > max,
                _ => false,
            };
            if bad_range || !param.kind.accepts(&param.kind.default_value()) {
                problems.push(Problem::BadDefault { name });
            }
        }
        let mut used = BTreeSet::new();
        let mut content_problems = Vec::new();
        walk(&self.content, &mut String::new(), &mut |found, path| match found {
            None => content_problems.push(Problem::BadPlaceholder { path: path.to_owned() }),
            Some(found) => match self.param(found.name) {
                None => content_problems.push(Problem::UnknownParam {
                    name: found.name.to_owned(),
                }),
                Some(param) => {
                    used.insert(found.name);
                    if (found.scale.is_some() || found.offset.is_some()) && !param.kind.is_numeric() {
                        content_problems.push(Problem::BadPlaceholder { path: path.to_owned() });
                    }
                }
            },
        });
        problems.append(&mut content_problems);
        for param in &self.params {
            if used.insert(param.name.as_str()) {
                problems.push(Problem::Unused {
                    name: param.name.clone(),
                });
            }
        }
        problems
    }

    /// The content with each placeholder replaced by the chosen value, or the default for parameters not in
    /// `values`. A scaled or shifted placeholder gives a number; an integer parameter that is neither stays whole.
    ///
    /// # Errors
    ///
    /// [`TemplateError::Template`] for the first problem of [`Template::check`] other than an unused parameter,
    /// [`TemplateError::UnknownValue`] for a value whose name is not a parameter, and [`TemplateError::BadValue`]
    /// for one its parameter does not take.
    pub fn instantiate(&self, values: &BTreeMap<String, Value>) -> Result<Value, TemplateError> {
        if let Some(problem) = self
            .check()
            .into_iter()
            .find(|problem| !matches!(problem, Problem::Unused { .. }))
        {
            return Err(problem.into());
        }
        let mut chosen = BTreeMap::new();
        for (name, value) in values {
            let param = self
                .param(name)
                .ok_or_else(|| TemplateError::UnknownValue(name.clone()))?;
            if !param.kind.accepts(value) {
                return Err(TemplateError::BadValue(name.clone()));
            }
            chosen.insert(name.as_str(), value.clone());
        }
        for param in &self.params {
            chosen
                .entry(param.name.as_str())
                .or_insert_with(|| param.kind.default_value());
        }
        Ok(fill(&self.content, &chosen))
    }
}

/// `value` with each placeholder replaced from `chosen`, which [`Template::check`] has made sure covers them all.
fn fill(value: &Value, chosen: &BTreeMap<&str, Value>) -> Value {
    match value {
        Value::Object(object) if object.contains_key(LITERAL_KEY) => object[LITERAL_KEY].clone(),
        Value::Object(object) => match placeholder(object) {
            Ok(Some(found)) => {
                let value = chosen.get(found.name).cloned().unwrap_or(Value::Null);
                if found.scale.is_none() && found.offset.is_none() {
                    return value;
                }
                let number = value.as_f64().unwrap_or_default();
                Value::from(number * found.scale.unwrap_or(1.0) + found.offset.unwrap_or(0.0))
            }
            _ => Value::Object(
                object
                    .iter()
                    .map(|(key, child)| (key.clone(), fill(child, chosen)))
                    .collect(),
            ),
        },
        Value::Array(items) => Value::Array(items.iter().map(|child| fill(child, chosen)).collect()),
        other => other.clone(),
    }
}
