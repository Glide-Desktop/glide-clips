use std::time::{Duration, Instant};

use glide_video::window_traits;
use iced::Task;

use crate::app::{App, Aspect, Message};

impl App {
    pub(super) fn toggle_mute(&mut self) {
        if let Some(media) = &mut self.media {
            media.muted = !media.muted;
            let muted = media.muted;
            self.with_player(|player| player.set_muted(muted));
        }
    }

    pub(super) fn seek_fraction(&mut self, fraction: f32) -> Task<Message> {
        let Some(media) = &self.media else { return Task::none() };
        let at = media.length().mul_f32(fraction.clamp(0.0, 1.0));
        self.drag_to(at, false);
        self.chrome.moved = Instant::now();
        Task::none()
    }

    pub(super) fn seek_released(&mut self) {
        self.remember();
        self.tell_seeked();
    }

    pub(super) fn shift_subtitles(&mut self, delta: i64) {
        if let Some(media) = &mut self.media {
            media.offset_ms = (media.offset_ms + delta).clamp(-10_000, 10_000);
            let offset = media.offset_ms;
            self.with_player(|player| {
                player.set_subtitle_offset(Duration::from_millis(offset.unsigned_abs()), offset < 0);
            });
        }
    }

    pub(super) fn go_chapter(&mut self, index: usize) {
        let start = self.media.as_ref().and_then(|media| media.chapters.get(index)).map(|chapter| chapter.start);
        if let Some(start) = start {
            self.seek_source(start);
        }
    }

    pub(super) fn toggle_on_top(&mut self) {
        self.on_top = !self.on_top;
        window_traits::request(window_traits::Call::KeepAbove(self.on_top));
    }

    pub(super) fn set_aspect(&mut self, aspect: Aspect) {
        if let Some(media) = &mut self.media {
            media.aspect = aspect;
        }
        self.sync_aspect();
        self.place();
    }

    pub(super) fn play_from_start(&mut self) {
        if let Some(media) = &mut self.media {
            media.failure = None;
        }
        self.seek_timeline(Duration::ZERO, true);
        self.set_playing(true);
    }

    pub(super) fn seek_live(&mut self) {
        let end =
            self.media.as_ref().and_then(|media| media.player.as_ref()).and_then(glide_video::player::Player::duration);
        if let Some(end) = end {
            self.seek_source(end.saturating_sub(Duration::from_secs(1)));
        }
    }

    pub(super) fn seek_source(&mut self, source: std::time::Duration) {
        let Some(media) = &self.media else { return };
        let at = if media.timeline.edited() {
            match media.timeline.clip_of(source, media.clip, media.loaded) {
                Some(index) => media.timeline.total_at(index, source),
                None => return,
            }
        } else {
            source
        };
        self.seek_timeline(at, true);
    }

    pub(super) fn hover(&mut self, bucket: Option<u32>) -> Task<Message> {
        let Some(media) = &mut self.media else { return Task::none() };
        media.hover = bucket;
        let Some(bucket) = bucket.filter(|bucket| !media.frames.contains_key(bucket)) else { return Task::none() };
        let fraction = (bucket as f32 + 0.5) / crate::app::BUCKETS as f32;
        let at = media.length().mul_f32(fraction);
        let (from, source) = media.timeline.locate(at).map_or((crate::timeline::MAIN, at), |(index, source)| {
            (media.timeline.clips.get(index).map_or(crate::timeline::MAIN, |clip| clip.from), source)
        });
        if let Some(grabber) = self.hover_grabber(from) {
            grabber.request(vec![(u64::from(bucket), source)], false);
        }
        Task::none()
    }

    pub(super) fn toggle_pitch(&mut self) -> Task<Message> {
        let Some(media) = &mut self.media else { return Task::none() };
        media.keep_pitch = !media.keep_pitch;
        self.reload();
        Task::none()
    }
}
