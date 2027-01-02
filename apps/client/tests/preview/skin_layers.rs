//! Draw small synthetic skins, identifying each source from its atlas coordinates and pixels.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::Arc;

use urg_client::skins::Skin;
use urg_renderer::batch::{ATLAS_EDGE, STRIDE};
use urg_resources::conversion::Part;
use urg_resources::mix::{Decision, Mix, Scope, Slot, Variant};
use urg_resources::pack::Pack;

use super::{Layers, Player, Result, Stage};

fn pack(images: &[(&str, u8)]) -> Result<Pack> {
    let mut files = Vec::new();
    for &(path, id) in images {
        let mut bytes = Cursor::new(Vec::new());
        let image = image::RgbaImage::from_pixel(128, 160, image::Rgba([id, 240, 112, 200]));
        image.write_to(&mut bytes, image::ImageFormat::Png)?;
        files.push((path.to_owned(), bytes.into_inner()));
    }
    Ok(Pack::from_files(files)?)
}

fn stage(images: &[(&str, u8)]) -> Result<Stage> {
    let packs = BTreeMap::from([("one".to_owned(), pack(images)?)]);
    let mut stage = Stage::default();
    stage.skin = Some(Arc::new(Skin::build(&Mix::whole("one"), &packs)?));
    Ok(stage)
}

