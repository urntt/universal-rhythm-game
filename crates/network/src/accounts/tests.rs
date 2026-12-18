use super::*;

fn directory() -> Directory {
    let mut directory = Directory::default();
    directory.add_server(Server::new("official.example")).unwrap();
    directory
        .add_account("official.example", Account::new("rin", false))
        .unwrap();
    directory
        .add_account("official.example", Account::new("len", true))
        .unwrap();
    directory
        .add_server(Server {
            allows_guests: true,
            ..Server::new("community.example:8443")
        })
        .unwrap();
    directory.add_server(Server::new("closed.example")).unwrap();
    directory
}

#[test]
fn adding_servers_normalizes_and_refuses_duplicates() {
    let mut directory = directory();
    assert_eq!(
        directory.add_server(Server::new("OFFICIAL.example")),
        Err(Problem::DuplicateServer {
            host: "official.example".into()
        })
    );
    assert!(matches!(
        directory.add_server(Server::new("bad host")),
        Err(Problem::BadHost { .. })
    ));
    let twins = Server {
        accounts: vec![Account::new("a", false), Account::new("a", true)],
        ..Server::new("twins.example")
    };
    assert!(matches!(
        directory.add_server(twins),
        Err(Problem::DuplicateAccount { .. })
    ));
    assert!(directory.server("Official.Example").is_some());
    assert_eq!(directory.servers.len(), 3);
    assert!(directory.check().is_empty());
}

#[test]
fn the_first_account_becomes_active_and_names_are_checked() {
    let mut directory = directory();
    assert_eq!(
        directory.server("official.example").unwrap().active.as_deref(),
        Some("rin")
    );
    assert!(matches!(
        directory.add_account("official.example", Account::new("rin", true)),
        Err(Problem::DuplicateAccount { .. })
    ));
    assert!(matches!(
        directory.add_account("official.example", Account::new(" ", true)),
        Err(Problem::BadAccountName { .. })
    ));
    assert!(matches!(
        directory.add_account("official.example", Account::new("x".repeat(65), true)),
        Err(Problem::BadAccountName { .. })
    ));
    assert!(
        directory
            .add_account("official.example", Account::new("名".repeat(64), true))
            .is_ok()
    );
    assert!(matches!(
        directory.add_account("nowhere.example", Account::new("a", true)),
        Err(Problem::UnknownServer { .. })
    ));
}

#[test]
fn sessions_prefer_the_active_account_then_any_auto_login_then_guests() {
    let mut directory = directory();
    let sessions = |directory: &Directory| {
        directory
            .sessions()
            .into_iter()
            .map(|start| start.session)
            .collect::<Vec<_>>()
    };
    // The active account rin does not sign in by itself, so len does.
    assert_eq!(
        sessions(&directory),
        [Session::Account("len".into()), Session::Guest, Session::SignedOut]
    );
    directory.servers[0].accounts[0].auto_login = true;
    assert_eq!(sessions(&directory)[0], Session::Account("rin".into()));
    directory.switch_account("official.example", None).unwrap();
    assert_eq!(sessions(&directory)[0], Session::Account("rin".into()));
    directory.servers[0]
        .accounts
        .iter_mut()
        .for_each(|account| account.auto_login = false);
    assert_eq!(sessions(&directory)[0], Session::SignedOut);
}

#[test]
fn switching_and_removing_accounts_keep_the_active_one_valid() {
    let mut directory = directory();
    directory.switch_account("official.example", Some("len")).unwrap();
    assert!(matches!(
        directory.switch_account("official.example", Some("miku")),
        Err(Problem::UnknownAccount { .. })
    ));
    assert_eq!(directory.remove_account("official.example", "len").unwrap().name, "len");
    assert_eq!(directory.server("official.example").unwrap().active, None);
    assert!(matches!(
        directory.remove_account("official.example", "len"),
        Err(Problem::UnknownAccount { .. })
    ));
    assert!(directory.check().is_empty());
}

#[test]
fn scores_go_to_the_source_server_and_extra_targets_only() {
    let mut directory = directory();
    directory.default_server = Some("official.example".into());
    let community = directory.upload_targets(Some("Community.Example:8443"));
    assert_eq!(
        community,
        [Upload {
            host: "community.example:8443".into(),
            account: None,
            is_source: true
        }]
    );
    assert!(directory.upload_targets(None).is_empty());

    directory.sync_targets = vec!["official.example".into(), "community.example:8443".into()];
    let hosts: Vec<_> = directory
        .upload_targets(Some("community.example:8443"))
        .into_iter()
        .map(|upload| (upload.host, upload.account, upload.is_source))
        .collect();
    assert_eq!(
        hosts,
        [
            ("community.example:8443".into(), None, true),
            ("official.example".into(), Some("rin".into()), false)
        ]
    );
    // A local chart still goes nowhere, extra targets included.
    assert!(directory.upload_targets(None).is_empty());
    // A source the player never added is still the only place the score goes, with no account yet.
    let unknown = directory.upload_targets(Some("elsewhere.example"));
    assert_eq!(unknown[0].account, None);
    assert_eq!(unknown.len(), 3);
}

