//! Which interface language to use, and where missing translations come from (D162), as VISION's languages and
//! localization describe it.
//!
//! [`choose`] picks the language from the player's choice, or else from the system's preferred languages in order,
//! among the translations URG has. [`fallbacks`] lists where a string missing from that language comes from. Tags are
//! BCP 47 language tags such as `zh-Hans`, `zh-TW` or `en-US`, matched without regard to case or to `_` in place of
//! `-`. Chinese without a script is Traditional for Taiwan, Hong Kong and Macao and Simplified elsewhere.
//!
//! ```
//! use urg_platform::locale::{choose, fallbacks};
//!
//! let available = ["zh-Hans", "en", "ja"];
//! assert_eq!(choose(None, &["zh-CN", "en-US"], &available), "zh-Hans");
//! assert_eq!(choose(None, &["fr-FR", "ja-JP"], &available), "ja");
//! assert_eq!(fallbacks("zh-Hant", &available), ["zh-Hans", "en"]);
//! ```

/// The languages of the first translations, Simplified Chinese and English.
pub const FIRST_LANGUAGES: [&str; 2] = ["zh-Hans", "en"];

/// The language to use when nothing else matches.
pub const DEFAULT_LANGUAGE: &str = "en";

/// Rhythm game terms that stay in their original words in every language by default, as VISION says.
pub const KEPT_TERMS: [&str; 18] = [
    "Tap",
    "Hold",
    "Slide",
    "Touch",
    "Touch Hold",
    "Break",
    "EX",
    "Each",
    "Drag",
    "Flick",
    "Critical Perfect",
    "Perfect",
    "Great",
    "Good",
    "Bad",
    "Miss",
    "Fast",
    "Late",
];

/// A language tag split into the parts that matter for matching.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tag {
    language: String,
    script: Option<String>,
    region: Option<String>,
}

impl Tag {
    fn parse(tag: &str) -> Option<Self> {
        let mut parts = tag.split(['-', '_']).filter(|part| !part.is_empty());
        let language = parts.next()?.to_ascii_lowercase();
        if !(2..=3).contains(&language.len()) || !language.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return None;
        }
        let (mut script, mut region) = (None, None);
        for part in parts {
            if part.len() == 4 && script.is_none() && region.is_none() && part.bytes().all(|b| b.is_ascii_alphabetic())
            {
                let mut part = part.to_ascii_lowercase();
                part[..1].make_ascii_uppercase();
                script = Some(part);
            } else if region.is_none()
                && ((part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
                    || (part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit())))
            {
                region = Some(part.to_ascii_uppercase());
            }
        }
        if language == "zh" && script.is_none() {
            let traditional = matches!(region.as_deref(), Some("TW" | "HK" | "MO"));
            script = Some(if traditional { "Hant" } else { "Hans" }.to_owned());
        }
        Some(Self {
            language,
            script,
            region,
        })
    }

    /// How well an available translation fits this tag, 0 for not at all: 4 for the same script and region, 3 for the
    /// same script and no region, 2 for the same script and another region, 1 for a script given on one side only.
    fn fit(&self, available: &Self) -> u8 {
        if self.language != available.language {
            return 0;
        }
        match (&self.script, &available.script) {
            (Some(a), Some(b)) if a != b => 0,
            (a, b) if a != b => 1,
            _ if self.region == available.region => 4,
            _ if available.region.is_none() => 3,
            _ => 2,
        }
    }
}

/// The translation in `available` that fits `wanted` best, the first listed among equally good ones (D350).
fn best<'a>(wanted: &Tag, available: &[&'a str]) -> Option<&'a str> {
    let mut best: Option<(u8, &'a str)> = None;
    for &tag in available {
        let fit = Tag::parse(tag).map_or(0, |parsed| wanted.fit(&parsed));
        if fit > best.map_or(0, |(kept, _)| kept) {
            best = Some((fit, tag));
        }
    }
    best.map(|(_, tag)| tag)
}

/// The interface language: the translation in `available` that best fits the player's `chosen` language, or else
/// the first of the system's `preferred` languages that one fits, taking the first listed among equally good ones;
/// or else [`DEFAULT_LANGUAGE`] if available, or else the first available. Returns the tag as `available` writes
/// it; an empty `available` gives the default.
pub fn choose<'a>(chosen: Option<&str>, preferred: &[&str], available: &[&'a str]) -> &'a str {
    chosen
        .into_iter()
        .chain(preferred.iter().copied())
        .filter_map(Tag::parse)
        .find_map(|wanted| best(&wanted, available))
        .or_else(|| {
            available
                .iter()
                .copied()
                .find(|tag| tag.eq_ignore_ascii_case(DEFAULT_LANGUAGE))
        })
        .or_else(|| available.first().copied())
        .unwrap_or(DEFAULT_LANGUAGE)
}

