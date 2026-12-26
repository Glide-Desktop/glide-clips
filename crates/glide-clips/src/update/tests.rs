use std::time::{Duration, Instant};

use super::opening::dropped_target;
use super::stills::search_address;
use super::ticking::until_change;
use crate::app::{Media, uri_of};

#[test]
fn a_search_keeps_every_character_of_the_text() {
    assert_eq!(search_address("R&D  #1\n50% ґ"), "https://duckduckgo.com/?q=R%26D%20%231%2050%25%20%D2%91");
}

#[test]
fn the_next_wake_up_is_the_nearest_change_in_playing_time() {
    let secs = Duration::from_secs;
    let now = Instant::now();
    let mut media = Media::new("file:///v/a.mkv".into(), None, 1);
    media.duration = Some(secs(100));
    media.position = secs(10);
    assert_eq!(until_change(&media, None, now), None);
    media.chapters =
        [0, 30].map(|start| glide_video::media::Chapter { start: secs(start), title: String::new() }).into();
    assert_eq!(until_change(&media, None, now), Some(secs(20)));
    media.rate = 2.0;
    assert_eq!(until_change(&media, None, now), Some(secs(10)));
    assert_eq!(until_change(&media, Some(0.25), now), Some(Duration::from_millis(7500)));
    media.rate = 1.0;
    media.sidecar_lines = vec![glide_video::media::Line { start: secs(14), end: secs(16), text: "Туман".into() }];
    media.sidecar_on = true;
    assert_eq!(until_change(&media, None, now), Some(secs(4)));
    media.offset_ms = 1000;
    assert_eq!(until_change(&media, None, now), Some(secs(5)));
    media.offset_ms = -5000;
    assert_eq!(until_change(&media, None, now), Some(secs(1)), "the line is on screen and ends at 11 s");
    media.cue = Some((glide_video::player::Cue { text: String::new(), duration: Some(secs(0)) }, now));
    assert_eq!(until_change(&media, None, now), Some(Duration::from_millis(100)));
}

#[test]
fn drops_open_local_files_and_stream_addresses_only() {
    let file = std::env::temp_dir().join(format!("glide-clips-drop-{}.mkv", std::process::id()));
    std::fs::write(&file, b"x").unwrap();
    let uri = uri_of(&file);
    assert_eq!(dropped_target(&uri), Some((uri.clone(), Some(file.clone()))));
    assert_eq!(dropped_target(&file.to_string_lossy()), Some((uri, Some(file.clone()))));
    assert_eq!(dropped_target("file:///nonexistent/glide/a.mkv"), None);
    assert_eq!(dropped_target("file://remote/etc/hosts"), None);
    assert_eq!(
        dropped_target("https://tv.example.ua/live.m3u8"),
        Some(("https://tv.example.ua/live.m3u8".into(), None))
    );
    assert_eq!(dropped_target("javascript:alert(1)"), None);
    assert_eq!(dropped_target("ftp://example.org/a.mkv"), None);
    assert_eq!(dropped_target("  "), None);
    std::fs::remove_file(file).unwrap();
}