#[test]
fn removing_a_server_clears_default_and_targets() {
    let mut directory = directory();
    directory.default_server = Some("community.example:8443".into());
    directory.sync_targets = vec!["community.example:8443".into()];
    directory.remove_server("COMMUNITY.example:8443").unwrap();
    assert_eq!(directory.default_server, None);
    assert!(directory.sync_targets.is_empty());
    assert!(matches!(
        directory.remove_server("community.example:8443"),
        Err(Problem::UnknownServer { .. })
    ));
}

#[test]
fn check_reports_every_problem_in_a_hand_edited_directory() {
    let json = r#"{
        "servers": [
            {"host": "Bad Host"},
            {"host": "a.example", "accounts": [{"name": ""}, {"name": "x"}, {"name": "x"}], "active": "y"},
            {"host": "a.example"}
        ],
        "default_server": "missing.example",
        "sync_targets": ["a.example", "a.example", "gone.example"]
    }"#;
    let directory: Directory = serde_json::from_str(json).unwrap();
    let kinds: Vec<_> = directory
        .check()
        .iter()
        .map(|problem| {
            serde_json::to_value(problem).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "bad_host",
            "bad_account_name",
            "duplicate_account",
            "unknown_account",
            "duplicate_server",
            "unknown_default",
            "bad_sync_target",
            "bad_sync_target"
        ]
    );
    assert_eq!(directory.servers[1].label(), "a.example");
}

#[test]
fn directories_round_trip_through_json() {
    let mut directory = directory();
    directory.servers[1].name = "Community".into();
    directory.default_server = Some("official.example".into());
    let json = serde_json::to_value(&directory).unwrap();
    assert_eq!(json["servers"][0]["active"], "rin");
    assert!(json["servers"][2].get("active").is_none());
    assert_eq!(serde_json::from_value::<Directory>(json).unwrap(), directory);
    assert_eq!(directory.servers[1].label(), "Community");
    let session = serde_json::to_value(Session::Account("rin".into())).unwrap();
    assert_eq!(session, serde_json::json!({"kind": "account", "account": "rin"}));
    assert_eq!(
        serde_json::to_value(Session::Guest).unwrap(),
        serde_json::json!({"kind": "guest"})
    );
}

#[derive(Debug, Clone)]
enum Step {
    AddServer(usize, bool),
    RemoveServer(usize),
    AddAccount(usize, usize, bool),
    RemoveAccount(usize, usize),
    Switch(usize, Option<usize>),
}

const HOSTS: [&str; 3] = ["a.example", "b.example:8443", "[::1]"];
const NAMES: [&str; 3] = ["rin", "len", " "];

fn steps() -> impl proptest::strategy::Strategy<Value = Step> {
    use proptest::prelude::*;
    prop_oneof![
        (0..HOSTS.len(), any::<bool>()).prop_map(|(host, upper)| Step::AddServer(host, upper)),
        (0..HOSTS.len()).prop_map(Step::RemoveServer),
        (0..HOSTS.len(), 0..NAMES.len(), any::<bool>())
            .prop_map(|(host, name, auto)| Step::AddAccount(host, name, auto)),
        (0..HOSTS.len(), 0..NAMES.len()).prop_map(|(host, name)| Step::RemoveAccount(host, name)),
        (0..HOSTS.len(), proptest::option::of(0..NAMES.len())).prop_map(|(host, name)| Step::Switch(host, name)),
    ]
}

proptest::proptest! {
    #[test]
    fn any_edits_keep_the_directory_usable(steps in proptest::collection::vec(steps(), 0..40)) {
        let mut directory = Directory::default();
        for step in steps {
            // A refused edit changes nothing.
            let before = directory.clone();
            let result = match step {
                Step::AddServer(host, upper) => {
                    let host = if upper { HOSTS[host].to_ascii_uppercase() } else { HOSTS[host].to_owned() };
                    directory.add_server(Server::new(host))
                }
                Step::RemoveServer(host) => directory.remove_server(HOSTS[host]).map(drop),
                Step::AddAccount(host, name, auto) => {
                    directory.add_account(HOSTS[host], Account::new(NAMES[name], auto))
                }
                Step::RemoveAccount(host, name) => directory.remove_account(HOSTS[host], NAMES[name]).map(drop),
                Step::Switch(host, name) => directory.switch_account(HOSTS[host], name.map(|name| NAMES[name])),
            };
            if result.is_err() {
                proptest::prop_assert_eq!(&directory, &before);
            }
            proptest::prop_assert_eq!(directory.check(), Vec::new());
            let json = serde_json::to_string(&directory).unwrap();
            proptest::prop_assert_eq!(serde_json::from_str::<Directory>(&json).unwrap(), directory.clone());
            let sessions = directory.sessions();
            proptest::prop_assert_eq!(sessions.len(), directory.servers.len());
            for (start, server) in sessions.iter().zip(&directory.servers) {
                proptest::prop_assert_eq!(&start.host, &server.host);
                if let Session::Account(name) = &start.session {
                    proptest::prop_assert!(server.account(name).is_some_and(|account| account.auto_login));
                }
            }
        }
    }
}
