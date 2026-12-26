use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glide_video::frames;
use glide_video::media::{Failure, Kind, TrackKind};
use glide_video::player::{Event, Playback};
use iced::Task;
use iced::widget::image::Handle;

use crate::app::{App, Message};
use crate::memory;

fn rgba_handle(frame: frames::Frame) -> Handle {
    Handle::from_rgba(frame.width, frame.height, frame.rgba)
}

impl App {
    pub(super) fn frame_ready(&mut self, generation: u64, frame: frames::Frame) {
        if let Some(media) = self.media.as_mut().filter(|media| media.generation == generation) {
            if frame.tag >= crate::app::CHAPTER_TAG {
                media.chapter_frames.insert((frame.tag - crate::app::CHAPTER_TAG) as usize, rgba_handle(frame));
            } else {
                media.keep_frame(frame.tag as u32, rgba_handle(frame));
            }
        }
    }

    pub(super) fn strip_ready(&mut self, generation: u64, frame: frames::Frame) {
        if let Some(media) = self.media.as_mut().filter(|media| media.generation == generation) {
            let times = frames::strip_times(media.timeline.total(), crate::app::STRIP);
            let (at, from) = (frame.at, frame.tag as usize);
            let index = times.iter().position(|time| {
                media.timeline.locate(*time).is_some_and(|(clip, source)| {
                    source == at && media.timeline.clips.get(clip).is_some_and(|clip| clip.from == from)
                })
            });
            if let Some(slot) = index.and_then(|index| media.strip.get_mut(index)) {
                *slot = Some(rgba_handle(frame));
            }
        }
    }

    pub(super) fn cover_ready(&mut self, path: &Path, made: Option<PathBuf>) {
        let Some(made) = made else { return };
        if let Some(media) = self.media.as_mut().filter(|media| media.path.as_deref() == Some(path)) {
            media.art = Some(crate::app::uri_of(&made));
        }
        if let Some(recent) = self.recents.iter_mut().find(|recent| recent.path == path) {
            recent.cover = Some(Handle::from_path(made));
        }
    }

    pub(super) fn on_loaded(
        &mut self, generation: u64, result: Result<glide_video::info::Info, String>,
    ) -> Task<Message> {
        if self.media.as_ref().is_none_or(|media| media.generation != generation) {
            return Task::none();
        }
        if let Ok(info) = result {
            let info_task = self.on_info(generation, Some(Box::new(info)));
            if self.open_in_trim {
                let strip = self.open_trim();
                Task::batch([info_task, strip])
            } else {
                info_task
            }
        } else {
            self.open_in_trim = false;
            Task::none()
        }
    }

    pub(super) fn clip_ended(&mut self) {
        if self.advance() {
            return;
        }
        let repeat = self.media.as_ref().is_some_and(|media| media.repeat);
        if repeat {
            self.seek_timeline(Duration::ZERO, true);
        } else {
            self.with_player(glide_video::player::Player::pause);
        }
    }

    fn on_state(&mut self, playback: Playback) {
        let Some(media) = &mut self.media else { return };
        if playback != Playback::Stopped
            && let Some((at, play)) = media.handoff.take()
        {
            let rate = media.rate;
            let restore = if media.loaded == crate::timeline::MAIN { media.restore.take() } else { None };
            if let Some(ids) = restore.filter(|ids| !ids.is_empty()) {
                media.selected = ids;
                media.select_in_player();
            }
            media.seek(at, true);
            if let Some(player) = &mut media.player {
                if (rate - 1.0).abs() > f64::EPSILON {
                    player.set_rate(rate);
                }
                if play {
                    player.play();
                }
            }
            media.playback = if play { Playback::Playing } else { Playback::Paused };
            self.publish();
            return;
        }
        let first = media.playback == Playback::Stopped && playback == Playback::Paused && !media.playing_since_open;
        media.playback = playback;
        if first {
            media.playing_since_open = true;
            let resume = media.remembered.as_ref().and_then(memory::Entry::resume);
            let rate = media.rate;
            if let Some(at) = resume {
                media.seek(at, false);
                media.position = at;
            }
            if let Some(player) = &mut media.player {
                player.play();
                if (rate - 1.0).abs() > f64::EPSILON {
                    player.set_rate(rate);
                }
            }
        }
        self.publish();
    }