/// Where a string missing from `language` comes from, in order, among `available`: other translations of the same
/// language (Simplified Chinese for Traditional and the other way round), then English, then Simplified Chinese.
/// `language` itself is not listed.
pub fn fallbacks<'a>(language: &str, available: &[&'a str]) -> Vec<&'a str> {
    let wanted = Tag::parse(language);
    let mut order: Vec<&'a str> = Vec::new();
    let mut push = |tag: &'a str| {
        if !tag.eq_ignore_ascii_case(language) && !order.iter().any(|kept| kept.eq_ignore_ascii_case(tag)) {
            order.push(tag);
        }
    };
    if let Some(wanted) = &wanted {
        let mut same: Vec<(u8, &'a str)> = available
            .iter()
            .filter_map(|tag| {
                Tag::parse(tag)
                    .filter(|parsed| parsed.language == wanted.language)
                    .map(|parsed| {
                        let fit = wanted.fit(&parsed);
                        (fit, *tag)
                    })
            })
            .collect();
        same.sort_by_key(|(fit, _)| std::cmp::Reverse(*fit));
        for (_, tag) in same {
            push(tag);
        }
    }
    for first in [DEFAULT_LANGUAGE, FIRST_LANGUAGES[0]] {
        if let Some(tag) = available.iter().copied().find(|tag| tag.eq_ignore_ascii_case(first)) {
            push(tag);
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    const AVAILABLE: [&str; 5] = ["zh-Hans", "zh-Hant", "en", "pt-BR", "pt"];

    #[test]
    fn tags_are_read_loosely() {
        let tag = Tag::parse("zh_hant_tw").unwrap();
        assert_eq!(
            (tag.language.as_str(), tag.script.as_deref(), tag.region.as_deref()),
            ("zh", Some("Hant"), Some("TW"))
        );
        assert_eq!(Tag::parse("zh-HK").unwrap().script.as_deref(), Some("Hant"));
        assert_eq!(Tag::parse("zh").unwrap().script.as_deref(), Some("Hans"));
        assert_eq!(Tag::parse("es-419").unwrap().region.as_deref(), Some("419"));
        assert!(Tag::parse("").is_none() && Tag::parse("english").is_none() && Tag::parse("1x").is_none());
    }

    #[test]
    fn the_choice_comes_first_then_the_system_order() {
        assert_eq!(choose(Some("en"), &["zh-CN"], &AVAILABLE), "en");
        assert_eq!(choose(None, &["zh-TW", "en"], &AVAILABLE), "zh-Hant");
        assert_eq!(choose(None, &["zh-SG"], &AVAILABLE), "zh-Hans");
        assert_eq!(choose(None, &["pt-PT"], &AVAILABLE), "pt");
        assert_eq!(choose(None, &["pt-BR"], &AVAILABLE), "pt-BR");
        assert_eq!(choose(None, &["en-GB"], &["en-US", "en", "ja"]), "en");
        assert_eq!(choose(None, &["en-GB"], &["en-US", "ja"]), "en-US");
        assert_eq!(choose(Some("klingon"), &["de", "en-GB"], &AVAILABLE), "en");
        assert_eq!(choose(None, &["de"], &AVAILABLE), "en");
        assert_eq!(choose(None, &["de"], &["ja", "ko"]), "ja");
        assert_eq!(choose(None, &[], &[]), "en");
    }

    #[test]
    fn missing_strings_fall_back_to_the_same_language_then_english() {
        assert_eq!(fallbacks("zh-Hant", &AVAILABLE), ["zh-Hans", "en"]);
        assert_eq!(fallbacks("zh-Hans", &AVAILABLE), ["zh-Hant", "en"]);
        assert_eq!(fallbacks("pt-BR", &AVAILABLE), ["pt", "en", "zh-Hans"]);
        assert_eq!(fallbacks("en", &AVAILABLE), ["zh-Hans"]);
        assert_eq!(fallbacks("ja", &["ja", "en"]), ["en"]);
    }

    #[test]
    fn equally_good_translations_go_by_the_order_given() {
        assert_eq!(choose(None, &["en"], &["en-US", "en-GB"]), "en-US");
        assert_eq!(choose(None, &["en-AU"], &["en-GB", "en-US"]), "en-GB");
        assert_eq!(
            fallbacks("en-AU", &["en-US", "en-GB", "zh-Hans"]),
            ["en-US", "en-GB", "zh-Hans"]
        );
    }

    proptest::proptest! {
        #[test]
        fn the_choice_is_available_and_fallbacks_are_other_translations_once(
            chosen in proptest::option::of("(zh|en|ja|pt)([-_](Hans|Hant|CN|TW|BR|US))?"),
            preferred in proptest::collection::vec("(zh|en|ja|fr|ko)([-_](Hans|Hant|CN|TW|HK|US))?", 0..3),
            available in proptest::collection::vec("(zh|en|ja|pt)(-(Hans|Hant|TW|BR|US|GB))?", 0..5),
        ) {
            let preferred: Vec<&str> = preferred.iter().map(String::as_str).collect();
            let available: Vec<&str> = available.iter().map(String::as_str).collect();
            let language = choose(chosen.as_deref(), &preferred, &available);
            let is_default = available.is_empty() && language == DEFAULT_LANGUAGE;
            proptest::prop_assert!(available.contains(&language) || is_default);
            let order = fallbacks(language, &available);
            for (index, tag) in order.iter().enumerate() {
                proptest::prop_assert!(available.contains(tag) && !tag.eq_ignore_ascii_case(language));
                proptest::prop_assert!(order[..index].iter().all(|kept| !kept.eq_ignore_ascii_case(tag)));
            }
        }
    }
}
