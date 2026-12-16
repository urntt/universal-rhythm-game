//! The `maidata.txt` container: `&key=value` commands, some of which span several lines.

use urg_core::TextPosition;

/// One `&key=value` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// The key, without the leading `&`.
    pub key: String,
    /// The value. Multi-line values keep their line breaks.
    pub value: String,
    /// Where the value starts in the file.
    pub position: TextPosition,
}

fn count_columns(text: &str) -> u32 {
    u32::try_from(text.chars().count()).unwrap_or(u32::MAX)
}

/// Splits a file into commands. Text before the first command is ignored, as players do.
///
/// A value runs until the next line that starts with `&`, so chart text can span many lines. A leading byte order
/// mark is skipped.
pub fn split(text: &str) -> Vec<Command> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut commands: Vec<Command> = Vec::new();
    for (index, raw_line) in text.split('\n').enumerate() {
        let line_number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix('&') {
            let indent = count_columns(&line[..line.len() - trimmed.len()]);
            let (key, value, value_column) = match rest.split_once('=') {
                Some((key, value)) => (key, value, indent + 1 + count_columns(key) + 2),
                None => (rest, "", indent + 1 + count_columns(rest) + 1),
            };
            commands.push(Command {
                key: key.trim().to_owned(),
                value: value.to_owned(),
                position: TextPosition {
                    line: line_number,
                    column: value_column,
                },
            });
        } else if let Some(last) = commands.last_mut() {
            last.value.push('\n');
            last.value.push_str(line);
        }
    }
    for command in &mut commands {
        let trimmed_len = command.value.trim_end().len();
        command.value.truncate(trimmed_len);
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_single_and_multi_line_values() {
        let text = "\u{feff}&title=Song\r\n&first=0.5\n&inote_5=(120){4}\n1,2,\n3,E\n\n&lv_5=13+\n";
        let commands = split(text);
        let keys: Vec<_> = commands.iter().map(|c| (c.key.as_str(), c.value.as_str())).collect();
        assert_eq!(
            keys,
            [
                ("title", "Song"),
                ("first", "0.5"),
                ("inote_5", "(120){4}\n1,2,\n3,E"),
                ("lv_5", "13+")
            ]
        );
        assert_eq!(commands[2].position, TextPosition { line: 3, column: 10 });
    }
}
