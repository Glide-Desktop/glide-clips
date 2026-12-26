use std::time::{Duration, Instant};

use glide_sdk::Shell;
use iced::Task;

use crate::app::{App, Exporting, Media, Message, Mode, SEEK_PATIENCE};

const SAVE_EVERY: Duration = Duration::from_mins(1);
const EXPORT_NOTICE: Duration = Duration::from_secs(8);
const CUE_LINGER: Duration = Duration::from_millis(100);
const STEP: Duration = Duration::from_millis(250);
const SECOND: Duration = Duration::from_secs(1);
const UNWATCHED: Duration = Duration::from_secs(10);
const SOONEST: Duration = Duration::from_millis(20);

fn follow_player(media: &mut Media) {
    if let Some(player) = &media.player {
        if let Some(position) = player.position().filter(|_| media.handoff.is_none() && !media.in_flight()) {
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
        && cue.duration.is_some_and(|length| shown.elapsed() > length + CUE_LINGER)
    {
        media.cue = None;
    }
    if media.sidecar_on && media.loaded == crate::timeline::MAIN {
        let text = glide_video::media::text_at(&media.sidecar_lines, script_time(media));
        if media.cue.as_ref().map(|(cue, _)| &cue.text) != text.as_ref() {
            media.cue = text.map(|text| (glide_video::player::Cue { text, duration: None }, now));
        }
    } else if media.sidecar_on {
        media.cue = None;
    }
}

fn script_time(media: &Media) -> Duration {
    let shift = Duration::from_millis(media.offset_ms.unsigned_abs());
    if media.offset_ms >= 0 { media.position.saturating_sub(shift) } else { media.position + shift }
}

pub(super) fn until_change(media: &Media, trim_end: Option<f32>, now: Instant) -> Option<Duration> {
    let main = media.loaded == crate::timeline::MAIN;
    let shift = Duration::from_millis(media.offset_ms.unsigned_abs());
    let line = (media.sidecar_on && main)
        .then(|| glide_video::media::next_change(&media.sidecar_lines, script_time(media)))
        .flatten()
        .map(|at| if media.offset_ms >= 0 { at + shift } else { at.saturating_sub(shift) });
    let chapter = media.chapters.get(media.chapter().map_or(0, |at| at + 1)).map(|chapter| chapter.start);
    let end = trim_end.map(|end| media.length().mul_f32(end).saturating_sub(media.at()));
    let played = line
        .into_iter()
        .chain(chapter)
        .map(|at| at.saturating_sub(media.position))
        .chain(end)
        .min()
        .map(|left| left.div_f64(media.rate.max(0.01)));
    let faded = media
        .cue
        .as_ref()
        .and_then(|(cue, shown)| Some((*shown + cue.duration? + CUE_LINGER).saturating_duration_since(now)));
    played.into_iter().chain(faded).min()
}

impl App {
    pub(crate) fn follow(&mut self) {
        let Some(media) = &mut self.media else { return };
        follow_player(media);
        if media.playing() {
            media.reached = media.reached.max(media.position);
        }
    }

    pub(crate) fn settle(&mut self, ticked: bool, announce: bool) {
        let now = Instant::now();
        if let Some(media) = &mut self.media {
            follow_cues(media, now);
        }
        let watching = self.media.as_ref().is_some_and(|media| media.playing() && media.showing_video());
        if let Some(surface) = &mut self.surface
            && surface.inhibiting() != watching
        {
            surface.inhibit_idle(watching);
        }
        let mut wanted = self.next_tick(now);
        if announce {
            self.publish();
        } else {
            wanted = Some(wanted.map_or(STEP, |after| after.min(STEP)));
        }
        let wanted = wanted.map(|after| after.max(SOONEST));
        self.tick = match (wanted, self.tick) {
            (Some(after), Some((from, planned))) if !ticked && from + planned <= now + after => Some((from, planned)),
            (wanted, _) => wanted.map(|after| (now, after)),
        };
    }

    fn next_tick(&self, now: Instant) -> Option<Duration> {
        let notice = self
            .export_done_at
            .filter(|_| matches!(self.exporting, Some(Exporting::Done(_))))
            .map(|at| (at + EXPORT_NOTICE).saturating_duration_since(now));
        notice.into_iter().chain(self.media.as_ref().and_then(|media| self.media_tick(media, now))).min()
    }

    fn media_tick(&self, media: &Media, now: Instant) -> Option<Duration> {
        let late = media.next_seek.map(|_| SEEK_PATIENCE);
        if !media.playing() {
            return late.or((media.live && media.failure.is_none()).then_some(SECOND));
        }
        let trim_end = if let Mode::Trim { end, .. } = self.mode { Some(end) } else { None };
        let controls = self.chrome.shown && self.mode == Mode::Play;
        let steady = if controls || self.inspector || media.rate <= 0.0 {
            STEP
        } else if self.pip || !media.showing_video() {
            let marks = if self.pip { self.window.size.width } else { crate::view::states::WAVE_BARS as f32 };
            media.length().div_f32(marks.max(1.0)).clamp(STEP, SECOND)
        } else {
            UNWATCHED
        };
        late.into_iter().chain(until_change(media, trim_end, now)).chain([steady]).min()
    }

    pub(super) fn tick(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        let now = Instant::now();
        if let Some(Exporting::Done(_)) = &self.exporting
            && self.export_done_at.is_some_and(|at| at.elapsed() >= EXPORT_NOTICE)
        {
            self.exporting = None;
        }
        let Some(media) = &mut self.media else { return Task::none() };
        if media.next_seek.is_some() && !media.in_flight() {
            media.seek_done();
        }
        if let Mode::Trim { end, .. } = self.mode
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
            && !matches!(self.exporting, Some(Exporting::Form(_) | Exporting::Done(_)))
            && self.ocr.is_none()
        {
            self.chrome.shown = false;
        }
        if playing && self.saved_at.elapsed() >= SAVE_EVERY {
            self.remember();
        }
        Task::none()
    }

    pub(crate) fn track_pointer(&mut self, pointer: iced::Point) {
        if pointer != self.chrome.pointer {
            self.chrome.pointer = pointer;
            self.chrome.moved = Instant::now();
            if self.media.is_some() {
                self.chrome.shown = true;
            }
        }
    }
}
