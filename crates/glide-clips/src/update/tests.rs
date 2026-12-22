use super::opening::dropped_target;
use crate::app::uri_of;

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
