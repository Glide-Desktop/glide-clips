mod common;

use std::time::{Duration, Instant};

use common::{fixture, scratch, serial, uri, wide_fixture};
use futures_util::StreamExt;
use glide_video::export::{self, Codec, Job, Progress, Quality, Segment, Transform, Turn};
use glide_video::frames::Grabber;
use glide_video::gstreamer as gst;
use glide_video::info;
use gstreamer_pbutils::prelude::*;

fn finish(receiver: futures_channel::mpsc::UnboundedReceiver<Progress>) -> Vec<Progress> {
    futures_executor::block_on(receiver.collect::<Vec<_>>())
}

fn length(path: &std::path::Path) -> Duration {
    info::discover(&uri(path), Duration::from_secs(10)).unwrap().duration.unwrap()
}

#[test]
fn discovery_reads_streams_size_and_chapters() {
    let _serial = serial();
    let path = fixture("info.mkv", 3, &[(0, "Перший"), (1, "Другий")]);
    let found = info::discover(&uri(&path), Duration::from_secs(10)).unwrap();
    let video = found.video.as_ref().unwrap();
    assert_eq!((video.width, video.height), (320, 180));
    assert!((video.fps - 25.0).abs() < 0.01);
    assert_eq!(found.audio.len(), 1);
    assert_eq!(found.audio[0].channels, 2);
    assert_eq!(found.chapters.len(), 2);
    assert!(found.bytes.unwrap() > 0);
    assert!(found.bitrate().unwrap() > 0);
}

#[test]
fn grabber_returns_scaled_frames_for_each_time() {
    let _serial = serial();
    let path = fixture("frames.mkv", 3, &[]);
    let (grabber, results) = Grabber::spawn(&uri(&path), 160);
    grabber.request(vec![(7, Duration::from_millis(500)), (8, Duration::from_secs(2))], false);
    drop(grabber);
    let frames: Vec<_> = futures_executor::block_on(results.collect());
    assert_eq!(frames.iter().map(|frame| frame.tag).collect::<Vec<_>>(), vec![7, 8]);
    for frame in &frames {
        assert_eq!((frame.width, frame.height), (160, 90));
        assert_eq!(frame.rgba.len(), 160 * 90 * 4);
    }
}

#[test]
fn transcode_joins_rotated_segments() {
    let _serial = serial();
    let path = fixture("join.mkv", 4, &[]);
    let source = uri(&path);
    let output = scratch("joined.mp4");
    let _ = std::fs::remove_file(&output);
    let job = Job {
        segments: vec![
            Segment {
                uri: source.clone(),
                start: Duration::from_millis(500),
                end: Duration::from_millis(1500),
                transform: Transform::default(),
            },
            Segment {
                uri: source,
                start: Duration::from_secs(2),
                end: Duration::from_millis(3500),
                transform: Transform { turn: Turn::Right, ..Transform::default() },
            },
        ],
        output: output.clone(),
        quality: Quality::P720,
        codec: Codec::H264,
        lossless: false,
        source_width: 320,
        source_height: 180,
    };
    let started = Instant::now();
    let (_handle, receiver) = export::spawn(job);
    let progress = finish(receiver);
    assert!(matches!(progress.last(), Some(Progress::Done(done)) if *done == output), "{progress:?}");
    assert!(started.elapsed() < Duration::from_mins(1));
    let found = info::discover(&uri(&output), Duration::from_secs(10)).unwrap();
    let total = found.duration.unwrap().as_secs_f64();
    assert!((total - 2.5).abs() < 0.3, "{total}");
    let video = found.video.unwrap();
    assert_eq!((video.width, video.height), (320, 180));
    assert_eq!(found.audio.len(), 1);
    assert!(progress.iter().any(|step| matches!(step, Progress::Fraction(fraction) if *fraction > 0.0)));
}

