use super::*;
use urg_logging::report::{MAX_LOG_ENTRIES, Upload};
use urg_logging::retention::Retention;

fn event(event: Event, at: i64) -> Record {
    Record { event, at }
}

#[test]
fn recorder_defaults_follow_the_build_and_the_storage_policy() {
    let policy = Policy::default();
    let retention = Retention::default();
    assert!(policy.valid());
    assert_eq!(retention.log_age, Some(-policy.since(0)));
    assert_eq!(retention.crash_report_age, Some(-policy.crashes_since(0)));
    assert_eq!(retention.log_bytes, Some((policy.limit() * RECORD_BYTES) as u64));
    assert!(policy.includes(Event::Started));
    assert_eq!(policy.includes(Event::Play), cfg!(debug_assertions));
    assert!(!policy.includes(Event::Seek));
    let off = Policy { level: None, ..policy };
    assert!(!off.includes(Event::ActionFailed));
    assert_eq!(off.since(i64::MIN), i64::MIN);
    assert_eq!(off.crashes_since(i64::MIN), i64::MIN);
    assert!(!Policy { capacity: 0, ..policy }.valid());
    assert!(!Policy { days: 0, ..policy }.valid());
    assert!(
        !Policy {
            crash_days: 0,
            ..policy
        }
        .valid()
    );
}

#[test]
fn storage_accepts_only_small_typed_records() -> Result<(), serde_json::Error> {
    for &code in Event::ALL {
        let record = event(code, i64::MIN);
        let json = serde_json::to_vec(&record)?;
        assert!(json.len() <= RECORD_BYTES);
        assert_eq!(serde_json::from_slice::<Record>(&json)?, record);
        assert!(select(&[record], &Filter::default()).contains(&record));
    }
    for raw in [
        r#"{"at":42,"event":"opened /home/private"}"#,
        r#"{"at":42,"event":"started","message":"private"}"#,
        r#"{"at":42,"event":"started","event":"unknown"}"#,
        r#"{"at":42.5,"event":"started"}"#,
    ] {
        assert!(serde_json::from_str::<Record>(raw).is_err(), "{raw}");
    }
    Ok(())
}

#[test]
fn viewer_intersects_filters_and_keeps_tied_events_in_order() {
    let records = [
        event(Event::Pause, 150),
        event(Event::OutputLost, 101),
        event(Event::Play, 150),
        event(Event::Seek, 110),
        event(Event::Play, 200),
        event(Event::Play, 99),
    ];
    let filter = Filter {
        modules: vec!["player".to_owned()],
        text: Some("PLAYBACK".to_owned()),
        level: Some(Level::Debug),
        from: Some(100),
        to: Some(200),
    };
    let selected = select(&records, &filter);
    assert_eq!(selected, [records[0], records[2]]);
    assert_eq!(
        log_text(&selected),
        "1970-01-01T00:00:00.150Z Debug player: Playback paused.\n\
         1970-01-01T00:00:00.150Z Debug player: Playback started.\n"
    );
    assert_eq!(timestamp(-1), "1969-12-31T23:59:59.999Z");
    assert_eq!(timestamp(i64::MAX), format!("{} ms", i64::MAX));
    assert_eq!(select(&records, &Filter::default()).first(), Some(&records[5]));
}

#[test]
fn diagnostics_are_opt_in_bounded_and_redacted_without_mutating_the_draft() {
    let records = (0..=MAX_LOG_ENTRIES as i64)
        .map(|at| event(Event::Started, at))
        .collect::<Vec<_>>();
    let runtime = Environment {
        renderer: Renderer::from_label("Dx12 · device name"),
    };
    let mut draft = Draft {
        description: "opened C:\\Users\\Test User\\folder".into(),
        steps: "mail user@example.com, token='a b'".into(),
        ..Draft::default()
    };
    let minimal = diagnostic(1, runtime, &records, &draft).unwrap();
    assert_eq!(minimal.upload, Upload::NotUploaded);
    assert!(minimal.environment.is_empty() && minimal.log.is_empty());
    assert!(!minimal.to_text().contains("Test User"));
    assert!(draft.description.contains("Test User"));
    assert_eq!(minimal.steps, "mail <email>, token='<redacted>'");
    draft.environment = true;
    draft.log = true;
    let full = diagnostic(2, runtime, &records, &draft).unwrap();
    assert_eq!(full.environment["renderer"], "Dx12");
    assert_eq!(full.log.len(), MAX_LOG_ENTRIES);
    assert_eq!(full.log[0].at, 1);
    assert_eq!(log_text(&records).lines().count(), records.len());
    draft.steps = "拍".repeat(MAX_TEXT + 1);
    assert!(diagnostic(3, runtime, &records, &draft).is_none());
}

fn browser_fault() -> serde_json::Value {
    serde_json::json!({
        "cause": "script",
        "at": 200,
        "platform": "web",
        "target": "wasm32",
        "renderer": "WebGl2",
        "version": "0.1.0-alpha.1",
        "frames": [{ "source": "player.mjs", "line": 80, "column": 12 }]
    })
}

