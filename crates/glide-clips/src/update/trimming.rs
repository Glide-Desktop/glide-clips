use std::time::Duration;

use glide_sdk::widget::player::Trim;
use iced::Task;

use crate::app::{App, Message, Mode};

impl App {
    pub(super) fn trim_play(&mut self) {
        if let Mode::Trim { start, .. } = self.mode {
            let at = self.media.as_ref().map_or(Duration::ZERO, |media| media.length().mul_f32(start));
            self.seek_timeline(at, true);
            self.set_playing(true);
        }
    }

    pub(super) fn open_trim(&mut self) -> Task<Message> {
        self.open_in_trim = false;
        self.set_playing(false);
        self.mode = Mode::Trim { start: 0.0, end: 1.0, head: 0.0 };
        self.request_strip()
    }

    pub(super) fn enter_trim(&mut self) -> Task<Message> {
        let Some(media) = &self.media else { return Task::none() };
        if media.live || media.length().is_zero() {
            return Task::none();
        }
        let head = media.fraction();
        self.set_playing(false);
        self.mode = Mode::Trim { start: 0.0, end: 1.0, head };
        self.request_strip()
    }

    pub(super) fn trim_changed(&mut self, change: Trim) -> Task<Message> {
        let Mode::Trim { start, end, head } = self.mode else { return Task::none() };
        let length = self.media.as_ref().map_or(Duration::ZERO, crate::app::Media::length);
        match change {
            Trim::Start(value) => {
                self.mode = Mode::Trim { start: value, end, head: head.max(value) };
                self.seek_timeline(length.mul_f32(value), false);
            }
            Trim::End(value) => {
                self.mode = Mode::Trim { start, end: value, head: head.min(value) };
                self.seek_timeline(length.mul_f32(value), false);
            }
            Trim::Playhead(value) => {
                self.mode = Mode::Trim { start, end, head: value };
                self.seek_timeline(length.mul_f32(value), true);
            }
            Trim::Released => {
                let head = match self.mode {
                    Mode::Trim { head, .. } => head,
                    _ => head,
                };
                self.seek_timeline(length.mul_f32(head), true);
            }
        }
        Task::none()
    }

    pub(super) fn trim_apply(&mut self) -> Task<Message> {
        let Mode::Trim { start, end, .. } = self.mode else { return Task::none() };
        self.mode = Mode::Play;
        let Some(media) = &mut self.media else { return Task::none() };
        let length = media.length();
        media.timeline.trim(length.mul_f32(start), length.mul_f32(end));
        media.clip = 0;
        self.seek_timeline(Duration::ZERO, true);
        Task::none()
    }
}
