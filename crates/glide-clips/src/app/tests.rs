use std::path::PathBuf;

use super::{LaunchArgs, player_subtitle, read_by_app, sidecar_language, sidecar_track};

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