#[test]
fn crash_decoder_rejects_untrusted_message_paths_user_data_and_invalid_bounds() {
    for (key, value) in [
        ("message", serde_json::json!("do not collect")),
        ("version", serde_json::json!("1.0.0-private.2")),
        ("platform", serde_json::json!("laptop")),
        ("target", serde_json::json!("x86_64")),
        ("at", serde_json::json!(END_OF_YEAR_9999 + 1)),
        ("at", serde_json::json!(-1)),
        ("cause", serde_json::json!("panic")),
        ("renderer", serde_json::json!("Vulkan")),
        (
            "frames",
            serde_json::json!([{"source":"dir/player.mjs","line":1,"column":1}]),
        ),
        (
            "frames",
            serde_json::json!([{"source":"player.mjs","line":1,"column":1,"extra":"private"}]),
        ),
        (
            "frames",
            serde_json::json!([{"source":"unknown.mjs","line":1,"column":1}]),
        ),
        (
            "frames",
            serde_json::json!([{"source":"player.mjs","line":0,"column":1}]),
        ),
    ] {
        let mut input = browser_fault();
        input[key] = value;
        assert_eq!(Crash::decode(&input.to_string()), None, "{key}");
    }
    let mut too_many = browser_fault();
    let frame = too_many["frames"][0].clone();
    too_many["frames"] = serde_json::Value::Array(vec![frame; MAX_FRAMES + 1]);
    assert_eq!(Crash::decode(&too_many.to_string()), None);
    assert_eq!(
        Crash::decode(&(" ".repeat(CRASH_BYTES) + &browser_fault().to_string())),
        None
    );
}

#[test]
fn local_crash_can_be_reviewed_and_reduced_without_changing_the_original() -> Result<(), Box<dyn std::error::Error>> {
    let crash = Crash::decode(&browser_fault().to_string()).ok_or("browser crash")?;
    assert!(crash.web() && crash.has_stack());
    let saved = crash.encode()?;
    let full = crash.report(true, true);
    assert_eq!(full.stack.as_deref(), Some("player.mjs:80:12"));
    assert_eq!(full.environment["renderer"], "WebGl2");
    assert_eq!(full.upload, Upload::NotUploaded);
    assert!(full.log.is_empty());
    let trimmed = crash.report(false, false);
    assert!(trimmed.environment.is_empty() && trimmed.stack.is_none());
    assert_eq!(trimmed.created_at, 200);
    let records = [
        event(Event::Loaded, 199),
        event(Event::Fallback, 200),
        event(Event::Converted, 201),
    ];
    let draft = Draft {
        description: "My email is user@example.com".into(),
        log: true,
        ..Draft::default()
    };
    let annotated = crash.diagnostic(500, &records, &draft, false).ok_or("annotate")?;
    assert_eq!(annotated.log.len(), 2);
    assert_eq!(annotated.created_at, 500);
    assert!(!annotated.to_text().contains("user@example.com"));
    assert!(annotated.stack.is_none() && annotated.environment.is_empty());
    assert_eq!(annotated.version, full.version);
    assert_eq!(crash.encode()?, saved);
    Ok(())
}

#[test]
fn native_crash_locations_never_include_build_machine_paths_or_symbols() -> Result<(), Box<dyn std::error::Error>> {
    let windows = Frame::location(r" at C:\Users\Owner\repos\apps\client\src\desktop\window.rs:21:35");
    let unix = Frame::location("at /home/private/urg/apps/client/src/desktop/window.rs:21:35");
    assert_eq!(windows, unix);
    assert_eq!(unix, Frame::native("apps/client/src/desktop/window.rs", 21, 35));
    assert!(Frame::location("at /home/private/window.rs:12:13").is_none());
    assert!(Frame::location("at apps/client/src/desktop/../../private.rs:4:1").is_none());
    assert!(Frame::location("at apps/client/src/desktop/song.rs:0").is_none());
    assert!(Frame::location("some text at apps/client/src/desktop/song.rs:9:9").is_none());
    let frame = windows.ok_or("recognized location")?;
    let report = Crash::native(100, Cause::Panic, Renderer::Metal, vec![frame; 50]).ok_or("rust crash")?;
    let serialized = report.encode()?;
    assert!(serialized.len() <= CRASH_BYTES && !serialized.contains("Owner"));
    assert_eq!(
        report.report(true, true).stack.ok_or("stack")?.lines().count(),
        MAX_FRAMES
    );
    assert_eq!(Crash::decode(&serialized), Some(report));
    Ok(())
}

#[test]
fn crash_stacks_can_name_every_module_of_the_player() {
    // A module missing from the lists drops its frames from every crash report, so a new file must be added there.
    fn sources(folder: &std::path::Path, prefix: &str, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).expect("the player's sources can be listed") {
            let path = entry.expect("a source entry").path();
            let name = path.file_name().and_then(|name| name.to_str()).expect("a UTF-8 name");
            if path.is_dir() {
                if name != "tests" && !(prefix.is_empty() && name == "web") {
                    sources(&path, &format!("{prefix}{name}/"), found);
                }
            } else if name.ends_with(".rs") && name != "tests.rs" && !(prefix.is_empty() && name == "web.rs") {
                found.push(format!("{prefix}{name}"));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut native = Vec::new();
    sources(&root.join("src"), "", &mut native);
    let unnamed: Vec<_> = native
        .iter()
        .filter(|path| Frame::native(&format!("apps/client/src/{path}"), 1, 1).is_none())
        .collect();
    assert!(unnamed.is_empty(), "add {unnamed:?} to the native crash sources");
    let unnamed: Vec<_> = std::fs::read_dir(root.join("web"))
        .expect("the web sources can be listed")
        .map(|entry| {
            entry
                .expect("a web entry")
                .file_name()
                .into_string()
                .expect("a UTF-8 name")
        })
        .filter(|name| name.ends_with(".mjs") && !WEB_SOURCES.contains(&name.as_str()))
        .collect();
    assert!(unnamed.is_empty(), "add {unnamed:?} to the web crash sources");
}
