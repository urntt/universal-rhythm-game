//! Text in the legacy code pages that rhythm game files were long saved in (D368, D369, D375).
//!
//! Charts and archives made on Chinese and Japanese systems often store text as GBK or Shift-JIS instead of
//! UTF-8. [`pick_legacy`] chooses between the two the way MajdataPlay does (GPL, behaviour only), so a file reads
//! the same in both players.
//!
//! ```
//! use urg_urc::text::{LegacyEncoding, pick_legacy};
//!
//! // 天空之城 in GBK, which Shift-JIS cannot read.
//! let gbk: &[u8] = &[204, 236, 191, 213, 214, 174, 179, 199];
//! assert_eq!(pick_legacy([gbk]), Some(LegacyEncoding::Gbk));
//! assert_eq!(LegacyEncoding::Gbk.decode(gbk).as_deref(), Some("天空之城"));
//! ```

use std::borrow::Cow;

/// A legacy code page that [`pick_legacy`] can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyEncoding {
    /// GBK, the code page of simplified Chinese Windows, read as its superset GB18030.
    Gbk,
    /// Shift-JIS, the code page of Japanese Windows.
    ShiftJis,
}

impl LegacyEncoding {
    /// The name messages use, such as `GBK`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Gbk => "GBK",
            Self::ShiftJis => "Shift-JIS",
        }
    }

    /// The text of `bytes` in this code page, or `None` when a byte sequence is not valid in it.
    #[must_use]
    pub fn decode(self, bytes: &[u8]) -> Option<String> {
        let encoding = match self {
            Self::Gbk => encoding_rs::GBK,
            Self::ShiftJis => encoding_rs::SHIFT_JIS,
        };
        encoding
            .decode_without_bom_handling_and_without_replacement(bytes)
            .map(Cow::into_owned)
    }
}

/// The legacy code page that reads every one of `texts`, or `None` when neither reads them all without errors.
///
/// Shift-JIS wins when it reads them and they hold hiragana or full-width katakana but no half-width katakana,
/// which GBK text read as Shift-JIS is full of; otherwise GBK wins when it reads them, and Shift-JIS when only it
/// does. Japanese text with only kanji therefore reads as GBK, as it does in MajdataPlay. Callers check for UTF-8
/// first.
pub fn pick_legacy<'a>(texts: impl IntoIterator<Item = &'a [u8]> + Clone) -> Option<LegacyEncoding> {
    let all = |encoding: LegacyEncoding| -> Option<Vec<String>> {
        texts.clone().into_iter().map(|text| encoding.decode(text)).collect()
    };
    let japanese = all(LegacyEncoding::ShiftJis);
    if japanese
        .as_ref()
        .is_some_and(|texts| looks_japanese(texts.iter().map(String::as_str)))
    {
        return Some(LegacyEncoding::ShiftJis);
    }
    if all(LegacyEncoding::Gbk).is_some() {
        return Some(LegacyEncoding::Gbk);
    }
    japanese.map(|_| LegacyEncoding::ShiftJis)
}

/// How [`read`] decoded a text file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Valid UTF-8, which is kept as it is, a byte order mark included.
    Utf8,
    /// UTF-16 that starts with its byte order mark, little or big endian; the mark is left out. `is_valid` is false
    /// when characters were replaced, including an odd byte at the end.
    Utf16 {
        /// Whether every character was valid.
        is_valid: bool,
    },
    /// Not UTF-8, and read in the code page [`pick_legacy`] picked.
    Legacy(LegacyEncoding),
    /// Neither UTF-8 nor readable in a legacy code page; invalid bytes were replaced.
    Invalid(std::str::Utf8Error),
}