    pub(super) fn on_player(&mut self, feed: u64, event: Event) -> Task<Message> {
        let Some(media) = self.media.as_mut().filter(|media| media.feed == feed) else {
            return Task::none();
        };
        if event == Event::SeekDone {
            media.seek_done();
            self.follow();
            return Task::none();
        }
        if event == Event::Eos && media.in_flight() {
            return Task::none();
        }
        if media.loaded != crate::timeline::MAIN {
            return self.on_other_source(event);
        }
        match event {
            Event::State(playback) => {
                self.on_state(playback);
            }
            Event::Duration => {
                if let Some(duration) = media.player.as_ref().and_then(glide_video::player::Player::duration) {
                    media.duration = Some(duration);
                    if !media.timeline.edited() {
                        media.timeline = crate::timeline::Timeline::whole(duration);
                    }
                }
            }
            Event::Buffering(percent) => {
                media.buffering = (percent < 100).then_some(percent);
                if !media.live
                    && let Some(player) = &media.player
                {
                    if percent < 100 && media.playback == Playback::Playing {
                        player.pause();
                        media.buffer_hold = true;
                    } else if percent >= 100 && media.buffer_hold {
                        media.buffer_hold = false;
                        player.play();
                    }
                }
            }
            Event::SeekDone | Event::Title(_) => {}
            Event::Eos if media.timeline.edited() && media.clip + 1 < media.timeline.clips.len() => {
                self.clip_ended();
            }
            Event::Eos => {
                if media.repeat {
                    self.seek_timeline(Duration::ZERO, true);
                    self.set_playing(true);
                } else {
                    media.playback = Playback::Paused;
                    self.with_player(glide_video::player::Player::pause);
                    self.chrome.shown = true;
                }
                self.remember();
            }
            Event::Failed(failure) => {
                let late = media.reached > Duration::from_secs(2);
                media.failure = Some(match failure {
                    Failure::Broken(_) | Failure::Other(_) if late => Failure::Broken(String::new()),
                    other => other,
                });
                if matches!(media.failure, Some(Failure::Missing { .. })) && media.kind == Kind::Video {
                    media.sound_only = false;
                }
                self.chrome.shown = true;
            }
            Event::Chapters(chapters) => {
                if !chapters.is_empty() && chapters != media.chapters {
                    media.chapters = chapters;
                    self.request_chapters();
                }
            }
            Event::Tracks(tracks) => self.on_tracks(tracks),
            Event::Selected(ids) => self.on_selected(ids),
            Event::Subtitle(cue) => {
                if !media.sidecar_on {
                    media.cue = cue.map(|cue| (cue, Instant::now()));
                }
            }
            Event::Live(live) => media.live = live,
        }
        Task::none()
    }

    fn on_tracks(&mut self, tracks: glide_video::media::Tracks) {
        let Some(media) = &mut self.media else { return };
        media.kind = glide_video::player::kind_of(&tracks);
        if media.text_track.is_none() {
            media.text_track = tracks.of(TrackKind::Text).next().map(|track| track.id.clone());
        }
        let external = tracks.of(TrackKind::Text).find(|track| track.external).map(|track| track.id.clone());
        media.tracks = tracks;
        if !media.sidecar_lines.is_empty() {
            media.tracks.push(crate::app::sidecar_track(media.suburi.as_deref()));
        }
        let external = external.or_else(|| (!media.sidecar_lines.is_empty()).then(|| crate::app::SIDECAR.into()));
        if media.prefer_external
            && let Some(id) = external
        {
            media.prefer_external = false;
            self.select_text(Some(id));
        }
    }

    fn on_selected(&mut self, ids: Vec<String>) {
        let Some(media) = &mut self.media else { return };
        let first = !media.tracks_restored && !ids.is_empty();
        media.tracks_restored |= first;
        media.selected = ids;
        if media.sidecar_on {
            let before = media.selected.len();
            media.selected.retain(|id| media.tracks.get(id).is_none_or(|track| track.kind != TrackKind::Text));
            if media.selected.len() != before
                && let Some(player) = &media.player
            {
                player.select(&media.selected);
            }
            media.selected.push(crate::app::SIDECAR.into());
        }
        if let Some(text) = media.selected_of(TrackKind::Text).map(str::to_string) {
            media.text_track = Some(text);
        }
        if first {
            self.apply_remembered_tracks();
        }
        self.follow_subtitle_style();
    }

    fn on_other_source(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::State(playback) => self.on_state(playback),
            Event::Eos => self.clip_ended(),
            Event::Failed(failure) => {
                if let Some(media) = &mut self.media {
                    media.failure = Some(failure);
                }
                self.chrome.shown = true;
            }
            Event::Buffering(percent) => {
                if let Some(media) = &mut self.media {
                    media.buffering = (percent < 100).then_some(percent);
                }
            }
            _ => {}
        }
        Task::none()
    }

    pub(super) fn on_info(&mut self, generation: u64, info: Option<Box<glide_video::info::Info>>) -> Task<Message> {
        let Some(media) = self.media.as_mut().filter(|media| media.generation == generation) else {
            return Task::none();
        };
        let Some(info) = info else { return Task::none() };
        if info.video.is_none() {
            media.kind = Kind::Audio;
        }
        media.live = info.live;
        if media.duration.is_none() {
            media.duration = info.duration;
            if let Some(duration) = info.duration {
                media.timeline = crate::timeline::Timeline::whole(duration);
            }
        }
        let chaptered = media.chapters.is_empty() && !info.chapters.is_empty();
        if chaptered {
            media.chapters.clone_from(&info.chapters);
        }
        media.info = Some((*info).clone());
        let cover = media.path.clone();
        if chaptered {
            self.request_chapters();
        }
        self.place();
        self.sync_aspect();
        let trim_task = if self.open_in_trim { self.open_trim() } else { Task::none() };
        let cover_task = match cover {
            Some(path) => crate::app::make_cover(path, Some(*info)),
            None => Task::none(),
        };
        Task::batch([trim_task, cover_task])
    }

    fn follow_subtitle_style(&mut self) {
        let Some(media) = &self.media else { return };
        if media.loaded != crate::timeline::MAIN || media.handoff.is_some() || media.sound_only {
            return;
        }
        let styled = media
            .selected_of(TrackKind::Text)
            .filter(|id| *id != crate::app::SIDECAR)
            .and_then(|id| media.tracks.get(id))
            .is_some_and(|track| {
                glide_video::player::styled_subtitles(track.codec.as_deref())
                    || glide_video::player::styled_subtitles(track.format.as_deref())
            });
        if styled != media.video_subtitles {
            if let Some(media) = &mut self.media {
                media.video_subtitles = styled;
            }
            self.reload();
        }
    }
}
