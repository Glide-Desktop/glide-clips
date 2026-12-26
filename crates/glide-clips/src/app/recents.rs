use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use glide_video::info::Info;
use glide_video::media::TrackKind;
use iced::Task;
use iced::widget::image::Handle;

use super::{App, Message, SIDECAR, later};
use crate::memory;

#[derive(Debug, Clone, PartialEq)]
pub struct Recent {
    pub path: PathBuf,
    pub entry: memory::Entry,
    pub cover: Option<Handle>,
}

pub(crate) fn make_cover(path: PathBuf, known: Option<Info>) -> Task<Message> {
    let key = path.clone();
    later(move || crate::thumbs::make(&path, known), move |made| Message::Cover(key.clone(), made))
}

impl App {
    pub(crate) fn refresh_recents(&mut self) -> Task<Message> {
        let found = self.memory.recent(memory::RECENT, Path::is_file);
        let covers: HashMap<PathBuf, Handle> = self
            .recents
            .iter()
            .filter_map(|recent| recent.cover.clone().map(|cover| (recent.path.clone(), cover)))
            .collect();
        self.recents =
            found.into_iter().map(|(path, entry)| Recent { cover: covers.get(&path).cloned(), path, entry }).collect();
        let tasks = self
            .recents
            .iter()
            .filter(|recent| recent.cover.is_none())
            .map(|recent| make_cover(recent.path.clone(), None))
            .collect::<Vec<_>>();
        Task::batch(tasks)
    }

    pub(crate) fn remember(&mut self) {
        self.saved_at = Instant::now();
        let Some(media) = &self.media else { return };
        let Some(path) = &media.path else { return };
        if media.live || media.duration.is_none() {
            return;
        }
        let audio = media
            .selected_of(TrackKind::Audio)
            .and_then(|id| media.tracks.get(id))
            .and_then(|track| track.language.clone());
        let text = media
            .selected_of(TrackKind::Text)
            .and_then(|id| media.tracks.get(id))
            .map(|track| track.language.clone().filter(|_| track.id != SIDECAR).unwrap_or_else(|| track.id.clone()));
        let entry = self.memory.entry(path);
        if media.loaded == crate::timeline::MAIN {
            entry.position = media.position.as_secs_f64();
        }
        entry.duration = media.duration.unwrap_or_default().as_secs_f64();
        entry.opened = memory::now();
        entry.volume = Some(media.volume);
        entry.rate = Some(media.rate);
        entry.audio = audio;
        entry.subtitles = Some(media.text_track.is_some() && text.is_some());
        entry.text = text;
        entry.offset = media.offset_ms;
        self.saver.save(&self.memory);
    }
}
