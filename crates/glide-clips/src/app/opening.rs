use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glide_video::frames::Grabber;
use glide_video::player::{Options, Player};
use glide_video::surface::Surface;
use iced::Task;

use super::{App, Exporting, Media, Message, Mode, later, player_subtitle, read_by_app, sidecar, uri_of};
use crate::memory;

const PREVIEW_WIDTH: u32 = 352;

#[derive(Debug, Clone, PartialEq)]
pub struct Reopen {
    pub subtitle: Option<String>,
    pub keep_pitch: bool,
    pub rate: Option<f64>,
}

impl Default for Reopen {
    fn default() -> Self {
        Self { subtitle: None, keep_pitch: true, rate: None }
    }
}

impl App {
    pub(crate) fn open(&mut self, uri: String, path: Option<PathBuf>) -> Task<Message> {
        self.open_with(uri, path, &Reopen::default())
    }

    fn target(&self) -> Option<glide_video::sink::Target> {
        self.surface
            .as_ref()
            .map(|surface| glide_video::sink::Target { display: surface.display(), surface: surface.handle() })
    }

    fn recalled(&self, path: Option<&Path>, reopen: &Reopen) -> Option<memory::Entry> {
        let mut remembered = path.and_then(|path| self.memory.get(path).cloned());
        if reopen.rate.is_some() {
            remembered.get_or_insert_with(memory::Entry::default).rate = reopen.rate;
        }
        remembered
    }

    fn ready_to_open(&mut self) -> bool {
        self.remember();
        if let Some(old) = &mut self.media {
            old.player = None;
            old.grabber = None;
            old.grabbers.clear();
        }
        if self.handles.is_none() && self.surface.is_none() {
            return false;
        }
        if self.surface.is_none()
            && let Some(Some(handles)) = self.handles
        {
            match Surface::new(handles) {
                Ok(surface) => self.surface = Some(surface),
                Err(err) => tracing::warn!("no video surface: {err}"),
            }
        }
        true
    }

    pub(crate) fn open_with(&mut self, uri: String, path: Option<PathBuf>, reopen: &Reopen) -> Task<Message> {
        if !self.ready_to_open() {
            self.pending = Some((uri, path));
            return Task::none();
        }
        self.generation += 1;
        self.track += 1;
        self.mode = Mode::Play;
        if !matches!(self.exporting, Some(Exporting::Running { .. })) {
            self.exporting = None;
        }
        self.ocr = None;
        self.inspector = false;
        let generation = self.generation;
        let remembered = self.recalled(path.as_deref(), reopen);
        let subtitle = reopen
            .subtitle
            .clone()
            .or_else(|| path.as_deref().and_then(|path| sidecar(path, self.lang)).map(|sub| uri_of(&sub)));
        let target = self.target();
        let volume = self
            .media
            .as_ref()
            .map(|media| media.volume)
            .or_else(|| remembered.as_ref().and_then(|entry| entry.volume))
            .unwrap_or(0.7);
        let video_subtitles = false;
        let options = Options {
            target,
            rect: self.rect(),
            subtitle: player_subtitle(subtitle.as_deref()),
            keep_pitch: reopen.keep_pitch,
            volume,
            muted: false,
            video: true,
            video_subtitles,
        };
        let (player, failure) = match Player::open(&uri, &options) {
            Ok(player) => (Some(player), None),
            Err(failure) => (None, Some(failure)),
        };
        let events = player.as_ref().map(Player::events);
        if let Some(player) = &player {
            player.set_subtitle_offset(
                Duration::from_millis(remembered.as_ref().map_or(0, |entry| entry.offset.unsigned_abs())),
                remembered.as_ref().is_some_and(|entry| entry.offset < 0),
            );
        }
        let (grabber, results) = if path.is_some() {
            let (grabber, results) = Grabber::spawn(&uri, PREVIEW_WIDTH);
            (Some(grabber), Some(results))
        } else {
            (None, None)
        };
        let art = path.as_deref().and_then(crate::thumbs::cached).filter(|art| art.is_file());
        let mut media = Media::new(uri.clone(), path, generation);
        media.art = art.map(|art| uri_of(&art));
        media.player = player;
        media.rate = remembered.as_ref().and_then(|entry| entry.rate).unwrap_or(1.0);
        media.keep_pitch = reopen.keep_pitch;
        media.volume = volume;
        media.offset_ms = remembered.as_ref().map_or(0, |entry| entry.offset);
        media.failure = failure;
        media.grabber = grabber;
        media.remembered = remembered;
        media.suburi.clone_from(&subtitle);
        media.video_subtitles = video_subtitles;
        self.media = Some(media);
        self.chrome.shown = true;
        self.chrome.moved = Instant::now();
        let mut tasks = Vec::new();
        if let Some(events) = events {
            tasks.push(Task::run(events, move |event| Message::Player(generation, event)));
        }
        if let Some(results) = results {
            tasks.push(Task::run(results, move |frame| Message::Frame(generation, frame)));
        }
        if let Some(sidecar) = subtitle.filter(|uri| read_by_app(uri)) {
            tasks.push(self.load_sidecar(sidecar));
        }
        let probe = uri;
        tasks.push(later(
            move || glide_video::info::discover(&probe, Duration::from_secs(15)).map_err(|err| format!("{err:?}")),
            move |found| Message::Loaded(generation, found),
        ));
        self.publish();
        Task::batch(tasks)
    }

