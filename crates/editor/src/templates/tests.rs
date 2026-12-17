use serde_json::json;

use super::*;

fn spin() -> Template {
    serde_json::from_value(json!({
        "name": "Chorus spin",
        "params": [
            {"name": "beats", "label": "Duration", "kind": {"type": "beats", "default": 8}},
            {"name": "repeats", "kind": {"type": "integer", "default": 2, "min": 1, "max": 8}},
            {"name": "color", "kind": {"type": "color", "default": "#FFFFFF"}},
            {"name": "texture", "kind": {"type": "texture", "default": "fx/spark.png"}},
            {"name": "glow", "kind": {"type": "toggle", "default": false}}
        ],
        "content": {
            "lines": [{"color": {"$param": "color"}, "glow": {"$param": "glow"}}],
            "particles": {"texture": {"$param": "texture"}, "repeat": {"$param": "repeats"}},
            "keys": [
                {"beat": 0, "angle": 0},
                {"beat": {"$param": "beats", "scale": 0.5}, "angle": 180},
                {"beat": {"$param": "beats", "offset": -1}, "angle": 350}
            ],
            "raw": {"$literal": {"$param": "not a placeholder"}}
        }
    }))
    .unwrap()
}

#[test]
fn defaults_fill_every_placeholder() {
    let template = spin();
    assert!(template.check().is_empty(), "{:?}", template.check());
    assert_eq!(template.format, FORMAT);
    let content = template.instantiate(&BTreeMap::new()).unwrap();
    assert_eq!(content["lines"][0], json!({"color": "#FFFFFF", "glow": false}));
    assert_eq!(content["particles"], json!({"texture": "fx/spark.png", "repeat": 2}));
    assert_eq!(content["keys"][1]["beat"], json!(4.0));
    assert_eq!(content["keys"][2]["beat"], json!(7.0));
    assert_eq!(content["raw"], json!({"$param": "not a placeholder"}));
}

#[test]
fn chosen_values_replace_defaults_and_keep_proportions() {
    let values = BTreeMap::from([
        ("beats".to_owned(), json!(16)),
        ("repeats".to_owned(), json!(8)),
        ("color".to_owned(), json!("#FF000080")),
        ("texture".to_owned(), json!("mine/dust.png")),
    ]);
    let content = spin().instantiate(&values).unwrap();
    assert_eq!(content["keys"][1]["beat"], json!(8.0));
    assert_eq!(content["keys"][2]["beat"], json!(15.0));
    assert_eq!(content["particles"]["repeat"], json!(8));
    assert_eq!(content["lines"][0]["color"], json!("#FF000080"));
    assert_eq!(content["particles"]["texture"], json!("mine/dust.png"));
}

#[test]
fn values_are_checked_against_their_parameters() {
    let template = spin();
    let one = |name: &str, value: Value| template.instantiate(&BTreeMap::from([(name.to_owned(), value)]));
    assert_eq!(one("speed", json!(1)), Err(TemplateError::UnknownValue("speed".into())));
    for (name, value) in [
        ("beats", json!(0)),
        ("beats", json!("8")),
        ("repeats", json!(9)),
        ("repeats", json!(1.5)),
        ("color", json!("red")),
        ("color", json!("#FFF")),
        ("texture", json!("../secret.png")),
        ("texture", json!("C:/x.png")),
        ("texture", json!("/abs.png")),
        ("glow", json!(1)),
    ] {
        assert_eq!(
            one(name, value.clone()),
            Err(TemplateError::BadValue(name.into())),
            "{name} {value}"
        );
    }
}

#[test]
fn check_reports_problems_in_order() {
    let template: Template = serde_json::from_value(json!({
        "format": 2,
        "name": "Broken",
        "params": [
            {"name": "Bad", "kind": {"type": "text", "default": ""}},
            {"name": "speed", "kind": {"type": "number", "default": 5, "min": 0, "max": 2}},
            {"name": "speed", "kind": {"type": "number", "default": 1}},
            {"name": "range", "kind": {"type": "integer", "default": 3, "min": 4, "max": 2}},
            {"name": "label", "kind": {"type": "text", "default": "x"}},
            {"name": "spare", "kind": {"type": "toggle", "default": true}}
        ],
        "content": [
            {"$param": "missing"},
            {"$param": "label", "scale": 2},
            {"$param": "speed", "extra": 1},
            {"$param": 3},
            {"$param": "speed", "scale": "big"},
            {"$literal": 1, "other": 2},
            {"a/b": {"$param": "range"}}
        ]
    }))
    .unwrap();
    let problems = template.check();
    assert_eq!(
        problems,
        [
            Problem::Newer { format: 2 },
            Problem::BadName { name: "Bad".into() },
            Problem::BadDefault { name: "speed".into() },
            Problem::DuplicateParam { name: "speed".into() },
            Problem::BadDefault { name: "range".into() },
            Problem::UnknownParam { name: "missing".into() },
            Problem::BadPlaceholder { path: "/1".into() },
            Problem::BadPlaceholder { path: "/2".into() },
            Problem::BadPlaceholder { path: "/3".into() },
            Problem::BadPlaceholder { path: "/4".into() },
            Problem::BadPlaceholder { path: "/5".into() },
            Problem::Unused { name: "Bad".into() },
            // Every placeholder for speed is broken, so none of them counts as a use.
            Problem::Unused { name: "speed".into() },
            Problem::Unused { name: "spare".into() },
        ]
    );
    assert_eq!(
        template.instantiate(&BTreeMap::new()),
        Err(TemplateError::Template(Problem::Newer { format: 2 }))
    );
    assert!(problems.iter().all(|problem| !problem.to_string().is_empty()));
}

#[test]
fn unused_parameters_still_let_a_template_be_filled() {
    let mut template = spin();
    template.params.push(Param {
        name: "spare".into(),
        label: String::new(),
        kind: Kind::Text { default: "x".into() },
    });
    assert_eq!(template.check(), [Problem::Unused { name: "spare".into() }]);
    assert!(template.instantiate(&BTreeMap::new()).is_ok());
}

#[test]
fn pointers_escape_keys() {
    let template: Template = serde_json::from_value(json!({
        "name": "t",
        "content": {"a/b": {"c~d": {"$param": 1}}}
    }))
    .unwrap();
    assert_eq!(
        template.check(),
        [Problem::BadPlaceholder {
            path: "/a~1b/c~0d".into()
        }]
    );
}

#[test]
fn templates_round_trip_through_json() {
    let template = spin();
    let json = serde_json::to_value(&template).unwrap();
    assert_eq!(
        json["params"][1]["kind"],
        json!({"type": "integer", "default": 2, "min": 1, "max": 8})
    );
    assert!(json.get("description").is_none());
    assert_eq!(serde_json::from_value::<Template>(json).unwrap(), template);
}

#[test]
fn colors_and_paths_follow_their_rules() {
    assert!(is_color("#a0B1c2") && is_color("#a0B1c2FF"));
    assert!(!is_color("a0b1c2") && !is_color("#a0b1c") && !is_color("#a0b1cg"));
    assert!(is_asset_path("a.png") && is_asset_path("dir/a b.png"));
    for path in ["", "a//b", "./a", "a/..", "a\\b", "c:a"] {
        assert!(!is_asset_path(path), "{path}");
    }
}
