use proptest::prelude::*;

use super::retention::{File, Kind, Retention, plan};
use super::*;

const DAY: i64 = 24 * 60 * 60 * 1000;

fn entry(at: i64, level: Level, module: &str, message: &str) -> Entry {
    Entry {
        at,
        level,
        module: module.to_owned(),
        message: message.to_owned(),
    }
}

#[test]
fn each_level_includes_the_more_severe_ones() {
    assert!(Level::Debug.includes(Level::Error));
    assert!(Level::Debug.includes(Level::Debug));
    assert!(!Level::Info.includes(Level::Debug));
    assert_eq!((default_level(true), default_level(false)), (Level::Info, Level::Debug));
}

#[test]
fn filters_pick_by_level_module_time_and_text() {
    let entries = [
        entry(0, Level::Error, "audio", "Output device lost"),
        entry(10, Level::Debug, "library::scan", "found 3 charts"),
        entry(20, Level::Info, "libraryx", "other module"),
        entry(30, Level::Warn, "renderer", "falling back to WebGL 2"),
    ];
    let shown = |filter: &Filter| -> Vec<i64> {
        entries
            .iter()
            .filter(|entry| filter.matches(entry))
            .map(|entry| entry.at)
            .collect()
    };
    assert_eq!(shown(&Filter::default()), [0, 10, 20, 30]);
    assert_eq!(
        shown(&Filter {
            level: Some(Level::Info),
            ..Filter::default()
        }),
        [0, 20, 30]
    );
    assert_eq!(
        shown(&Filter {
            modules: vec!["library".to_owned()],
            ..Filter::default()
        }),
        [10]
    );
    assert_eq!(
        shown(&Filter {
            from: Some(10),
            to: Some(30),
            ..Filter::default()
        }),
        [10, 20]
    );
    assert_eq!(
        shown(&Filter {
            text: Some("webgl".to_owned()),
            ..Filter::default()
        }),
        [30]
    );
}

#[test]
fn user_names_in_paths_are_hidden() {
    let redactor = Redactor::new();
    assert_eq!(
        redactor.redact("read /home/alice/songs/a.txt"),
        "read /home/<user>/songs/a.txt"
    );
    assert_eq!(redactor.redact("/Users/Bob Smith/x"), "/Users/<user>/x");
    assert_eq!(
        redactor.redact("saved to /home/eve and done"),
        "saved to /home/<user> and done"
    );
    assert_eq!(
        redactor.redact(r"open C:\Users\carol\AppData\URG"),
        r"open C:\Users\<user>\AppData\URG"
    );
    assert_eq!(
        redactor.redact("D:/users/dave/x and C:\\Users\\Public\\y"),
        "D:/users/<user>/x and C:\\Users\\Public\\y"
    );
    assert_eq!(redactor.redact("/home/"), "/home/");
    assert_eq!(redactor.redact("no paths here"), "no paths here");
}

#[test]
fn emails_and_secret_values_are_hidden() {
    let redactor = Redactor::new();
    assert_eq!(
        redactor.redact("mail me at a.b+c@example.co.uk."),
        "mail me at <email>."
    );
    assert_eq!(
        redactor.redact("@everyone and v1.2@3.4 stay"),
        "@everyone and v1.2@3.4 stay"
    );
    assert_eq!(
        redactor.redact("GET /api?user=1&access_token=abc123&page=2"),
        "GET /api?user=1&access_token=<redacted>&page=2"
    );
    assert_eq!(
        redactor.redact(r#"{"password": "hunter2", "name": "x"}"#),
        r#"{"password": "<redacted>", "name": "x"}"#
    );
    assert_eq!(
        redactor.redact("Authorization: Bearer eyJhbGci.x.y"),
        "Authorization: Bearer <redacted>"
    );
    assert_eq!(redactor.redact("sent with bearer abc"), "sent with bearer <redacted>");
    assert_eq!(
        redactor.redact("3 tokens: fine, password reset page"),
        "3 tokens: fine, password reset page"
    );
}

#[test]
fn names_the_host_gives_are_hidden() {
    let mut redactor = Redactor::new();
    redactor.hide("Shiro", "account");
    redactor.hide("Shiro Kuro", "account");
    redactor.hide("ab", "account");
    assert_eq!(
        redactor.redact("Shiro Kuro and Shiro, ab"),
        "<account> and <account>, ab"
    );
}

proptest! {
    #[test]
    fn redacting_never_panics_and_is_stable(text in "\\PC{0,80}") {
        let mut redactor = Redactor::new();
        redactor.hide("secret", "account");
        redactor.hide("count", "name");
        let once = redactor.redact(&text);
        prop_assert_eq!(redactor.redact(&once), once.clone());
    }
}

fn file(name: &str, kind: Kind, days: i64, bytes: u64) -> File {
    File {
        name: name.to_owned(),
        kind,
        created_at: days * DAY,
        bytes,
    }
}

#[test]
fn old_logs_and_reports_go_and_benchmarks_stay() {
    let files = [
        file("a.log", Kind::Log, 0, 1),
        file("b.log", Kind::Log, 90, 1),
        file("crash-1", Kind::CrashReport, 0, 1),
        file("crash-2", Kind::CrashReport, 50, 1),
        file("bench", Kind::Benchmark, 0, 1),
    ];
    assert_eq!(plan(&files, 100 * DAY, &Retention::default()), ["a.log", "crash-1"]);
    let keep_all = Retention {
        log_age: None,
        log_bytes: None,
        crash_report_age: None,
    };
    assert!(plan(&files, 100 * DAY, &keep_all).is_empty());
}

#[test]
fn the_oldest_logs_go_until_the_rest_fit() {
    let files = [
        file("3.log", Kind::Log, 3, 40),
        file("1.log", Kind::Log, 1, 40),
        file("2.log", Kind::Log, 2, 40),
        file("4.log", Kind::Log, 4, 200),
    ];
    let retention = Retention {
        log_bytes: Some(100),
        ..Retention::default()
    };
    // The newest log is the one being written, so it stays even though it alone is too large.
    assert_eq!(plan(&files, 4 * DAY, &retention), ["1.log", "2.log", "3.log"]);
    let retention = Retention {
        log_bytes: Some(250),
        ..Retention::default()
    };
    assert_eq!(plan(&files, 4 * DAY, &retention), ["1.log", "2.log"]);
}

#[test]
fn files_from_the_future_count_as_new() {
    let files = [file("a.log", Kind::Log, 30, 1)];
    assert!(plan(&files, 0, &Retention::default()).is_empty());
}

#[test]
fn an_address_after_a_wide_character_is_hidden() {
    let redactor = Redactor::new();
    assert_eq!(redactor.redact("\u{fffd}@d.kn"), "\u{fffd}@d.kn");
    assert_eq!(redactor.redact("邮箱：kim@example.com"), "邮箱：<email>");
    assert_eq!(redactor.redact("é@example.com"), "é@example.com");
    assert_eq!(redactor.redact("\u{fffd}:\\Users\\kim\\a"), "\u{fffd}:\\Users\\<user>\\a");
}