/// The text of a file and how it was decoded: UTF-16 when it starts with that byte order mark, UTF-8 when it is
/// valid UTF-8, otherwise GBK or Shift-JIS as [`pick_legacy`] picks them, and UTF-8 with invalid bytes replaced when
/// none of these read it. Players read text files written on Windows this way: MajSimai picks UTF-16 by its mark,
/// and MajdataPlay and Phira fall back to a legacy code page.
///
/// ```
/// use urg_urc::text::{LegacyEncoding, Source, read};
///
/// assert_eq!(read(b"name"), ("name".to_owned(), Source::Utf8));
/// assert_eq!(read(&[0xff, 0xfe, b'a', 0]), ("a".to_owned(), Source::Utf16 { is_valid: true }));
/// // 天空之城 in GBK.
/// let gbk = [204, 236, 191, 213, 214, 174, 179, 199];
/// assert_eq!(read(&gbk), ("天空之城".to_owned(), Source::Legacy(LegacyEncoding::Gbk)));
/// ```
#[must_use]
pub fn read(bytes: &[u8]) -> (String, Source) {
    if let Some((text, is_valid)) = utf16_with_mark(bytes) {
        return (text, Source::Utf16 { is_valid });
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_owned(), Source::Utf8),
        Err(error) => match pick_legacy([bytes]).and_then(|encoding| Some((encoding, encoding.decode(bytes)?))) {
            Some((encoding, text)) => (text, Source::Legacy(encoding)),
            None => (String::from_utf8_lossy(bytes).into_owned(), Source::Invalid(error)),
        },
    }
}

/// The text of `bytes` that start with a UTF-16 byte order mark, little or big endian, without the mark, and whether
/// it was all valid; `None` for bytes without the mark. An odd byte at the end counts as invalid.
#[must_use]
pub fn utf16_with_mark(bytes: &[u8]) -> Option<(String, bool)> {
    let read: fn([u8; 2]) -> u16 = match bytes {
        [0xff, 0xfe, ..] => u16::from_le_bytes,
        [0xfe, 0xff, ..] => u16::from_be_bytes,
        _ => return None,
    };
    let (pairs, rest) = bytes[2..].as_chunks::<2>();
    let units = pairs.iter().map(|pair| read(*pair));
    let mut is_valid = rest.is_empty();
    let text = char::decode_utf16(units)
        .map(|unit| {
            unit.unwrap_or_else(|_| {
                is_valid = false;
                char::REPLACEMENT_CHARACTER
            })
        })
        .collect();
    Some((text, is_valid))
}

/// Whether text read as Shift-JIS looks Japanese: it holds hiragana or full-width katakana and no half-width
/// katakana.
fn looks_japanese<'a>(texts: impl Iterator<Item = &'a str> + Clone) -> bool {
    let chars = || texts.clone().flat_map(str::chars);
    !chars().any(|c| ('\u{ff61}'..='\u{ff9f}').contains(&c)) && chars().any(|c| ('\u{3041}'..='\u{30ff}').contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 天空之城 in GBK and 星空の歌 in Shift-JIS.
    const GBK: &[u8] = &[204, 236, 191, 213, 214, 174, 179, 199];
    const SHIFT_JIS: &[u8] = &[144, 175, 139, 243, 130, 204, 137, 204];

    #[test]
    fn kana_decide_for_shift_jis_and_gbk_reads_the_rest() {
        assert_eq!(pick_legacy([GBK]), Some(LegacyEncoding::Gbk));
        // GBK reads these bytes too, but as other characters.
        assert!(LegacyEncoding::Gbk.decode(SHIFT_JIS).is_some());
        assert_eq!(pick_legacy([SHIFT_JIS]), Some(LegacyEncoding::ShiftJis));
        assert_eq!(LegacyEncoding::ShiftJis.decode(SHIFT_JIS).as_deref(), Some("星空の歌"));
        // Half-width katakana read as GBK instead.
        assert_eq!(pick_legacy([&[130_u8, 204, 177, 178][..]]), Some(LegacyEncoding::Gbk));
        // Every text must read: the GBK one cannot be Shift-JIS, so both read as GBK.
        assert_eq!(pick_legacy([SHIFT_JIS, GBK]), Some(LegacyEncoding::Gbk));
        assert_eq!(pick_legacy([&[0xff_u8, 0xff][..]]), None);
        assert_eq!(LegacyEncoding::ShiftJis.name(), "Shift-JIS");
    }
}
