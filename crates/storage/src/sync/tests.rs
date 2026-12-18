use super::*;

#[test]
fn new_settings_keep_large_files_on_the_device() {
    let settings = Settings::new(Target::Official);
    let on: Vec<_> = settings.categories.iter().copied().collect();
    assert_eq!(
        on,
        [
            Category::Settings,
            Category::Input,
            Category::Scores,
            Category::Library,
            Category::Practice,
            Category::Presets
        ]
    );
    assert!(settings.syncs(Category::Scores));
    assert!(!settings.syncs(Category::Recordings));
    assert!(!Settings::default().syncs(Category::Scores));
    assert_eq!(settings.mode, Mode::Automatic);
    assert!(!settings.wifi_only);
}

#[test]
fn timing_follows_mode_network_and_wifi_only() {
    let mut settings = Settings::new(Target::Official);
    assert_eq!(settings.when(Network::Wifi, false), Timing::Now);
    assert_eq!(settings.when(Network::Metered, false), Timing::Now);
    assert_eq!(settings.when(Network::Offline, false), Timing::WaitForConnection);
    settings.wifi_only = true;
    assert_eq!(settings.when(Network::Metered, false), Timing::WaitForWifi);
    assert_eq!(settings.when(Network::Metered, true), Timing::Now);
    assert_eq!(settings.when(Network::Offline, true), Timing::WaitForConnection);
    settings.mode = Mode::Manual;
    assert_eq!(settings.when(Network::Wifi, false), Timing::Idle);
    assert_eq!(settings.when(Network::Wifi, true), Timing::Now);
    settings.categories.clear();
    assert_eq!(settings.when(Network::Wifi, true), Timing::Idle);
    assert_eq!(Settings::default().when(Network::Wifi, true), Timing::Idle);
}

#[test]
fn targets_need_https_and_a_bucket() {
    assert_eq!(Target::Official.check(), None);
    assert_eq!(
        Target::Server {
            host: "sync.example:8443".into()
        }
        .check(),
        None
    );
    assert_eq!(Target::Server { host: "".into() }.check(), Some(Problem::BadHost));
    assert_eq!(Target::Server { host: "a/b".into() }.check(), Some(Problem::BadHost));
    assert_eq!(
        Target::Server {
            host: "Sync.Example".into()
        }
        .check(),
        None
    );
    for host in ["sync..example", "sync.example:0", " sync.example", "[1:2]"] {
        assert_eq!(
            Target::Server { host: host.into() }.check(),
            Some(Problem::BadHost),
            "{host}"
        );
    }
    assert_eq!(
        Target::WebDav {
            url: "https://dav.example/urg".into()
        }
        .check(),
        None
    );
    assert_eq!(
        Target::WebDav {
            url: "http://dav.example".into()
        }
        .check(),
        Some(Problem::NotHttps)
    );
    let dav = |url: &str| Target::WebDav { url: url.into() }.check();
    for url in [
        "HTTPS://Dav.Example/urg",
        "https://dav.example:8443",
        "https://[::1]/dav?x=1#y",
    ] {
        assert_eq!(dav(url), None, "{url}");
    }
    assert_eq!(dav("https:/"), Some(Problem::NotHttps));
    for url in [
        "https://  ",
        "https://",
        "https:///urg",
        "https://dav..example",
        "https://user:secret@dav.example",
        "https://dav.example/my files",
        "https://dav.example:0/",
    ] {
        assert_eq!(dav(url), Some(Problem::BadAddress), "{url}");
    }
    let s3 = |endpoint: &str, bucket: &str| Target::S3 {
        endpoint: endpoint.into(),
        bucket: bucket.into(),
        prefix: String::new(),
    };
    assert_eq!(s3("https://s3.example", "urg").check(), None);
    assert_eq!(s3("https://s3.example", " ").check(), Some(Problem::MissingBucket));
    assert_eq!(s3("ftp://s3.example", "urg").check(), Some(Problem::NotHttps));
    assert_eq!(s3("https://s3..example", "urg").check(), Some(Problem::BadAddress));
}

#[test]
fn device_settings_are_never_synced() {
    for key in [
        "audio.latency",
        "audio.latency.offset",
        "calibration.touch",
        "display.screen.dpi",
        "hardware",
        "device.name",
    ] {
        assert!(is_device_setting(key), "{key}");
    }
    for key in [
        "audio.volume",
        "audio.latencyish",
        "display.theme",
        "calibrations",
        "language",
    ] {
        assert!(!is_device_setting(key), "{key}");
    }
}

#[test]
fn reconcile_copies_one_sided_changes() {
    let library = Category::Library;
    assert_eq!(reconcile(library, Some("a"), Some("a"), Some("a")), Action::Nothing);
    assert_eq!(reconcile(library, Some("a"), Some("b"), Some("b")), Action::Nothing);
    assert_eq!(reconcile(library, Some("a"), Some("b"), Some("a")), Action::Upload);
    assert_eq!(reconcile(library, Some("a"), Some("a"), Some("b")), Action::Download);
    assert_eq!(reconcile(library, None, Some("a"), None), Action::Upload);
    assert_eq!(reconcile(library, None, None, Some("a")), Action::Download);
    assert_eq!(reconcile(library, Some("a"), None, Some("a")), Action::DeleteRemote);
    assert_eq!(reconcile(library, Some("a"), Some("a"), None), Action::DeleteLocal);
    assert_eq!(reconcile(library, Some("a"), None, None), Action::Nothing);
}

#[test]
fn reconcile_asks_about_two_sided_changes_unless_records_merge() {
    assert_eq!(
        reconcile(Category::Library, Some("a"), Some("b"), Some("c")),
        Action::Conflict
    );
    assert_eq!(
        reconcile(Category::Library, None, Some("b"), Some("c")),
        Action::Conflict
    );
    assert_eq!(
        reconcile(Category::Scores, Some("a"), Some("b"), Some("c")),
        Action::Merge
    );
    assert_eq!(
        reconcile(Category::Recordings, None, Some("b"), Some("c")),
        Action::Merge
    );
    // A change wins over a deletion on the other side.
    assert_eq!(reconcile(Category::Library, Some("a"), Some("b"), None), Action::Upload);
    assert_eq!(
        reconcile(Category::Projects, Some("a"), None, Some("c")),
        Action::Download
    );
}

#[test]
fn settings_round_trip_through_json() {
    let mut settings = Settings::new(Target::S3 {
        endpoint: "https://s3.example".into(),
        bucket: "urg".into(),
        prefix: "me".into(),
    });
    settings.mode = Mode::Manual;
    let json = serde_json::to_value(&settings).unwrap();
    assert_eq!(json["target"]["kind"], "s3");
    assert_eq!(json["mode"], "manual");
    assert_eq!(serde_json::from_value::<Settings>(json).unwrap(), settings);
    let off: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(off, Settings::default());
}

#[test]
fn categories_cover_visions_list_once() {
    let unique: BTreeSet<_> = Category::ALL.into_iter().collect();
    assert_eq!(unique.len(), Category::ALL.len());
    let merging: Vec<_> = Category::ALL.into_iter().filter(|category| category.merges()).collect();
    assert_eq!(merging, [Category::Scores, Category::Recordings]);
}
