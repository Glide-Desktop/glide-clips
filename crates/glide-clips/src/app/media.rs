use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glide_video::frames::Grabber;
use glide_video::info::Info;
use glide_video::media::{Chapter, Failure, Kind, TrackKind, Tracks};
use glide_video::player::{Cue, Playback, Player};
use iced::widget::image::Handle;

use super::{FRAMES_KEPT, SEEK_PATIENCE, STRIP};
use crate::memory;
use crate::timeline::Timeline;

const LAST_FRAME: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Aspect {
    #[default]
    File,
    Fill,
    Cinema,
}

#[allow(clippy::struct_excessive_bools)] // Independent player switches, each driven by its own message
pub struct Media {
    pub uri: String,
    pub path: Option<PathBuf>,
    pub title: String,
    pub player: Option<Player>,
    pub info: Option<Info>,
    pub kind: Kind,
    pub playback: Playback,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub buffered: f32,
    pub rate: f64,
    pub keep_pitch: bool,
    pub volume: f64,
    pub muted: bool,
    pub repeat: bool,
    pub chapters: Vec<Chapter>,
    pub tracks: Tracks,
    pub selected: Vec<String>,
    pub text_track: Option<String>,
    pub cue: Option<(Cue, Instant)>,
    pub offset_ms: i64,
    pub failure: Option<Failure>,
    pub reached: Duration,
    pub buffering: Option<u8>,
    pub live: bool,
    pub sound_only: bool,
    pub aspect: Aspect,
    pub timeline: Timeline,
    pub clip: usize,
    pub frames: HashMap<u32, Handle>,
    pub frame_order: VecDeque<u32>,
    pub chapter_frames: HashMap<usize, Handle>,
    pub strip: Vec<Option<Handle>>,
    pub hover: Option<u32>,
    pub grabber: Option<Grabber>,
    pub grabbers: HashMap<usize, Grabber>,
    pub feed: u64,
    pub loaded: usize,
    pub handoff: Option<(Duration, bool)>,
    pub seeking: Option<Instant>,
    pub next_seek: Option<(Duration, bool)>,
    pub restore: Option<Vec<String>>,
    pub video_subtitles: bool,
    pub prefer_external: bool,
    pub sidecar_lines: Vec<glide_video::media::Line>,
    pub sidecar_on: bool,
    pub generation: u64,
    pub remembered: Option<memory::Entry>,
    pub tracks_restored: bool,
    pub art: Option<String>,
    pub cover: Option<Handle>,
    pub details: bool,
    pub playing_since_open: bool,
    pub suburi: Option<String>,
    pub buffer_hold: bool,
}

impl Media {
    #[must_use]
    pub fn new(uri: String, path: Option<PathBuf>, generation: u64) -> Self {
        Self {
            title: title_of(&uri, path.as_deref()),
            uri,
            path,
            player: None,
            info: None,
            kind: Kind::Video,
            playback: Playback::Stopped,
            position: Duration::ZERO,
            duration: None,
            buffered: 0.0,
            rate: 1.0,
            keep_pitch: true,
            volume: 0.7,
            muted: false,
            repeat: false,
            chapters: Vec::new(),
            tracks: Tracks::default(),
            selected: Vec::new(),
            text_track: None,
            cue: None,
            offset_ms: 0,
            failure: None,
            reached: Duration::ZERO,
            buffering: None,
            live: false,
            sound_only: false,
            aspect: Aspect::File,
            timeline: Timeline::whole(Duration::ZERO),
            clip: 0,
            frames: HashMap::new(),
            frame_order: VecDeque::new(),
            chapter_frames: HashMap::new(),
            strip: vec![None; STRIP],
            hover: None,
            grabber: None,
            grabbers: HashMap::new(),
            feed: generation,
            loaded: crate::timeline::MAIN,
            handoff: None,
            seeking: None,
            next_seek: None,
            restore: None,
            video_subtitles: false,
            prefer_external: false,
            sidecar_lines: Vec::new(),
            sidecar_on: false,
            generation,
            remembered: None,
            tracks_restored: false,
            art: None,
            cover: None,
            details: false,
            playing_since_open: false,
            suburi: None,
            buffer_hold: false,
        }
    }

