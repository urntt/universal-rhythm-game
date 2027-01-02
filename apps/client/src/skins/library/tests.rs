use std::io::Write;

use urg_resources::conversion::Part;
use urg_resources::mix::Problem;

use super::*;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn sample() -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    let image = image::RgbaImage::from_pixel(14, 7, image::Rgba([20, 200, 101, 240]));
    image.write_to(&mut bytes, image::ImageFormat::Png)?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let info = b"name: Test\nhitFx: [1,1]\nholdAtlas: [1,1]\nholdAtlasMH: [1,1]\n";
    for (name, body) in [
        ("info.yml", info.as_slice()),
        ("flick_mh.png", bytes.get_ref().as_slice()),
        ("flick.png", b"bad".as_slice()),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(body)?;
    }
    Ok(zip.finish()?.into_inner())
}

#[test]
fn removing_a_pack_does_not_forget_its_exact_selections_or_scale() -> Result {
    let mut media = Catalog::default();
    let archive = sample()?;
    let installed = media.install(&archive)?;
    let slot = Slot::note(Part::Flick, true);
    let regular = Slot::normal(Part::Flick);
    let scope = Scope::Variant(slot);
    assert_eq!(installed.slots, [slot]);
    assert_eq!(installed.invalid, [regular]);
    assert_eq!(media.install(&archive)?.id, installed.id);
    assert!(media.install(b"invalid").is_err());
    assert_eq!(media.entries().count(), 1);

    let mut profile = Profile {
        mix: Mix::whole(&installed.id),
        ..Profile::default()
    };
    let normal = media.prepare(&profile)?;
    assert_eq!(normal.sprite(regular), Err(Problem::Invalid));
    profile.note_size = 175;
    let before = media.prepare(&profile)?;
    assert_eq!(
        before.sprite(slot).map_err(|_| "scaled")?.scale,
        normal.sprite(slot).map_err(|_| "original")?.scale * 1.75
    );
    media.remove(&installed.id);
    let missing = media.prepare(&profile)?;
    assert!(missing.pixels().is_none());
    assert_eq!(missing.sprite(slot), Err(Problem::Uninstalled));
    let counts = Counts::from([(slot, 46), (regular, 3)]);
    let choices = media.selections(&profile, &counts);
    let row = choices.iter().find(|row| row.scope == scope).ok_or("lost choice")?;
    assert_eq!(row.selected.as_ref(), Some(&installed.id));
    assert_eq!(row.count, 46);
    assert!(row.available.is_empty());
    assert_eq!(media.install(&archive)?.id, installed.id);
    let restored = media.prepare(&profile)?;
    assert_eq!(before.pixels(), restored.pixels());
    assert_eq!(before.sprite(slot), restored.sprite(slot));
    Ok(())
}

#[test]
fn current_preset_and_explicit_targets_are_distinct_across_difficulties_and_layouts() -> Result {
    use Assignment::*;
    use PlayfieldKind::*;

    let chart = Context::new(Ring, Some("pack"), "master");
    let other = Context::new(Ring, Some("pack"), "remaster");
    let switched = Context::new(Lines, Some("pack"), "master");
    let counts = Counts::default();
    let mut book = Book::default();
    for (target, name) in [(Global, " Base "), (Playfield, "Ring"), (Chart, "Level")] {
        book = book.edited(
            &chart,
            &counts,
            Edit::Copy {
                target,
                name: name.into(),
            },
        )?;
    }
    assert_eq!(book.current(&chart), ("Level", Chart));
    assert_eq!(book.assigned(&chart, Global), Some("Base"));
    assert_eq!(book.assigned(&chart, Playfield), Some("Ring"));
    assert_eq!(book.current(&other), ("Ring", Playfield));
    assert_eq!(book.current(&switched), ("Level", Chart));
    book = book.edited(
        &chart,
        &counts,
        Edit::Use {
            target: Chart,
            name: Some(String::new()),
        },
    )?;
    assert_eq!(book.current(&switched), ("", Chart));
    book = book.edited(
        &chart,
        &counts,
        Edit::Use {
            target: Chart,
            name: None,
        },
    )?;
    assert_eq!(book.current(&chart), ("Ring", Playfield));
    assert_eq!(book.current(&switched), ("Base", Global));
    let saved = serde_json::to_string(&book)?;
    assert_eq!(serde_json::from_str::<Book>(&saved)?, book);
    Ok(())
}

#[test]
fn cancelling_a_conflict_or_rejecting_an_edit_leaves_the_active_preset_intact() -> Result {
    let context = Context::new(PlayfieldKind::Lines, None, "preview");
    let slot = Slot::note(Part::Tap, true);
    let counts = Counts::from([(slot, 17)]);
    let pick = |scope, id: &str, decision| Edit::Pick {
        scope,
        id: id.to_owned(),
        decision,
    };
    let book = Book::default().edited(&context, &counts, pick(Scope::Variant(slot), "A", Decision::Ask))?;
    let select = |decision| book.edited(&context, &counts, pick(Scope::Whole, "B", decision));
    let Err(EditError::Conflicts(conflict)) = select(Decision::Ask) else {
        return Err("no prompt".into());
    };
    assert_eq!(conflict.affected, 17);
    let saved = |book: &Book| {
        book.profile(&context)
            .mix
            .selected(Scope::Variant(slot))
            .map(str::to_owned)
    };
    assert_eq!(saved(&select(Decision::Replace)?).as_deref(), Some("B"));
    assert_eq!(saved(&select(Decision::Keep)?).as_deref(), Some("A"));
    for edit in [
        Edit::Scale {
            component: Component::Notes,
            percent: 201,
        },
        Edit::Scale {
            component: Component::Effects,
            percent: 24,
        },
        Edit::Scale {
            component: Component::Tracks,
            percent: 100,
        },
        Edit::Priority {
            component: Some(Component::Theme),
            prefer: None,
        },
        pick(Scope::Component(Component::Theme), "A", Decision::Keep),
        pick(Scope::Whole, "", Decision::Keep),
    ] {
        assert_eq!(book.edited(&context, &counts, edit), Err(EditError::Invalid));
    }
    let copy = |target, name: &str| Edit::Copy {
        target,
        name: name.to_owned(),
    };
    assert_eq!(
        book.edited(&context, &counts, copy(Assignment::Chart, "A")),
        Err(EditError::NoChart)
    );
    for name in ["  ", "A\nB", &"x".repeat(49)] {
        assert_eq!(
            book.edited(&context, &counts, copy(Assignment::Global, name)),
            Err(EditError::Name)
        );
    }
    let copied = book.edited(&context, &counts, copy(Assignment::Global, "A"))?;
    assert_eq!(
        copied.edited(&context, &counts, copy(Assignment::Playfield, " A ")),
        Err(EditError::Name)
    );
    assert_eq!(saved(&book).as_deref(), Some("A"));
    Ok(())
}
