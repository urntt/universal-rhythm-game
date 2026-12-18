use super::*;

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = u32::try_from(data.len()).expect("a small chunk").to_be_bytes().to_vec();
    bytes.extend_from_slice(kind);
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

fn png(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in chunks {
        bytes.extend(chunk(kind, data));
    }
    bytes
}

fn riff(form: &[u8; 4], rest: &[u8]) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0".to_vec();
    bytes.extend_from_slice(form);
    bytes.extend_from_slice(rest);
    bytes
}

fn ftyp(brand: &[u8; 4]) -> Vec<u8> {
    let mut bytes = b"\0\0\0\x18ftyp".to_vec();
    bytes.extend_from_slice(brand);
    bytes
}

#[test]
fn images_are_told_apart_by_signature_and_animation_chunks() {
    assert_eq!(
        sniff(&png(&[(b"IHDR", &[0; 13]), (b"IDAT", &[1])]), "a.png"),
        Some(Format::Png)
    );
    let animated = png(&[(b"IHDR", &[0; 13]), (b"acTL", &[0; 8]), (b"IDAT", &[1])]);
    assert_eq!(sniff(&animated, "a.png"), Some(Format::Apng));
    // An acTL after the image data is not an animation control.
    assert_eq!(
        sniff(&png(&[(b"IDAT", &[1]), (b"acTL", &[0; 8])]), "a.png"),
        Some(Format::Png)
    );
    // A broken chunk length ends the search.
    let mut broken = b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffIHDR".to_vec();
    broken.extend_from_slice(b"acTL");
    assert_eq!(sniff(&broken, "a.png"), Some(Format::Png));

    assert_eq!(sniff(b"\xff\xd8\xff\xe0", "a"), Some(Format::Jpeg));
    assert_eq!(sniff(b"GIF89a", "a"), Some(Format::Gif));
    assert_eq!(sniff(&riff(b"WEBP", b"VP8 "), "a"), Some(Format::Webp));
    assert_eq!(
        sniff(&riff(b"WEBP", b"VP8X\0\0\0\0\x02"), "a"),
        Some(Format::AnimatedWebp)
    );
    assert_eq!(sniff(&riff(b"WEBP", b"VP8X\0\0\0\0\x10"), "a"), Some(Format::Webp));
    assert_eq!(sniff(&ftyp(b"avif"), "a"), Some(Format::Avif));
    assert_eq!(
        sniff(b"\xef\xbb\xbf  <?xml version=\"1.0\"?><svg>", "a"),
        Some(Format::Svg)
    );
    assert_eq!(sniff(b"<html></html>", "a.svg"), None);
}