    pub(crate) fn stem(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| self.title.clone(), |stem| stem.to_string_lossy().into_owned())
    }

    #[must_use]
    pub fn playing(&self) -> bool {
        self.playback == Playback::Playing
    }

    #[must_use]
    pub fn in_flight(&self) -> bool {
        self.seeking.is_some_and(|since| since.elapsed() < SEEK_PATIENCE)
    }

    pub(crate) fn seek(&mut self, to: Duration, accurate: bool) {
        if let Some((at, _)) = &mut self.handoff {
            *at = to;
            return;
        }
        if self.in_flight() {
            self.next_seek = Some((to, accurate));
            return;
        }
        self.next_seek = None;
        let edited = self.timeline.edited();
        let stop = self.timeline.clips.get(self.clip).filter(|_| edited).map(|clip| clip.end);
        let to = stop.map_or(to, |stop| to.min(stop.saturating_sub(LAST_FRAME)));
        if let Some(player) = &mut self.player {
            self.seeking = player.seek(to, accurate || edited, stop).then(Instant::now);
        }
    }

    pub(crate) fn seek_done(&mut self) {
        self.seeking = None;
        if let Some((to, accurate)) = self.next_seek.take() {
            self.seek(to, accurate);
        }
    }

    pub(crate) fn keep_frame(&mut self, bucket: u32, frame: Handle) {
        if self.frames.insert(bucket, frame).is_none() {
            self.frame_order.push_back(bucket);
        }
        if self.frame_order.len() > FRAMES_KEPT
            && let Some(oldest) = self.frame_order.pop_front()
        {
            self.frames.remove(&oldest);
        }
    }

    #[must_use]
    pub fn length(&self) -> Duration {
        if self.timeline.edited() { self.timeline.total() } else { self.duration.unwrap_or_default() }
    }

    #[must_use]
    pub fn at(&self) -> Duration {
        if self.timeline.edited() { self.timeline.total_at(self.clip, self.position) } else { self.position }
    }

    #[must_use]
    pub fn fraction(&self) -> f32 {
        let length = self.length().as_secs_f64();
        if length <= 0.0 { 0.0 } else { (self.at().as_secs_f64() / length).clamp(0.0, 1.0) as f32 }
    }

    #[must_use]
    pub fn chapter(&self) -> Option<usize> {
        glide_video::media::chapter_at(&self.chapters, self.position)
    }

    #[must_use]
    pub fn video_size(&self) -> Option<(u32, u32)> {
        self.info.as_ref().and_then(|info| info.video.as_ref()).map(|video| (video.width, video.height))
    }

    #[must_use]
    pub fn showing_video(&self) -> bool {
        self.kind == Kind::Video && !self.sound_only && !matches!(self.failure, Some(Failure::Missing { .. }))
    }

    #[must_use]
    pub fn text_tracks(&self) -> Vec<&glide_video::media::Track> {
        self.tracks.of(TrackKind::Text).collect()
    }

    #[must_use]
    pub fn selected_of(&self, kind: TrackKind) -> Option<&str> {
        self.selected.iter().find(|id| self.tracks.get(id).is_some_and(|track| track.kind == kind)).map(String::as_str)
    }
}

#[must_use]
pub fn title_of(uri: &str, path: Option<&Path>) -> String {
    if let Some(name) = path.and_then(Path::file_name) {
        return name.to_string_lossy().into_owned();
    }
    let last = uri.rsplit('/').find(|part| !part.is_empty()).unwrap_or(uri);
    String::from_utf8_lossy(&glide_config::uri::decode(last)).into_owned()
}
