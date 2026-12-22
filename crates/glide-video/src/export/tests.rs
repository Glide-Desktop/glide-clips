use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;

use super::elements::{Halt, make};
use super::{Codec, Quality, Segment, Transform, Turn, estimate, lossless_possible, target_size, unique};

fn seg(uri: &str, transform: Transform) -> Segment {
    Segment { uri: uri.into(), start: Duration::ZERO, end: Duration::from_secs(4), transform }
}

#[test]
fn rotation_and_flips_map_to_one_videoflip_method() {
    assert_eq!(Transform::default().method(), "none");
    assert_eq!(Transform { turn: Turn::Right, ..Transform::default() }.method(), "clockwise");
    assert_eq!(Transform { flip_h: true, ..Transform::default() }.method(), "horizontal-flip");
    assert_eq!(Transform { flip_v: true, ..Transform::default() }.method(), "vertical-flip");
    assert_eq!(Transform { flip_h: true, flip_v: true, ..Transform::default() }.method(), "rotate-180");
    assert_eq!(Transform { turn: Turn::Half, flip_h: true, flip_v: true }.method(), "none");
}

#[test]
fn turns_cycle_both_ways() {
    let mut turn = Turn::None;
    for _ in 0..4 {
        turn = turn.clockwise();
    }
    assert_eq!(turn, Turn::None);
    assert_eq!(Turn::None.counter(), Turn::Left);
    assert_eq!(Turn::Left.clockwise(), Turn::None);
}

#[test]
fn lossless_needs_one_source_and_no_mirroring() {
    let plain = Transform::default();
    assert!(lossless_possible(&[seg("file:///a.mkv", plain), seg("file:///a.mkv", plain)]));
    assert!(!lossless_possible(&[seg("file:///a.mkv", plain), seg("file:///b.mkv", plain)]));
    let turned = Transform { turn: Turn::Right, ..Transform::default() };
    assert!(lossless_possible(&[seg("file:///a.mp4", turned)]));
    assert!(!lossless_possible(&[seg("file:///a.mkv", turned)]));
    assert!(!lossless_possible(&[seg("file:///a.mp4", Transform { flip_h: true, ..Transform::default() })]));
    assert!(!lossless_possible(&[]));
}

#[test]
fn target_size_never_upscales_and_stays_even() {
    assert_eq!(target_size(3840, 2160, Quality::P1080, false), Some((1920, 1080)));
    assert_eq!(target_size(1280, 720, Quality::P2160, false), Some((1280, 720)));
    assert_eq!(target_size(1920, 1080, Quality::P720, true), Some((720, 1280)));
    assert_eq!(target_size(1001, 563, Quality::P720, false), Some((1002, 564)));
    assert_eq!(target_size(1920, 1080, Quality::AudioOnly, false), None);
}

#[test]
fn estimates_scale_with_length_and_codec() {
    let length = Duration::from_secs(289);
    let h264 = estimate(length, Quality::P1080, Codec::H264);
    assert!((350_000_000..=380_000_000).contains(&h264), "{h264}");
    assert!(estimate(length, Quality::P1080, Codec::Av1) < estimate(length, Quality::P1080, Codec::Hevc));
    assert!(estimate(length, Quality::AudioOnly, Codec::H264) < 8_000_000);
}

#[test]
fn a_pipeline_left_early_is_stopped_before_it_is_dropped() {
    crate::init().expect("gstreamer");
    let pipeline = gst::Pipeline::new();
    let source = make("fakesrc").expect("fakesrc");
    let sink = make("fakesink").expect("fakesink");
    pipeline.add_many([&source, &sink]).expect("added");
    source.link(&sink).expect("linked");
    let leave_early = || -> Result<(), String> {
        let _halt = Halt(&pipeline);
        pipeline.set_state(gst::State::Paused).map_err(|err| err.to_string())?;
        Err("the seek was refused".into())
    };
    assert!(leave_early().is_err());
    let (_, current, _) = pipeline.state(gst::ClockTime::from_seconds(5));
    assert_eq!(current, gst::State::Null);
}

#[test]
fn unique_names_count_up() {
    let dir = std::env::temp_dir().join(format!("glide-video-unique-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.mp4"), b"x").unwrap();
    assert_eq!(unique(&dir, "a", "mp4"), dir.join("a 2.mp4"));
    assert_eq!(unique(&dir, "b", "mp4"), dir.join("b.mp4"));
}
