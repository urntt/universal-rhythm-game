use super::*;

const NUMBER: &[u8] = &[0xd7, 0x81, 1];
const VIDEO: &[u8] = &[0x83, 0x81, 1];
const PERIOD: &[u8] = &[0x23, 0xe3, 0x83, 0x84, 1, 0x31, 0x2d, 0];
const SCALE: &[u8] = &[0x2a, 0xd7, 0xb1, 0x83, 7, 161, 32];
const BLOCK: &[u8] = &[0xa3, 0x85, 0x81, 0, 0, 0x80, 42];

fn element(id: u32, data: &[u8]) -> Vec<u8> {
    assert!(data.len() < 127);
    let mut bytes = id.to_be_bytes()[(id.leading_zeros() / 8) as usize..].to_vec();
    bytes.push(0x80 | data.len() as u8);
    bytes.extend(data);
    bytes
}

fn sample(info: &[u8], fields: &[u8], blocks: &[u8]) -> Vec<u8> {
    let header = element(0x1a45dfa3, &element(0x4282, b"webm"));
    let info = element(0x1549a966, info);
    let track = element(0xae, &[NUMBER, VIDEO, fields].concat());
    let tracks = element(0x1654ae6b, &track);
    let cluster = element(0x1f43b675, &[&[0xe7, 0x81, 250], blocks].concat());
    let segment = element(0x18538067, &[info, tracks, cluster].concat());
    [header, segment].concat()
}

#[test]
fn the_first_block_does_not_need_a_default_frame_duration() {
    let bytes = sample(&[], &[], BLOCK);
    assert_eq!(presentation_times(&bytes, 1), None);
    assert_eq!(scan(&bytes, 1, |_| {}).unwrap().previous, Some(250_000_000));
    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    assert_eq!(webm_video_delay(&bytes), Some(0.25));
}

#[test]
fn signed_deltas_and_the_time_scale_apply_to_both_kinds_of_blocks() {
    let first = element(0xa3, &[0x81, 0xff, 0xfe, 0x80, 42]);
    let second = element(0xa0, &element(0xa1, &[0x81, 0, 10, 0, 42]));
    let bytes = sample(SCALE, PERIOD, &[first, second].concat());
    assert_eq!(presentation_times(&bytes, 2), Some((vec![0.124, 0.13], 0.02)));
    // The last picture starts at 0.13 s and lasts the declared 0.02 s.
    assert!(duration(&bytes).is_some_and(|seconds| (seconds - 0.15).abs() < 1e-9));
    assert_eq!(duration(&sample(SCALE, &[], &[0xa3, 0x85, 0x81, 0, 0, 0x80, 42])), None);
    assert_eq!(presentation_times(&bytes, 1), None);
    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    assert_eq!(webm_video_delay(&bytes), Some(0.124));
}

#[test]
fn an_incomplete_index_cannot_delay_the_first_picture() {
    let bytes = sample(&[], PERIOD, BLOCK);
    for end in 0..bytes.len() {
        assert!(scan(&bytes[..end], 1, |_| {}).is_none());
    }
    let mut unknown = bytes.clone();
    unknown[16] = 0xff;
    for bad in [
        unknown,
        bytes.repeat(2),
        sample(&[], PERIOD, &BLOCK.repeat(2)),
        sample(&[], &[PERIOD, &[0x56, 0xaa, 0x81, 1]].concat(), BLOCK),
        sample(&[], PERIOD, &[BLOCK, &[0xa3, 0x85, 0x81, 0, 1, 2, 42]].concat()),
        sample(&[0x2a, 0xd7, 0xb1, 0x81, 0], PERIOD, BLOCK),
        sample(&[], &[0x23, 0xe3, 0x83, 0x81, 0], BLOCK),
    ] {
        assert!(scan(&bad, 2, |_| {}).is_none());
    }
}

#[test]
fn duplicate_clock_and_track_fields_leave_timing_to_the_decoder() {
    for fields in [NUMBER, VIDEO, PERIOD] {
        let bytes = sample(&[], &[PERIOD, fields].concat(), BLOCK);
        assert!(scan(&bytes, 1, |_| {}).is_none());
    }
    assert!(scan(&sample(&SCALE.repeat(2), PERIOD, BLOCK), 1, |_| {}).is_none());
}

#[test]
fn nested_elements_share_the_budget_and_reject_inexact_values() {
    let mut budget = 2;
    let bytes = element(0xae, &BLOCK.repeat(2));
    assert_eq!(
        elements(&bytes, &mut budget, |_, body, budget| {
            elements(body, budget, |_, _, _| Some(()))
        }),
        None
    );
    assert_eq!(budget, 0);
    assert_eq!(uint(&MAX_SAFE.to_be_bytes()), Some(MAX_SAFE));
    assert_eq!(uint(&(MAX_SAFE + 1).to_be_bytes()), None);
    assert_eq!(uint(&[]), None);
}
