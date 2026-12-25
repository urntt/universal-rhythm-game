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
