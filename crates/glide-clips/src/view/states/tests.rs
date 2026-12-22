use glide_video::info::Hdr;

use super::{codec_name, package_of, primaries};

#[test]
fn missing_decoders_name_the_codec_and_the_package() {
    assert_eq!(codec_name("H.265 (Main 10 Profile) decoder").as_deref(), Some("HEVC"));
    assert_eq!(package_of("gstreamer|1.0|glide-clips|H.265 decoder|decoder-video/x-h265"), Some("gst-libav"));
    assert_eq!(package_of("gstreamer|1.0|x|AC-3 decoder|decoder-audio/x-ac3"), Some("gst-plugins-ugly"));
    assert_eq!(codec_name("something odd"), None);
}

#[test]
fn colour_primaries_read_as_the_standard_not_the_gstreamer_token() {
    assert_eq!(primaries(Some("bt2100-pq"), Hdr::Hdr10), "BT.2020");
    assert_eq!(primaries(Some("bt709"), Hdr::Sdr), "BT.709");
    assert_eq!(primaries(Some("2:4:5:4"), Hdr::Sdr), "2:4:5:4");
    assert_eq!(primaries(None, Hdr::Hlg), "BT.2020");
    assert_eq!(primaries(None, Hdr::Sdr), "BT.709");
}
