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
fn a_report_keeps_the_newest_matching_entries() {
    use crate::report::{Kind, MAX_LOG_ENTRIES, Report};
    let entries: Vec<Entry> = (0..700)
        .rev()
        .map(|at| entry(at, Level::Info, "audio", "tick"))
        .collect();
    let mut report = Report::new("r", Kind::Diagnostic, 0, "0.1.0");
    report.attach_log(&entries, &Filter::default());
    assert_eq!(report.log.len(), MAX_LOG_ENTRIES);
    assert_eq!((report.log[0].at, report.log[MAX_LOG_ENTRIES - 1].at), (200, 699));
    let errors = Filter {
        level: Some(Level::Error),
        ..Filter::default()
    };
    report.attach_log(&entries, &errors);
    assert!(report.log.is_empty());
}

#[test]
fn a_report_redacts_every_text_and_drops_what_the_player_removed() {
    use crate::report::{Kind, Part, Report, Upload};
    let mut report = Report::new("r", Kind::Crash, 5, "0.1.0");
    report.environment.insert("os".into(), "Windows 11".into());
    report.environment.insert("folder".into(), r"C:\Users\Shiro\URG".into());
    report.description = "crashed while logged in as shiro@example.com".into();
    report.steps = "open the library".into();
    report.log = vec![
        entry(1, Level::Info, "net", "token=abc123"),
        entry(2, Level::Warn, "audio", "fell back to the default device"),
        entry(3, Level::Error, "render", "lost the GPU"),
    ];
    let redacted = report.redacted(&Redactor::new());
    assert_eq!(redacted.environment["folder"], r"C:\Users\<user>\URG");
    assert_eq!(redacted.description, "crashed while logged in as <email>");
    assert_eq!(redacted.log[0].message, "token=<redacted>");
    assert_eq!((redacted.id.as_str(), redacted.created_at), ("r", 5));
    let trimmed = redacted.without(&[
        Part::Environment("os".into()),
        Part::Steps,
        Part::LogEntry(0),
        Part::LogEntry(2),
    ]);
    assert!(!trimmed.environment.contains_key("os"));
    assert!(trimmed.steps.is_empty());
    assert_eq!(trimmed.log.iter().map(|entry| entry.at).collect::<Vec<_>>(), [2]);
    assert!(redacted.without(&[Part::Log, Part::Stack]).log.is_empty());
    assert_eq!(trimmed.upload, Upload::NotUploaded);
}

#[test]
fn a_report_exports_as_text_and_reads_back_as_json() {
    use crate::report::{Kind, Report, Upload};
    let mut report = Report::new("r", Kind::Crash, 5, "0.1.0");
    report.environment.insert("os".into(), "Linux".into());
    report.stack = Some("panicked at main.rs:3".into());
    report.log = vec![entry(1, Level::Error, "render", "lost the GPU")];
    report.upload = Upload::Failed {
        at: 9,
        error: "offline".into(),
    };
    let text = report.to_text();
    assert!(text.starts_with("URG crash report r\nversion: 0.1.0\n"));
    assert!(text.contains("[environment]\nos: Linux\n"));
    assert!(text.contains("[stack]\npanicked at main.rs:3\n"));
    assert!(text.contains("1 Error render: lost the GPU"));
    assert!(!text.contains("[steps]"));
    let json = serde_json::to_string(&report).unwrap();
    assert!(json.contains(r#""upload":{"state":"failed","at":9,"error":"offline"}"#));
    assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
    let minimal: Report =
        serde_json::from_str(r#"{"id": "r", "kind": "diagnostic", "created_at": 0, "version": "1"}"#).unwrap();
    assert_eq!(minimal.upload, Upload::NotUploaded);
    let mut told = minimal;
    told.description = "the song stopped".into();
    told.steps = "play any song".into();
    let text = told.to_text();
    assert!(text.starts_with("URG diagnostic report r\n"), "{text}");
    assert!(
        text.contains("\n[description]\nthe song stopped\n\n[steps]\nplay any song\n"),
        "{text}"
    );
    assert!(!text.contains("[environment]") && !text.contains("[log]"), "{text}");
    let text = told.without(&[crate::report::Part::Description]).to_text();
    assert!(!text.contains("[description]") && text.contains("[steps]"), "{text}");
}

#[test]
fn an_address_after_a_wide_character_is_hidden() {
    let redactor = Redactor::new();
    assert_eq!(redactor.redact("\u{fffd}@d.kn"), "\u{fffd}@d.kn");
    assert_eq!(redactor.redact("邮箱：kim@example.com"), "邮箱：<email>");
    assert_eq!(redactor.redact("é@example.com"), "<email>");
    assert_eq!(redactor.redact("e\u{301}@example.com"), "<email>");
    assert_eq!(
        redactor.redact("\u{fffd}:\\Users\\kim\\a"),
        "\u{fffd}:\\Users\\<user>\\a"
    );
}

#[test]
fn pasted_json_and_headers_hide_complete_values_without_hiding_other_fields() {
    let redactor = Redactor::new();
    for (line, expected) in [
        (
            r#"{"password": "long \"quoted\", phrase!", "status":"ok"}"#,
            r#"{"password": "<redacted>", "status":"ok"}"#,
        ),
        ("tag api-key = 'one two & three' ok", "tag api-key = '<redacted>' ok"),
        ("token='partial secret", "token='<redacted>"),
        ("token = '' user=visible", "token = '' user=visible"),
        (
            "Authorization:\tBearer   session-key",
            "Authorization:\tBearer   <redacted>",
        ),
        ("Authorization: Basic\tvalue", "Authorization: Basic\t<redacted>"),
        ("Bearer\tvalue done", "Bearer\t<redacted> done"),
        ("cookie: a=b; sid=private\nstatus: ok", "cookie: <redacted>\nstatus: ok"),
        ("refreshToken=test&count=1", "refreshToken=<redacted>&count=1"),
        ("tokenType=OK; validTokens=7", "tokenType=OK; validTokens=7"),
        (r#"password="a token=hidden & more""#, r#"password="<redacted>""#),
    ] {
        assert_eq!(redactor.redact(line), expected, "{line}");
        assert_eq!(redactor.redact(expected), expected);
    }
}

#[test]
fn redacting_account_names_cannot_disable_key_recognition() {
    let mut redactor = Redactor::new();
    redactor.hide("secret", "account");
    let once = redactor.redact("secret=value");
    assert_eq!(once, "<account>=<redacted>");
    assert_eq!(redactor.redact(&once), once);
}

#[test]
fn escaped_home_paths_and_international_addresses_do_not_expose_usernames() {
    let redactor = Redactor::new();
    for (line, expected) in [
        (
            r#"{"dir":"C:\\Users\\Demo User\\a"}"#,
            r#"{"dir":"C:\\Users\\<user>\\a"}"#,
        ),
        (r"E:\UsErS/user/a", r"E:\UsErS/<user>/a"),
        (r"Z:/Users\name\chart", r"Z:/Users\<user>\chart"),
        (r"C:\\Users\\Public\\a", r"C:\\Users\\Public\\a"),
        ("/home/public/a", "/home/<user>/a"),
        (
            "contact 小明@例子.测试 or émilie@example.org",
            "contact <email> or <email>",
        ),
        ("昵称：小明@example.net。", "昵称：<email>。"),
    ] {
        assert_eq!(redactor.redact(line), expected);
        assert_eq!(redactor.redact(expected), expected);
    }
}
