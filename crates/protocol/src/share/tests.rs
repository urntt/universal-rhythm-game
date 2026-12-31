use proptest::prelude::*;

use super::*;

#[test]
fn every_kind_reads_back_from_both_addresses() {
    let links = [
        Link::Song { song: "s1".into() },
        Link::Chart { chart: "c/1".into() },
        Link::Play {
            chart: "c1".into(),
            playfield: Some("falling".into()),
            rules: None,
        },
        Link::Practice {
            chart: "c1".into(),
            from: 0.0,
            to: 8.25,
            rate: None,
        },
        Link::Replay { replay: "r1".into() },
        Link::Score { score: "p1".into() },
        Link::Playlist { playlist: "l1".into() },
        Link::Resource {
            resource: "皮肤".into(),
        },
    ];
    for link in links {
        let web = web_address("example.org:8443", &link).unwrap();
        assert!(web.starts_with(&format!("https://example.org:8443/s/{}/", link.kind())));
        let opened = parse(&web).unwrap();
        assert_eq!((opened.link, opened.is_app), (link.clone(), false));
        let app = app_address("example.org:8443", &link).unwrap();
        assert_eq!(app.strip_prefix("urg"), web.strip_prefix("https"));
        assert!(parse(&app).unwrap().is_app);
    }
}

#[test]
fn unknown_settings_and_fragments_are_left_out() {
    let opened = parse("https://example.org/s/play/c1?mods=hidden&playfield=ring#top").unwrap();
    assert_eq!(
        opened.link,
        Link::Play {
            chart: "c1".into(),
            playfield: Some("ring".into()),
            rules: None
        }
    );
    assert_eq!(opened.server, "example.org");
}

#[test]
fn addresses_that_are_not_share_links_are_refused() {
    assert_eq!(parse("http://example.org/s/song/a"), Err(ShareError::NotShareLink));
    assert_eq!(parse("https://example.org/songs/a"), Err(ShareError::NotShareLink));
    assert_eq!(parse("https://example.org/s/song/a/b"), Err(ShareError::NotShareLink));
    assert_eq!(parse("https://example.org"), Err(ShareError::NotShareLink));
    assert_eq!(
        parse("https://user@example.org/s/song/a"),
        Err(ShareError::BadServer("user@example.org".into()))
    );
    assert_eq!(
        parse("urg://example.org/s/room/a"),
        Err(ShareError::UnknownKind("room".into()))
    );
    assert_eq!(parse("urg://example.org/s/song/"), Err(ShareError::MissingId));
    assert_eq!(parse("urg://example.org/s/song/%2"), Err(ShareError::BadEncoding));
    assert_eq!(parse("urg://example.org/s/song/%FF"), Err(ShareError::BadEncoding));
    assert_eq!(parse("urg://example.org/s/song/%+F"), Err(ShareError::BadEncoding));
    assert_eq!(
        parse("urg://example.org/s/practice/c?from=3"),
        Err(ShareError::MissingValue("to"))
    );
    assert_eq!(
        parse("urg://example.org/s/practice/c?from=3&to=2"),
        Err(ShareError::BadValue("to"))
    );
    assert_eq!(
        parse("urg://example.org/s/practice/c?from=0&to=2&rate=0"),
        Err(ShareError::BadValue("rate"))
    );
    assert_eq!(
        parse("urg://example.org/s/practice/c?from=x&to=2"),
        Err(ShareError::BadValue("from"))
    );
    assert_eq!(
        web_address("example.org/x", &Link::Song { song: "a".into() }),
        Err(ShareError::BadServer("example.org/x".into()))
    );
    assert_eq!(
        web_address("example.org", &Link::Song { song: String::new() }),
        Err(ShareError::MissingId)
    );
}

#[test]
fn servers_are_host_names_kept_in_lower_case() {
    let song = Link::Song { song: "a".into() };
    assert_eq!(
        web_address("URG.Example.org:8443", &song).unwrap(),
        "https://urg.example.org:8443/s/song/a"
    );
    assert_eq!(parse("urg://Example.ORG/s/song/a").unwrap().server, "example.org");
    assert_eq!(
        parse("https://[fe80::1]:8080/s/song/a").unwrap().server,
        "[fe80::1]:8080"
    );
    for server in ["example..org", "-example.org", "example.org:0", "a:b:c", "[1:2]", ""] {
        assert_eq!(
            web_address(server, &song),
            Err(ShareError::BadServer(server.into())),
            "{server}"
        );
        assert_eq!(
            parse(&format!("https://{server}/s/song/a")),
            Err(ShareError::BadServer(server.into())),
            "{server}"
        );
    }
}

proptest! {
    #[test]
    fn any_id_and_rules_survive_the_trip(id in ".{1,24}", rules in proptest::option::of(".{0,12}")) {
        let link = Link::Play { chart: id, playfield: None, rules };
        let opened = parse(&web_address("example.org", &link).unwrap()).unwrap();
        prop_assert_eq!(opened.link, link);
    }

    #[test]
    fn practice_times_survive_the_trip(from in 0.0..1000.0_f64, length in 0.001..100.0_f64, rate in 0.1..4.0_f64) {
        let link = Link::Practice { chart: "c".into(), from, to: from + length, rate: Some(rate) };
        let opened = parse(&app_address("example.org", &link).unwrap()).unwrap();
        prop_assert_eq!(opened.link, link);
    }
}
