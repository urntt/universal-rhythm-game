use image::{ImageFormat, Rgba};
use urg_resources::mix::Decision;

use super::*;

fn image(width: u32, height: u32, red: u8) -> Vec<u8> {
    let pixels = RgbaImage::from_pixel(width, height, Rgba([red, 55, 189, 220]));
    let mut bytes = Cursor::new(Vec::new());
    pixels.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

fn file(path: &str, data: Vec<u8>) -> (String, Vec<u8>) {
    (path.to_owned(), data)
}

fn base() -> Mix {
    let mut mix = Mix::default();
    mix.assign(Scope::Whole, "first", Decision::Keep, &BTreeMap::new())
        .unwrap();
    mix
}

#[test]
fn a_partial_skin_changes_only_the_selected_variants_and_keeps_its_own_frames() {
    let info = "hitFx: [3, 2]\nholdAtlas: [2, 2]\nholdAtlasMH: [2, 4]\nholdRepeat: true\nhitFxScale: 1.5";
    let mut broken = image(14, 8, 255);
    broken.truncate(broken.len() / 2);
    let first = Pack::from_files(vec![
        file("info.yml", info.as_bytes().to_vec()),
        file("flick.png", image(10, 6, 30)),
        file("flick_mh.png", image(10, 6, 45)),
        file("hold_mh.png", image(10, 8, 80)),
        file("hold.png", image(10, 3, 90)),
        file("click.png", broken),
        file("hit_fx.png", image(19, 9, 60)),
    ])
    .unwrap();
    let second = Pack::from_files(vec![
        file("info.yml", info.as_bytes().to_vec()),
        file("flick_mh.png", image(14, 10, 240)),
    ])
    .unwrap();
    let multi = Slot::note(Part::Flick, true);
    let mut mix = base();
    mix.assign(Scope::Variant(multi), "second", Decision::Keep, &BTreeMap::new())
        .unwrap();
    let mut packs = BTreeMap::from([("first".to_owned(), first)]);
    let early = Skin::build(&mix, &packs).unwrap();
    assert_eq!(early.sprite(multi), Err(Problem::Uninstalled));
    packs.insert("second".to_owned(), second);
    let skin = Skin::build(&mix, &packs).unwrap();
    let pixels = skin.pixels().unwrap();
    for (slot, red) in [(multi, 240), (Slot::normal(Part::Flick), 30)] {
        let region = skin.sprite(slot).unwrap().frame(0);
        let [r, g, b, a] = pixels.get_pixel(region.x, region.y).0;
        assert_eq!([r, g, b, a], [red, 55, 189, 220]);
    }
    assert_eq!(skin.sprite(Slot::normal(Part::Tap)), Err(Problem::Invalid));
    assert_eq!(skin.sprite(Slot::normal(Part::Drag)), Err(Problem::Missing));
    assert_eq!(skin.sprite(Slot::normal(Part::Hold)), Err(Problem::Invalid));
    let caps = skin.sprite(Slot::note(Part::Hold, true)).unwrap().stretch.unwrap();
    assert_eq!((caps.tail, caps.head, caps.repeat), (2, 4, true));
    let effect = skin.sprite(Slot::normal(Part::HitEffect)).unwrap();
    assert_eq!(effect.scale, 1.5);
    let last = effect.frame(5);
    assert_eq!(last.x, effect.region.x + 12);
    assert_eq!(last.y, effect.region.y + 4);
    assert_eq!([last.width, last.height], [6, 4]);
    assert_eq!(effect.frame(6), effect.frame(0));
}

#[test]
fn one_file_uses_one_rectangle_and_independent_drawing_parameters() {
    let description = br#"{
        "id":"x","name":"x","parts":{
            "tap":{"image":"a.png","scale":1.5,"frames":3},
            "flick":{"image":"a.png","anchor":[0.2,0.8],"opacity":0.4},
            "drag":{"image":"a.png","frames":1000}
        }
    }"#;
    let pack = Pack::from_files(vec![
        file("pack.json", description.to_vec()),
        file("a.png", image(24, 5, 1)),
    ])
    .unwrap();
    let skin = Skin::build(&base(), &BTreeMap::from([("first".to_owned(), pack)])).unwrap();
    assert_eq!(skin.pixels().unwrap().dimensions(), (24, 5));
    let tap = skin.sprite(Slot::normal(Part::Tap)).unwrap();
    let flick = skin.sprite(Slot::normal(Part::Flick)).unwrap();
    assert_eq!(tap.region, flick.region);
    assert_eq!(tap.frame(2).x, 16);
    assert_eq!(tap.scale, 1.5);
    assert_eq!(flick.anchor, [0.2, 0.8]);
    assert_eq!(flick.opacity, 0.4);
    assert_eq!(skin.sprite(Slot::normal(Part::Drag)), Err(Problem::Invalid));
}

#[test]
fn too_large_images_and_mixes_are_refused_before_allocating_a_texture() {
    assert!(matches!(Input::new(&image(4097, 1, 1)), Err(Problem::Invalid)));
    let input = |size| {
        (
            ("p", "entry"),
            Input {
                bytes: &[],
                region: Region {
                    x: 0,
                    y: 0,
                    width: size,
                    height: size,
                },
            },
        )
    };
    let mut too_large = [input(4096), input(1)];
    assert_eq!(
        place(too_large.iter_mut().map(|(_, input)| &mut input.region)),
        Err(AtlasError::TooLarge)
    );
    let mut enough = [input(2048), input(2048), input(2048), input(2048)];
    assert_eq!(
        place(enough.iter_mut().map(|(_, input)| &mut input.region)),
        Ok((4096, 4096))
    );
    assert_eq!(enough[3].1.region.y, 2048);
}

#[test]
fn line_colors_mix_without_any_hit_animation_and_fall_back_individually() {
    let pack = |colors: &str| {
        let info = format!("hitFx: [1, 1]\nholdAtlas: [2, 2]\nholdAtlasMH: [2, 4]\n{colors}");
        Pack::from_files(vec![
            file("info.yml", info.as_bytes().to_vec()),
            file("click.png", image(10, 6, 30)),
        ])
        .unwrap()
    };
    let first = pack("colorPerfect: '#80ab1223'\ncolorGood: '#cdeeff'");
    let second = pack("colorGood: '#44112233'");
    let mut packs = BTreeMap::from([("first".to_string(), first), ("second".to_string(), second)]);
    let mut mix = base();
    let [ap, fc] = Skin::LINE_COLORS;
    let red = Tint::from_argb(0x80ab1223);
    let blue = Tint::from_argb(0x44112233);
    assert_eq!(
        Skin::build(&mix, &packs).unwrap().line_colors(),
        [red, Tint::from_argb(0xffcdeeff)]
    );
    mix.assign(Scope::Variant(fc), "second", Decision::Keep, &BTreeMap::new())
        .unwrap();
    let skin = Skin::build(&mix, &packs).unwrap();
    assert_eq!(skin.line_colors(), [red, blue]);
    assert_eq!(skin.supplied_colors().collect::<Vec<_>>(), [ap, fc]);
    packs.remove("first");
    let skin = Skin::build(&mix, &packs).unwrap();
    assert_eq!(skin.line_colors(), [Skin::DEFAULT_COLORS[0], blue]);
    assert_eq!(skin.supplied_colors().collect::<Vec<_>>(), [fc]);
}
