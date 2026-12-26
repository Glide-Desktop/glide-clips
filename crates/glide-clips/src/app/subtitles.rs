use std::path::{Path, PathBuf};

use glide_sdk::Lang;
use glide_video::media::TrackKind;
use iced::Task;

use super::{App, Message, later};

pub const SIDECAR: &str = "glide-clips-sidecar";

fn sidecar_kind(uri: &str) -> Option<&'static str> {
    let extension = std::path::Path::new(uri).extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "ass" | "ssa" => Some("ASS"),
        "srt" => Some("SubRip"),
        "vtt" => Some("WebVTT"),
        _ => None,
    }
}

#[must_use]
pub fn read_by_app(uri: &str) -> bool {
    sidecar_kind(uri).is_some()
}

#[must_use]
pub fn player_subtitle(suburi: Option<&str>) -> Option<String> {
    suburi.filter(|uri| !read_by_app(uri)).map(str::to_string)
}

#[must_use]
pub fn sidecar_language(uri: &str) -> Option<String> {
    let name = uri.rsplit('/').next()?;
    let stem = name.rsplit_once('.')?.0;
    let code = stem.rsplit_once('.')?.1.to_ascii_lowercase();
    (2..=3).contains(&code.len()).then_some(code).filter(|code| code.chars().all(|letter| letter.is_ascii_alphabetic()))
}

#[must_use]
pub fn sidecar_track(suburi: Option<&str>) -> glide_video::media::Track {
    glide_video::media::Track {
        id: SIDECAR.into(),
        kind: TrackKind::Text,
        language: suburi.and_then(sidecar_language),
        title: None,
        codec: suburi.and_then(sidecar_kind).map(Into::into),
        channels: None,
        format: None,
        external: true,
    }
}

fn decode(bytes: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(bytes);
    let broken = lossy.matches(char::REPLACEMENT_CHARACTER).count();
    let read = lossy.chars().filter(|letter| !letter.is_ascii()).count() - broken;
    let from = match bytes {
        [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..] => "UTF-16",
        _ if broken > read => "WINDOWS-1251",
        _ => return lossy.into_owned(),
    };
    glide_video::gstreamer::glib::convert(bytes, "UTF-8", from)
        .ok()
        .and_then(|(text, _)| String::from_utf8(text.to_vec()).ok())
        .unwrap_or_else(|| lossy.into_owned())
}

#[must_use]
pub fn read_sidecar(uri: &str) -> Vec<glide_video::media::Line> {
    let Some(path) = glide_sdk::chooser::uri_path(uri) else { return Vec::new() };
    let Ok(bytes) = std::fs::read(&path) else { return Vec::new() };
    if bytes.len() > 16 * 1024 * 1024 {
        return Vec::new();
    }
    let text = decode(&bytes);
    if sidecar_kind(uri) == Some("ASS") {
        glide_video::media::ass_script(&text)
    } else {
        glide_video::media::cue_script(&text)
    }
}

#[must_use]
pub fn sidecar(path: &Path, lang: Lang) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let folder = path.parent()?;
    let wanted = if lang == Lang::Uk { ["uk", "ukr", "en"] } else { ["en", "eng", "uk"] };
    let mut found: Vec<(usize, PathBuf)> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter_map(|candidate| {
            let name = candidate.file_name()?.to_string_lossy().into_owned();
            let written = candidate.extension()?.to_string_lossy();
            let extension = written.to_ascii_lowercase();
            if !matches!(extension.as_str(), "srt" | "ass" | "ssa" | "vtt" | "sub") {
                return None;
            }
            let middle = name.strip_prefix(&stem)?.strip_suffix(&format!(".{written}"))?.to_string();
            let rank = match middle.trim_start_matches('.') {
                "" => 1,
                tag => wanted
                    .iter()
                    .position(|lang| tag.eq_ignore_ascii_case(lang))
                    .map_or(9, |at| if at < 2 { 0 } else { 2 }),
            };
            (middle.is_empty() || middle.starts_with('.')).then_some((rank, candidate))
        })
        .collect();
    found.sort();
    found.into_iter().next().map(|(_, path)| path)
}

impl App {
    pub(crate) fn load_sidecar(&self, uri: String) -> Task<Message> {
        let generation = self.media.as_ref().map_or(self.generation, |media| media.generation);
        later(move || read_sidecar(&uri), move |lines| Message::SidecarLines(generation, lines))
    }

    pub(crate) fn sidecar_loaded(&mut self, generation: u64, lines: Vec<glide_video::media::Line>) {
        let Some(media) = self.media.as_mut().filter(|media| media.generation == generation) else { return };
        if lines.is_empty() {
            return;
        }
        media.sidecar_lines = lines;
        if media.tracks.get(SIDECAR).is_none() {
            media.tracks.push(sidecar_track(media.suburi.as_deref()));
        }
        let wanted = media.remembered.as_ref().is_none_or(|entry| entry.subtitles != Some(false));
        if wanted {
            self.select_text(Some(SIDECAR.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitles_in_older_encodings_are_readable() {
        let text = "Дивись, туман — і ґанок";
        let glib_convert = |to| glide_video::gstreamer::glib::convert(text.as_bytes(), to, "UTF-8").unwrap().0.to_vec();
        assert_eq!(decode(text.as_bytes()), text);
        assert_eq!(decode(&glib_convert("WINDOWS-1251")), text);
        assert_eq!(decode(&glib_convert("UTF-16")), text);
        let mut damaged = text.as_bytes().to_vec();
        damaged.push(0xFF);
        assert_eq!(decode(&damaged), format!("{text}\u{fffd}"), "one bad byte does not change the encoding");
    }

    #[test]
    fn a_sidecar_is_found_whatever_the_case_of_its_extension() {
        let folder = std::env::temp_dir().join(format!("glide-clips-sidecar-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Film.uk.SRT"), "x").unwrap();
        std::fs::write(folder.join("Filmed.srt"), "x").unwrap();
        assert_eq!(sidecar(&folder.join("Film.mkv"), Lang::Uk), Some(folder.join("Film.uk.SRT")));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