#[test]
fn audio_and_video_are_told_apart() {
    assert_eq!(sniff(&riff(b"WAVE", b"fmt "), "a"), Some(Format::Wav));
    assert_eq!(sniff(b"OggS\0", "a"), Some(Format::Ogg));
    assert_eq!(sniff(b"fLaC", "a"), Some(Format::Flac));
    assert_eq!(sniff(b"ID3\x04", "a"), Some(Format::Mp3));
    assert_eq!(sniff(&[0xff, 0xfb, 0x90, 0x00], "a"), Some(Format::Mp3));
    assert_eq!(sniff(&[0xff, 0xf1, 0x50, 0x80], "a"), Some(Format::Aac));
    assert_eq!(sniff(&ftyp(b"M4A "), "a.m4a"), Some(Format::Aac));
    assert_eq!(sniff(&ftyp(b"isom"), "a"), Some(Format::Mp4));
    assert_eq!(sniff(&ftyp(b"qt  "), "a"), Some(Format::Mov));
    assert_eq!(sniff(b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm", "a"), Some(Format::Webm));
    assert_eq!(sniff(b"\x1a\x45\xdf\xa3\x9f\x42\x82\x88matroska", "a"), None);
    assert_eq!(sniff(&[0xff, 0x00], "a"), None);
}

#[test]
fn models_fonts_and_animation_data_are_recognised() {
    assert_eq!(sniff(b"glTF\x02\0\0\0", "a"), Some(Format::Glb));
    assert_eq!(
        sniff(br#"{"asset": {"version": "2.0"}, "scenes": []}"#, "a.gltf"),
        Some(Format::Gltf)
    );
    assert_eq!(sniff(b"\x00\x01\x00\x00\x00\x10", "a"), Some(Format::Ttf));
    assert_eq!(sniff(b"true\x00", "a"), Some(Format::Ttf));
    assert_eq!(sniff(b"OTTO", "a"), Some(Format::Otf));
    assert_eq!(sniff(b"wOF2", "a"), Some(Format::Woff2));
    assert_eq!(sniff(b"MOC3\x04", "a"), Some(Format::Live2d));
    assert_eq!(
        sniff(br#"{"Version": 3, "FileReferences": {"Moc": "a.moc3"}}"#, "a"),
        Some(Format::Live2d)
    );
    assert_eq!(sniff(b"{}", "Hiyori.model3.json"), Some(Format::Live2d));
    let spine = br#"{"skeleton": {"hash": "x", "spine": "4.1.17"}, "bones": []}"#;
    assert_eq!(sniff(spine, "a.json"), Some(Format::Spine));
    assert_eq!(sniff(b"\x01\x02", "hero.SKEL"), Some(Format::Spine));
    assert_eq!(
        sniff(br#"{"version": "5.5", "armature": []}"#, "a"),
        Some(Format::DragonBones)
    );
    let lottie = br#"{"v": "5.7.4", "fr": 60, "ip": 0, "op": 120, "w": 512, "h": 512, "assets": []}"#;
    assert_eq!(sniff(lottie, "a.json"), Some(Format::Lottie));
    assert_eq!(sniff(br#"{"format": "urc"}"#, "urc.json"), None);
    assert_eq!(sniff(b"@fragment fn main() {}", "glow.wgsl"), Some(Format::Wgsl));
    assert_eq!(sniff(b"void main() {}", "glow.frag"), Some(Format::Glsl));
    assert_eq!(sniff(b"plain text", "notes"), None);
    assert_eq!(sniff(b"", ""), None);
}

#[test]
fn text_cut_inside_a_character_still_reads() {
    let mut json = br#"{"v": "5", "fr": 30, "ip": 0, "op": 1, "nm": ""#.to_vec();
    json.extend_from_slice("名".as_bytes());
    json.pop();
    assert_eq!(sniff(&json, "a"), Some(Format::Lottie));
    assert_eq!(sniff(b"{\xff\xfe}", "a"), None);
}

#[test]
fn only_the_first_bytes_are_read() {
    let mut late = vec![b' '; SNIFF_LENGTH];
    late.extend_from_slice(b"<svg/>");
    assert_eq!(sniff(&late, "a"), None);
}

#[test]
fn resource_kinds_take_the_formats_that_fit_them() {
    use ResourceKind::{Hitsound, Illustration, Music, Other, Texture, Video};
    assert!(fits(Music, Format::Ogg) && fits(Music, Format::Aac) && fits(Music, Format::Webm));
    assert!(!fits(Music, Format::Mp4) && !fits(Music, Format::Png));
    assert!(fits(Hitsound, Format::Wav) && !fits(Hitsound, Format::Webm));
    assert!(fits(Illustration, Format::Svg) && fits(Texture, Format::Apng) && !fits(Texture, Format::Mp4));
    assert!(fits(Video, Format::Mov) && !fits(Video, Format::Gif));
    assert!(fits(Other, Format::Glb));
    assert_eq!(Format::Glb.category(), Category::Model);
    assert_eq!(Format::Png.describe(), "PNG image");
}

#[test]
fn every_format_has_a_kind_and_a_name_of_that_kind() {
    use Format::*;
    let formats = [
        (Png, Category::Image, "image"),
        (Jpeg, Category::Image, "image"),
        (Webp, Category::Image, "image"),
        (Avif, Category::Image, "image"),
        (Svg, Category::Vector, "image"),
        (Gif, Category::AnimatedImage, "GIF"),
        (Apng, Category::AnimatedImage, "animated"),
        (AnimatedWebp, Category::AnimatedImage, "animated"),
        (Mp4, Category::Video, "video"),
        (Mov, Category::Video, "video"),
        (Webm, Category::Video, "WebM"),
        (Lottie, Category::VectorAnimation, "animation"),
        (Spine, Category::Skeleton, "skeleton"),
        (DragonBones, Category::Skeleton, "skeleton"),
        (Live2d, Category::Live2d, "model"),
        (Gltf, Category::Model, "model"),
        (Glb, Category::Model, "model"),
        (Ttf, Category::Font, "font"),
        (Otf, Category::Font, "font"),
        (Woff2, Category::Font, "font"),
        (Wgsl, Category::Shader, "shader"),
        (Glsl, Category::Shader, "shader"),
        (Wav, Category::Audio, "audio"),
        (Ogg, Category::Audio, "audio"),
        (Mp3, Category::Audio, "audio"),
        (Flac, Category::Audio, "audio"),
        (Aac, Category::Audio, "audio"),
    ];
    let mut names = std::collections::BTreeSet::new();
    for (format, category, word) in formats {
        assert_eq!(format.category(), category, "{format:?}");
        assert!(format.describe().contains(word), "{format:?} is {}", format.describe());
        assert!(names.insert(format.describe()), "{format:?} shares its name");
    }
}

#[test]
fn image_sizes_are_read_from_their_headers() {
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend_from_slice(&640u32.to_be_bytes());
    png.extend_from_slice(&360u32.to_be_bytes());
    assert_eq!(image_size(&png), Some((640, 360)));
    assert_eq!(image_size(&png[..20]), None, "a cut header");
    assert_eq!(image_size(b"GIF89a\x40\x01\xf0\x00"), Some((320, 240)));
    let riff = |chunk: &[u8], body: &[u8]| {
        let mut file = b"RIFF\x00\x00\x00\x00WEBP".to_vec();
        file.extend_from_slice(chunk);
        file.extend_from_slice(&[0; 4]);
        file.extend_from_slice(body);
        file
    };
    let lossy = riff(b"VP8 ", b"\x00\x00\x00\x9d\x01\x2a\x00\x04\x00\x03");
    assert_eq!(image_size(&lossy), Some((1024, 768)));
    let bits: u32 = 99 | 49 << 14;
    let mut body = vec![0x2f];
    body.extend_from_slice(&bits.to_le_bytes());
    assert_eq!(image_size(&riff(b"VP8L", &body)), Some((100, 50)));
    let extended = riff(b"VP8X", b"\x10\x00\x00\x00\xff\x07\x00\x37\x04\x00");
    assert_eq!(image_size(&extended), Some((2048, 1080)));
    assert_eq!(image_size(&riff(b"ALPH", b"")), None);
    let mut jpeg = b"\xff\xd8\xff\xe0\x00\x10".to_vec();
    jpeg.extend_from_slice(&[0; 14]);
    jpeg.extend_from_slice(b"\xff\xff\xc2\x00\x11\x08\x02\xd0\x05\x00");
    assert_eq!(
        image_size(&jpeg),
        Some((1280, 720)),
        "a progressive JPEG after a fill byte"
    );
    assert_eq!(
        image_size(b"\xff\xd8\xff\xd0\xff\xda\x00\x02"),
        None,
        "image data before any frame header"
    );
    assert_eq!(image_size(b"\xff\xd8\x00"), None);
    assert_eq!(image_size(b"<svg></svg>"), None);
}
