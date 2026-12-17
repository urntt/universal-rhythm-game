//! The JSON Schemas of `.urs` pack descriptions in `schemas/urs/` and of plugin manifests in `schemas/urp/` must
//! match the Rust types, accept what the readers accept and reject what they reject (D213).
//!
//! After changing `urg_resources::urs::Description` or `urg_plugin::package::Description`, run
//! `URG_UPDATE_SCHEMA=1 cargo test -p urg-tests --test pack_schemas` to rewrite the files, then review the diff.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// A schema file, how to generate it, and its title.
struct SchemaFile {
    path: &'static str,
    title: &'static str,
    generate: fn() -> schemars::Schema,
}

const URS: SchemaFile = SchemaFile {
    path: "schemas/urs/pack-1.schema.json",
    title: "Universal Rhythm Game resource pack description (pack.json)",
    generate: || schemars::schema_for!(urg_resources::urs::Description),
};

const URP: SchemaFile = SchemaFile {
    path: "schemas/urp/plugin.schema.json",
    title: "Universal Rhythm Game plugin manifest (plugin.json)",
    generate: || schemars::schema_for!(urg_plugin::package::Description),
};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn generated(file: &SchemaFile) -> Value {
    let mut schema = (file.generate)();
    let id = format!("https://github.com/urntt/universal-rhythm-game/{}", file.path);
    schema.insert("$id".into(), id.into());
    schema.insert("title".into(), file.title.into());
    schema.to_value()
}

fn committed(file: &SchemaFile) -> Value {
    let text = std::fs::read_to_string(repository().join(file.path)).expect("the schema file exists");
    serde_json::from_str(&text).expect("the committed schema is JSON")
}

fn check_committed(file: &SchemaFile) {
    let generated = generated(file);
    let path = repository().join(file.path);
    if std::env::var_os("URG_UPDATE_SCHEMA").is_some() {
        // Four-space indentation, as the EditorConfig asks for JSON files.
        let mut bytes = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
        serde::Serialize::serialize(&generated, &mut serializer).expect("the schema serializes");
        bytes.push(b'\n');
        std::fs::create_dir_all(path.parent().expect("the path has a folder")).expect("the folder exists");
        std::fs::write(&path, bytes).expect("the schema file is writable");
        return;
    }
    assert!(
        committed(file) == generated,
        "{} is out of date; rerun with URG_UPDATE_SCHEMA=1 and review the diff",
        file.path
    );
}

#[test]
fn committed_schemas_match_the_types() {
    check_committed(&URS);
    check_committed(&URP);
}

fn full_pack() -> Value {
    json!({
        "format": 1,
        "id": "neon",
        "name": "Neon",
        "author": "Someone",
        "version": "2.0",
        "license": "CC-BY-4.0",
        "based_on": "Made from Default",
        "parts": {
            "tap": {"image": "tap.png", "frames": 4, "scale": 1.5, "anchor": [0.5, 1.0], "tint": "#FF8800",
                "opacity": 0.8},
            "tap_sound": {"sound": "tap.wav"}
        },
        "hud": {
            "combo": {"anchor": "top", "offset": [0.0, 0.05], "scale": 1.2},
            "pause": {"anchor": "top_right", "is_shown": false}
        },
        "theme": {
            "brightness": "dark",
            "accent": {"from": "fixed", "color": "#3366FF"},
            "backdrop": {"kind": "image", "path": "back.png"}
        }
    })
}

fn full_plugin() -> Value {
    json!({
        "id": "com.example.metronome",
        "name": "Metronome",
        "version": "1.2.0",
        "api": "^0.1",
        "permissions": ["chart_read", "audio"],
        "dependencies": {"com.example.base": ">=1.0"},
        "entries": [
            {"kind": "lua", "path": "main.lua"},
            {"kind": "native", "path": "lib/metronome.so", "platforms": ["linux-x86_64"]}
        ]
    })
}

#[test]
fn what_the_readers_accept_matches_the_schemas() {
    let urs = jsonschema::validator_for(&committed(&URS)).expect("the pack schema is valid");
    let urp = jsonschema::validator_for(&committed(&URP)).expect("the plugin schema is valid");
    for pack in [full_pack(), json!({"id": "a", "name": "A"})] {
        let read: urg_resources::urs::Description = serde_json::from_value(pack.clone()).expect("the pack reads");
        assert!(urs.is_valid(&pack), "the schema rejects {pack}");
        let written = serde_json::to_value(&read).expect("the pack writes");
        assert!(urs.is_valid(&written), "the schema rejects the written {written}");
    }
    let plugin = full_plugin();
    let read: urg_plugin::package::Description = serde_json::from_value(plugin.clone()).expect("the plugin reads");
    assert!(urp.is_valid(&plugin), "the schema rejects {plugin}");
    assert!(urp.is_valid(&serde_json::to_value(&read).expect("the plugin writes")));
}

#[test]
fn what_the_readers_reject_the_schemas_reject() {
    let urs = jsonschema::validator_for(&committed(&URS)).expect("the pack schema is valid");
    let mut bad_packs = Vec::new();
    for (pointer, value) in [
        ("/parts/tap/tint", json!("orange")),
        ("/parts/unknown_part", json!({"image": "a.png"})),
        ("/hud/combo/anchor", json!("somewhere")),
        ("/theme/accent", json!({"from": "nowhere"})),
        ("/id", json!(3)),
    ] {
        let mut pack = full_pack();
        let (parent, key) = pointer.rsplit_once('/').expect("a pointer has a parent");
        pack.pointer_mut(parent)
            .and_then(Value::as_object_mut)
            .expect("the parent is an object")
            .insert(key.to_owned(), value);
        bad_packs.push(pack);
    }
    bad_packs.push(json!({"name": "No ID"}));
    for pack in bad_packs {
        assert!(
            serde_json::from_value::<urg_resources::urs::Description>(pack.clone()).is_err(),
            "the reader accepts {pack}"
        );
        assert!(!urs.is_valid(&pack), "the schema accepts {pack}");
    }
    let urp = jsonschema::validator_for(&committed(&URP)).expect("the plugin schema is valid");
    for (key, value) in [
        ("permissions", json!(["everything"])),
        ("entries", json!([{"kind": "python", "path": "a.py"}])),
        ("version", json!(1)),
    ] {
        let mut plugin = full_plugin();
        plugin[key] = value;
        assert!(
            serde_json::from_value::<urg_plugin::package::Description>(plugin.clone()).is_err(),
            "the reader accepts {plugin}"
        );
        assert!(!urp.is_valid(&plugin), "the schema accepts {plugin}");
    }
}