#[test]
fn transcode_joins_clips_from_different_files() {
    let _serial = serial();
    let first = fixture("first.mkv", 3, &[]);
    let second = fixture("second.mp4", 3, &[]);
    let output = scratch("mixed.mp4");
    let _ = std::fs::remove_file(&output);
    let job = Job {
        segments: vec![
            Segment {
                uri: uri(&first),
                start: Duration::ZERO,
                end: Duration::from_millis(1500),
                transform: Transform::default(),
            },
            Segment {
                uri: uri(&second),
                start: Duration::from_millis(500),
                end: Duration::from_millis(2500),
                transform: Transform::default(),
            },
        ],
        output: output.clone(),
        quality: Quality::P720,
        codec: Codec::H264,
        lossless: false,
        source_width: 320,
        source_height: 180,
    };
    assert!(!export::lossless_possible(&job.segments));
    let (_handle, receiver) = export::spawn(job);
    let progress = finish(receiver);
    assert!(matches!(progress.last(), Some(Progress::Done(done)) if *done == output), "{progress:?}");
    let found = info::discover(&uri(&output), Duration::from_secs(10)).unwrap();
    let total = found.duration.unwrap().as_secs_f64();
    assert!((total - 3.5).abs() < 0.3, "{total}");
    assert_eq!(found.audio.len(), 1);
}

#[test]
fn lossless_trim_snaps_to_keyframes() {
    let _serial = serial();
    for name in ["cut.mkv", "cut.mp4"] {
        let path = fixture(name, 4, &[]);
        let output = scratch(&format!("trimmed-{name}"));
        let _ = std::fs::remove_file(&output);
        let job = Job {
            segments: vec![Segment {
                uri: uri(&path),
                start: Duration::from_millis(1200),
                end: Duration::from_secs(3),
                transform: Transform::default(),
            }],
            output: output.clone(),
            quality: Quality::P1080,
            codec: Codec::H264,
            lossless: true,
            source_width: 320,
            source_height: 180,
        };
        let (_handle, receiver) = export::spawn(job);
        let progress = finish(receiver);
        assert!(matches!(progress.last(), Some(Progress::Done(_))), "{name}: {progress:?}");
        let seconds = length(&output).as_secs_f64();
        assert!((1.7..=2.3).contains(&seconds), "{name}: {seconds}");
    }
}

fn whole(path: &std::path::Path, output: &std::path::Path, seconds: u64) -> Job {
    Job {
        segments: vec![Segment {
            uri: uri(path),
            start: Duration::ZERO,
            end: Duration::from_secs(seconds),
            transform: Transform::default(),
        }],
        output: output.to_path_buf(),
        quality: Quality::P720,
        codec: Codec::H264,
        lossless: false,
        source_width: 1280,
        source_height: 720,
    }
}

#[test]
fn a_video_with_no_sound_or_a_short_one_is_exported_to_its_end() {
    let _serial = serial();
    for sound in [0, 1] {
        let path = wide_fixture(&format!("quiet-{sound}.mkv"), 4, sound);
        let output = scratch(&format!("quiet-{sound}.mp4"));
        let _ = std::fs::remove_file(&output);
        let (_handle, receiver) = export::spawn(whole(&path, &output, 4));
        let progress = finish(receiver);
        assert!(matches!(progress.last(), Some(Progress::Done(_))), "{sound} s of sound: {progress:?}");
        let found = info::discover(&uri(&output), Duration::from_secs(10)).unwrap();
        assert!((found.duration.unwrap().as_secs_f64() - 4.0).abs() < 0.3, "{:?}", found.duration);
        assert_eq!(found.audio.len(), 1);
    }
}

#[test]
fn a_full_disk_fails_the_export_instead_of_blocking_it() {
    let _serial = serial();
    let path = wide_fixture("full.mkv", 4, 4);
    for lossless in [false, true] {
        let output = scratch(&format!("full-{lossless}.mkv"));
        let _ = std::fs::remove_file(&output);
        std::os::unix::fs::symlink("/dev/full", &output).unwrap();
        let (_handle, receiver) = export::spawn(Job { lossless, ..whole(&path, &output, 4) });
        let progress = finish(receiver);
        assert!(matches!(progress.last(), Some(Progress::Failed(_))), "lossless {lossless}: {progress:?}");
        assert!(output.symlink_metadata().is_err(), "the unfinished output is gone");
    }
}

