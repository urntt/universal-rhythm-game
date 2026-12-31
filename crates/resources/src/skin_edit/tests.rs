use super::*;

#[test]
fn every_edit_can_be_undone_and_redone() {
    let original = Description::new("neon", "Neon");
    let mut session = Session::new(original.clone());
    session.apply(Edit::Look {
        part: Part::Tap,
        look: Some(Look::image("tap.png")),
    });
    session.apply(Edit::Placement {
        widget: Widget::Score,
        placement: Some(Placement::at(Anchor::TopRight)),
    });
    session.apply(Edit::Theme {
        theme: Some(Theme::default()),
    });
    session.apply(Edit::Details {
        details: Details {
            name: "Neon Pink".to_owned(),
            author: "Ada".to_owned(),
            version: "1".to_owned(),
            license: Some("CC0-1.0".to_owned()),
        },
    });
    let edited = session.description().clone();
    assert_eq!(edited.name, "Neon Pink");
    assert_eq!(edited.id, "neon");
    assert_eq!(session.counts(), (4, 0));
    while session.undo() {}
    assert_eq!(session.description(), &original);
    assert_eq!(session.counts(), (0, 4));
    while session.redo() {}
    assert_eq!(session.description(), &edited);
}

#[test]
fn edits_that_change_nothing_are_not_kept_and_new_edits_drop_the_redo() {
    let mut session = Session::new(Description::new("neon", "Neon"));
    session.apply(Edit::Theme { theme: None });
    assert_eq!(session.counts(), (0, 0));
    let tap = |path: &str| Edit::Look {
        part: Part::Tap,
        look: Some(Look::image(path)),
    };
    session.apply(tap("a.png"));
    session.apply(tap("b.png"));
    assert!(session.undo());
    session.apply(tap("c.png"));
    assert!(!session.redo());
    assert_eq!(session.counts(), (2, 0));
    assert_eq!(
        session.into_description().parts[&Part::Tap].image.as_deref(),
        Some("c.png")
    );
}

#[test]
fn the_undo_history_is_bounded() {
    let mut session = Session::new(Description::new("neon", "Neon"));
    for index in 0..=MAX_UNDO {
        session.apply(Edit::Look {
            part: Part::Tap,
            look: Some(Look::image(&format!("{index}.png"))),
        });
    }
    assert_eq!(session.counts(), (MAX_UNDO, 0));
}

#[test]
fn dropped_widgets_take_the_nearest_point() {
    let mut combo = Placement::at(Anchor::Center);
    combo.scale = 1.5;
    let placed = drop_at(&combo, [1800.0, 60.0], 1920.0, 1080.0);
    assert_eq!(placed.anchor, Anchor::TopRight);
    assert_eq!(placed.offset, [-0.111, 0.056]);
    assert!((placed.scale - 1.5).abs() < f64::EPSILON);
    let back = placed.position(1920.0, 1080.0);
    assert!((back[0] - 1800.0).abs() < 1.0 && (back[1] - 60.0).abs() < 1.0);
    let outside = drop_at(&combo, [-50.0, 2000.0], 1920.0, 1080.0);
    assert_eq!((outside.anchor, outside.offset), (Anchor::BottomLeft, [0.0, 0.0]));
    assert_eq!(drop_at(&combo, [0.0, 0.0], 0.0, 0.0).offset, [0.0, 0.0]);
}

#[test]
fn a_screen_with_no_usable_size_puts_the_widget_in_its_corner() {
    let combo = Placement::at(Anchor::Center);
    for (point, width, height) in [
        ([10.0, 10.0], -100.0, 50.0),
        ([10.0, 10.0], f64::NAN, f64::NAN),
        ([f64::NAN, f64::NAN], 1920.0, 1080.0),
    ] {
        let placed = drop_at(&combo, point, width, height);
        assert!(
            placed.offset.iter().all(|share| share.is_finite()),
            "{point:?} on {width} by {height}"
        );
    }
}