    pub(crate) fn close_media(&mut self) {
        self.remember();
        let restored = self.set_pip(false);
        self.queued.push(restored);
        self.media = None;
        self.sync_aspect();
        self.mode = Mode::Play;
        self.exporting = None;
        self.ocr = None;
        self.inspector = false;
        self.open_in_trim = false;
        if let Some(surface) = &mut self.surface {
            surface.inhibit_idle(false);
        }
        self.publish();
    }

    pub(crate) fn switch_to(&mut self, from: usize, at: Duration, play: bool) {
        let target = self.target();
        let rect = self.rect();
        self.generation += 1;
        let feed = self.generation;
        let Some(media) = &mut self.media else { return };
        let uri = media.timeline.uri(from, &media.uri).to_string();
        let options = Options {
            target,
            rect,
            subtitle: if from == crate::timeline::MAIN { player_subtitle(media.suburi.as_deref()) } else { None },
            keep_pitch: media.keep_pitch,
            volume: media.volume,
            muted: media.muted,
            video: !media.sound_only,
            video_subtitles: from == crate::timeline::MAIN && media.video_subtitles,
        };
        if media.loaded == crate::timeline::MAIN && media.restore.is_none() {
            media.restore = Some(media.selected.clone());
        }
        media.player = None;
        media.loaded = from;
        media.feed = feed;
        media.position = at;
        media.cue = None;
        media.seeking = None;
        media.next_seek = None;
        match Player::open(&uri, &options) {
            Ok(player) => {
                let events = player.events();
                player.set_subtitle_offset(Duration::from_millis(media.offset_ms.unsigned_abs()), media.offset_ms < 0);
                media.player = Some(player);
                media.handoff = Some((at, play));
                self.queued.push(Task::run(events, move |event| Message::Player(feed, event)));
            }
            Err(failure) => {
                media.handoff = None;
                media.failure = Some(failure);
            }
        }
        self.orient();
    }

    pub(crate) fn advance(&mut self) -> bool {
        let Some(media) = &mut self.media else { return false };
        let next = media.clip + 1;
        let Some(following) = media.timeline.clips.get(next).copied() else { return false };
        media.clip = next;
        media.position = following.start;
        if following.from == media.loaded {
            media.seek(following.start, true);
            self.orient();
        } else {
            self.switch_to(following.from, following.start, true);
        }
        true
    }

    pub(crate) fn hover_grabber(&mut self, from: usize) -> Option<&Grabber> {
        let media = self.media.as_mut()?;
        if from == crate::timeline::MAIN {
            return media.grabber.as_ref();
        }
        if !media.grabbers.contains_key(&from) {
            let uri = media.timeline.uri(from, &media.uri).to_string();
            let (grabber, results) = Grabber::spawn(&uri, PREVIEW_WIDTH);
            let generation = media.generation;
            self.queued.push(Task::run(results, move |frame| Message::Frame(generation, frame)));
            media.grabbers.insert(from, grabber);
        }
        media.grabbers.get(&from)
    }
}
