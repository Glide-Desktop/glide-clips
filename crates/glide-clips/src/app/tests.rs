use std::path::PathBuf;

use super::{FRAMES_KEPT, LaunchArgs, Media, player_subtitle, read_by_app, sidecar_language, sidecar_track, title_of};

#[test]
fn sidecar_languages_come_from_the_file_name() {
    assert_eq!(sidecar_language("file:///v/Карпати.uk.ass").as_deref(), Some("uk"));
    assert_eq!(sidecar_language("file:///v/film.eng.ssa").as_deref(), Some("eng"));
    assert_eq!(sidecar_language("file:///v/film.ass"), None);
    assert_eq!(sidecar_language("file:///v/film.2024.ass"), None);
}

#[test]
fn subtitle_files_the_app_reads_never_reach_playbin_whose_suburi_selection_races() {
    for uri in ["file:///v/A.ASS", "file:///v/a.ssa", "file:///v/a.srt", "file:///v/a.uk.vtt"] {
        assert!(read_by_app(uri), "{uri}");
        assert_eq!(player_subtitle(Some(uri)), None, "{uri}");
    }
    assert!(!read_by_app("file:///v/a.sub"));
    assert_eq!(player_subtitle(Some("file:///v/a.sub")).as_deref(), Some("file:///v/a.sub"));
    assert_eq!(sidecar_track(Some("file:///v/a.uk.srt")).codec.as_deref(), Some("SubRip"));
}

#[test]
fn an_address_is_titled_by_its_readable_last_part() {
    assert_eq!(title_of("https://tv.example.ua/%D0%9A%D0%B0%D1%80%D0%BF%D0%B0%D1%82%D0%B8.mkv", None), "Карпати.mkv");
    assert_eq!(title_of("https://tv.example.ua/a%FF/", None), "a\u{fffd}");
}

#[test]
fn only_the_newest_preview_pictures_are_kept() {
    let mut media = Media::new("file:///v/a.mkv".into(), None, 1);
    let picture = iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]);
    for bucket in 0..FRAMES_KEPT as u32 + 2 {
        media.keep_frame(bucket, picture.clone());
        media.keep_frame(bucket, picture.clone());
    }
    assert_eq!(media.frames.len(), FRAMES_KEPT);
    assert!(!media.frames.contains_key(&1) && media.frames.contains_key(&2));
}

#[test]
fn launch_args_parses_flags_and_reopen_trim_encodings() {
    let plain = LaunchArgs::parse(["glide-clips", "video.mp4"]);
    assert_eq!(plain.path, Some(PathBuf::from("video.mp4")));
    assert!(!plain.enter_trim_on_load);
    assert!(!plain.trim());

    let flag_trim = LaunchArgs::parse(["glide-clips", "--trim", "video.mp4"]);
    assert_eq!(flag_trim.path, Some(PathBuf::from("video.mp4")));
    assert!(flag_trim.enter_trim_on_load);
    assert!(flag_trim.trim());

    let flag_short = LaunchArgs::parse(["glide-clips", "-t", "video.mp4"]);
    assert_eq!(flag_short.path, Some(PathBuf::from("video.mp4")));
    assert!(flag_short.enter_trim_on_load);

    let flag_preview = LaunchArgs::parse(["glide-clips", "--preview", "video.mp4"]);
    assert_eq!(flag_preview.path, Some(PathBuf::from("video.mp4")));
    assert!(flag_preview.enter_trim_on_load);

    let suffix_trim = LaunchArgs::parse(["video.mp4#trim"]);
    assert_eq!(suffix_trim.path, Some(PathBuf::from("video.mp4")));
    assert!(suffix_trim.enter_trim_on_load);

    let prefix_space = LaunchArgs::parse(["--trim video.mp4"]);
    assert_eq!(prefix_space.path, Some(PathBuf::from("video.mp4")));
    assert!(prefix_space.enter_trim_on_load);

    let prefix_eq = LaunchArgs::parse(["--trim=video.mp4"]);
    assert_eq!(prefix_eq.path, Some(PathBuf::from("video.mp4")));
    assert!(prefix_eq.enter_trim_on_load);

    let short_space = LaunchArgs::parse(["-t video.mp4"]);
    assert_eq!(short_space.path, Some(PathBuf::from("video.mp4")));
    assert!(short_space.enter_trim_on_load);
}