fn chart(notes: &str) -> Result<Player> {
    let text = format!("&first=1\n&inote_5=(120){{4}}{notes},,,,,E\n");
    Ok(Player::read(text.as_bytes(), None, None)?)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Image {
    id: u8,
    placement: [f32; 6],
    tint: [u8; 3],
}

fn images(stage: &mut Stage, player: &Player, at: f64) -> Vec<Image> {
    stage.draw(player, at, [1080.0, 720.0], Layers::default());
    let atlas = stage
        .skin
        .as_ref()
        .and_then(|skin| skin.pixels())
        .expect("a synthetic skin with image data");
    stage
        .batch
        .data()
        .as_chunks::<STRIDE>()
        .0
        .iter()
        .filter(|row| row[6] <= -4.0)
        .map(|row| {
            let x = (-4.0 - row[6]) as u32 % ATLAS_EDGE;
            // An inward-facing Hold flips its strips vertically (see Batch::sprite).
            let v = if row[7] < 0.0 { -1.0 - row[7] } else { row[7] };
            let y = v as u32 % ATLAS_EDGE;
            Image {
                id: atlas.get_pixel(x, y)[0],
                placement: std::array::from_fn(|i| row[i]),
                tint: std::array::from_fn(|i| (255.0 * row[i + 8]).round() as u8),
            }
        })
        .collect()
}

#[test]
fn majdata_ex_layers_preserve_the_underlying_note_and_the_other_pack() -> Result {
    let base = pack(&[
        ("TapSkins/tap.png", 1),
        ("TapSkins/tap_each.png", 2),
        ("TapSkins/tap_break.png", 3),
        ("TapSkins/tap_ex.png", 4),
    ])?;
    let accent = pack(&[("TapSkins/tap_ex.png", 5)])?;
    let mut mix = Mix::whole("one");
    let ex = Slot {
        part: Part::Tap,
        variant: Variant::Ex,
    };
    let bx = Slot {
        variant: Variant::BreakEx,
        ..ex
    };
    mix.assign(Scope::Variant(bx), "two", Decision::Keep, &BTreeMap::new())?;
    let mut drawing = Stage::default();
    let packs = BTreeMap::from([("one".to_owned(), base), ("two".to_owned(), accent)]);
    drawing.skin = Some(Arc::new(Skin::build(&mix, &packs)?));
    for (text, body, mask, tint) in [
        ("1x", 1, 4, [255, 172, 225]),
        ("1x/4h[4:1]", 2, 4, [255, 254, 119]),
        ("1bx", 3, 5, [255, 254, 119]),
    ] {
        let player = chart(text)?;
        let uses = |scope| player.view().skin_uses(scope);
        assert_eq!(uses(Scope::Part(Part::Tap)), 1);
        assert_eq!(uses(Scope::Variant(if mask == 4 { ex } else { bx })), 1);
        let frames = images(&mut drawing, &player, 0.95);
        let [bottom, top] = frames.as_slice() else {
            panic!("{text}: {frames:?}")
        };
        assert_eq!((bottom.id, top.id), (body, mask));
        assert_eq!(bottom.placement, top.placement);
        assert_eq!(bottom.tint, [255; 3]);
        assert_eq!(top.tint, tint);
    }
    Ok(())
}

#[test]
fn partial_ex_packs_leave_the_other_layer_visible_and_stretch_to_the_hold() -> Result {
    let player = chart("1x")?;
    for (file, id) in [("TapSkins/tap.png", 7), ("TapSkins/tap_ex.png", 8)] {
        let mut drawing = stage(&[(file, id)])?;
        assert_eq!(images(&mut drawing, &player, 0.92)[0].id, id);
        assert!(drawing.batch.data().as_chunks::<STRIDE>().0.iter().any(|r| r[6] > -4.0));
    }
    let mut drawing = stage(&[("HoldSkins/hold.png", 1), ("HoldSkins/hold_ex.png", 2)])?;
    let player = chart("2xh[4:4]")?;
    let frames = images(&mut drawing, &player, 1.3);
    let (base, overlay) = frames.split_at(frames.len() / 2);
    assert!(base.len() >= 2, "{frames:?}");
    assert_eq!(base.len(), overlay.len());
    for (image, mask) in base.iter().zip(overlay) {
        assert_eq!((image.id, mask.id), (1, 2));
        assert_eq!(image.placement, mask.placement);
    }
    Ok(())
}

#[test]
fn hold_state_keeps_each_or_break_priority_when_pausing_rewinding_and_disabling_auto() -> Result {
    let mut drawing = stage(&[
        ("HoldSkins/hold.png", 1),
        ("HoldSkins/hold_each.png", 2),
        ("HoldSkins/hold_break.png", 3),
        ("HoldSkins/hold_on.png", 4),
        ("HoldSkins/hold_each_on.png", 5),
        ("HoldSkins/hold_break_on.png", 6),
        ("HoldSkins/hold_ex.png", 7),
        ("HoldSkins/hold_mine.png", 8),
        ("HoldSkins/hold_mine_on.png", 9),
    ])?;
    for (notes, body, active) in [
        ("1h[4:3]", 1, 4),
        ("1h[4:3]/4", 2, 5),
        ("1bh[4:3]/4", 3, 6),
        ("1mh[4:3]/4", 8, 8),
    ] {
        let mut player = chart(notes)?;
        assert_eq!(player.view().skin_uses(Scope::Part(Part::Hold)), 1);
        for (at, expected) in [(1.25, active), (0.99, body), (1.0, active), (2.49, active)] {
            let rows = images(&mut drawing, &player, at);
            assert!(
                !rows.is_empty() && rows.iter().all(|r| r.id == expected),
                "{notes} at {at}: {rows:?}"
            );
        }
        assert!(images(&mut drawing, &player, 2.5).is_empty());
        player.set_auto(false);
        assert_eq!(images(&mut drawing, &player, 1.25)[0].id, body);
    }
    let player = chart("1bxh[4:3]")?;
    let rows = images(&mut drawing, &player, 1.2);
    assert!(rows.iter().any(|r| r.id == 6) && rows.iter().any(|r| r.id == 7));
    assert_eq!(player.view().skin_uses(Scope::Part(Part::Hold)), 1);
    let mut partial = stage(&[("HoldSkins/hold_break.png", 13)])?;
    let active = Slot {
        part: Part::Hold,
        variant: Variant::ActiveBreak,
    };
    let skin = partial.skin.as_ref().ok_or("missing partial skin")?;
    assert_eq!(skin.replacement(active), active.resting());
    assert_eq!(images(&mut partial, &player, 1.25)[0].id, 13);
    Ok(())
}

#[test]
fn only_real_multi_track_heads_use_the_double_star_and_its_own_ex_layer() -> Result {
    let mut drawing = stage(&[
        ("StarSkins/star.png", 1),
        ("StarSkins/star_double.png", 2),
        ("StarSkins/star_each_double.png", 3),
        ("StarSkins/star_break_double.png", 4),
        ("StarSkins/star_ex_double.png", 5),
        ("StarSkins/star_each.png", 6),
        ("TapSkins/tap_mine.png", 7),
        ("TapSkins/tap_break_mine.png", 8),
    ])?;
    for (notes, expected) in [
        ("1-5[4:1]*-3[4:1]", vec![2]),
        ("1x-5[4:1]*-3[4:1]/4", vec![3, 5]),
        ("1bx-5[4:1]*-3[4:1]/4", vec![4, 5]),
        ("1w5[4:1]", vec![1]),
        ("1-5[4:1]*-3m[4:1]", vec![1]),
        ("1-5[4:1]/4m", vec![1, 7]),
        ("1-5[4:1]/4bm", vec![1, 8]),
    ] {
        let player = chart(notes)?;
        let mut ids: Vec<_> = images(&mut drawing, &player, 0.96).into_iter().map(|r| r.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, expected, "{notes}");
    }
    let player = chart("1-5[4:1]*-3[4:1]")?;
    assert_eq!(
        images(&mut drawing, &player, 1.75)
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        [6, 6]
    );
    Ok(())
}