#[test]
fn stopping_a_running_export_ends_its_thread_and_removes_the_output() {
    let _serial = serial();
    let path = wide_fixture("stopped.mkv", 8, 0);
    let output = scratch("stopped.mp4");
    let _ = std::fs::remove_file(&output);
    let (handle, mut receiver) = export::spawn(whole(&path, &output, 8));
    let running =
        futures_executor::block_on(receiver.by_ref().any(|step| async move { matches!(step, Progress::Fraction(_)) }));
    assert!(running, "the export started");
    let asked = Instant::now();
    handle.stop(Duration::from_secs(5));
    assert!(asked.elapsed() < Duration::from_secs(4), "{:?}", asked.elapsed());
    assert_eq!(finish(receiver).last(), Some(&Progress::Cancelled));
    assert!(!output.exists());
}

#[test]
fn a_lossless_export_keeps_the_rotation() {
    let _serial = serial();
    let path = fixture("turned.mp4", 3, &[]);
    let output = scratch("turned-copy.mp4");
    let _ = std::fs::remove_file(&output);
    let mut job = Job { lossless: true, ..whole(&path, &output, 3) };
    job.segments[0].transform.turn = Turn::Right;
    assert!(export::lossless_possible(&job.segments));
    let (_handle, receiver) = export::spawn(job);
    let progress = finish(receiver);
    assert!(matches!(progress.last(), Some(Progress::Done(_))), "{progress:?}");
    let discoverer = gstreamer_pbutils::Discoverer::new(gst::ClockTime::from_seconds(10)).unwrap();
    let found = discoverer.discover_uri(&uri(&output)).unwrap();
    let tags = found.video_streams()[0].tags().expect("the picture carries tags");
    let turned = tags.get::<gst::tags::ImageOrientation>().map(|tag| tag.get().to_string());
    assert_eq!(turned.as_deref(), Some("rotate-90"));
}

#[test]
fn audio_only_export_has_no_picture() {
    let _serial = serial();
    let path = fixture("sound.mkv", 2, &[]);
    let output = scratch("sound.m4a");
    let _ = std::fs::remove_file(&output);
    let job = Job {
        segments: vec![Segment {
            uri: uri(&path),
            start: Duration::ZERO,
            end: Duration::from_secs(2),
            transform: Transform::default(),
        }],
        output: output.clone(),
        quality: Quality::AudioOnly,
        codec: Codec::H264,
        lossless: false,
        source_width: 320,
        source_height: 180,
    };
    let (_handle, receiver) = export::spawn(job);
    let progress = finish(receiver);
    assert!(matches!(progress.last(), Some(Progress::Done(_))), "{progress:?}");
    let found = info::discover(&uri(&output), Duration::from_secs(10)).unwrap();
    assert!(found.video.is_none());
    assert_eq!(found.audio.len(), 1);
}

#[test]
fn cancelling_removes_the_partial_file() {
    let _serial = serial();
    let path = fixture("cancel.mkv", 4, &[]);
    let output = scratch("cancelled.mp4");
    let _ = std::fs::remove_file(&output);
    let job = Job {
        segments: vec![Segment {
            uri: uri(&path),
            start: Duration::ZERO,
            end: Duration::from_secs(4),
            transform: Transform::default(),
        }],
        output: output.clone(),
        quality: Quality::P1080,
        codec: Codec::H264,
        lossless: false,
        source_width: 320,
        source_height: 180,
    };
    let (handle, receiver) = export::spawn(job);
    handle.cancel();
    let progress = finish(receiver);
    assert_eq!(progress.last(), Some(&Progress::Cancelled));
    assert!(!output.exists());
}
