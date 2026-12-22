use std::time::{Duration, Instant};

use glide_sdk::Shell;
use glide_video::media::Kind;
use iced::Task;

use crate::app::{App, Exporting, Media, Message, Mode};

const SAVE_EVERY: u32 = 20;

fn follow_player(media: &mut Media) {
    if let Some(player) = &media.player {
        if let Some(position) = player.position().filter(|_| media.handoff.is_none()) {
            media.position = position;
        }
        if let Some(duration) = player
            .duration()
            .filter(|duration| !duration.is_zero() && media.loaded == crate::timeline::MAIN && media.handoff.is_none())
        {
            if media.duration != Some(duration) && !media.timeline.edited() {
                media.timeline = crate::timeline::Timeline::whole(duration);
            }
            media.duration = Some(duration);
        }
        media.buffered = player.buffered().map_or(0.0, |buffered| buffered as f32);
    }
}

fn follow_cues(media: &mut Media, now: Instant) {
    if let Some((cue, shown)) = &media.cue
        && cue.duration.is_some_and(|length| shown.elapsed() > length + Duration::from_millis(100))
    {
        media.cue = None;
    }
    if media.sidecar_on && media.loaded == crate::timeline::MAIN {
        let shift = Duration::from_millis(media.offset_ms.unsigned_abs());
        let at = if media.offset_ms >= 0 { media.position.saturating_sub(shift) } else { media.position + shift };
        let text = glide_video::media::text_at(&media.sidecar_lines, at);
        if media.cue.as_ref().map(|(cue, _)| &cue.text) != text.as_ref() {
            media.cue = text.map(|text| (glide_video::player::Cue { text, duration: None }, now));
        }
    } else if media.sidecar_on {
        media.cue = None;
    }
}

impl App {
    pub(super) fn tick(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        self.ticks = self.ticks.wrapping_add(1);
        let now = Instant::now();
        self.track_pointer(shell.pointer(), now);
        if let Some(Exporting::Done(_)) = &self.exporting
            && self.export_done_at.is_some_and(|at| at.elapsed() > Duration::from_secs(8))
        {
            self.exporting = None;
        }
        let Some(media) = &mut self.media else { return Task::none() };
        follow_player(media);
        if media.playing() {
            media.reached = media.reached.max(media.position);
        }
        follow_cues(media, now);
        let boundary = media.timeline.edited().then(|| media.timeline.clips.get(media.clip).copied()).flatten();
        let ended = boundary.is_some_and(|clip| {
            media.playing() && media.handoff.is_none() && media.position + Duration::from_millis(60) >= clip.end
        });
        if ended {
            self.clip_ended();
        }
        if let Mode::Trim { end, .. } = self.mode
            && let Some(media) = &self.media
            && media.playing()
            && media.fraction() >= end
        {
            self.with_player(glide_video::player::Player::pause);
        }
        let playing = self.media.as_ref().is_some_and(crate::app::Media::playing);
        let quiet = now.duration_since(self.chrome.moved) >= crate::app::IDLE;
        if playing
            && quiet
            && self.mode == Mode::Play
            && !shell.has_dialog()
            && self.exporting.is_none()
            && self.ocr.is_none()
        {
            self.chrome.shown = false;
        }
        let video = self.media.as_ref().is_some_and(|media| media.kind == Kind::Video);
        if let Some(surface) = &mut self.surface
            && surface.inhibiting() != (playing && video)
        {
            surface.inhibit_idle(playing && video);
        }
        if self.ticks.is_multiple_of(SAVE_EVERY) && playing {
            self.remember();
        }
        self.publish();
        Task::none()
    }

    fn track_pointer(&mut self, pointer: iced::Point, now: Instant) {
        if pointer != self.chrome.pointer {
            self.chrome.pointer = pointer;
            self.chrome.moved = now;
            if self.media.is_some() {
                self.chrome.shown = true;
            }
        }
    }
}
