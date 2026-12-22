use std::time::Instant;

use glide_video::sink::Rect;
use glide_video::window_traits;
use iced::Task;

use super::{App, Aspect, Exporting, Media, Message, Mode};

const TOPLINE_INSET: f32 = 14.0;
const TOPLINE_GAP: f32 = 8.0;
const DISC: f32 = 28.0;
const DISC_TOP: f32 = TOPLINE_INSET + (TITLE_HEIGHT - DISC) / 2.0;
const TITLE_HEIGHT: f32 = 36.0;
pub const WINDOW_LEAST: iced::Size = iced::Size::new(480.0, 270.0);
pub const PIP_LEAST: iced::Size = iced::Size::new(384.0, 216.0);

impl App {
    pub(crate) fn rect(&self) -> Rect {
        let size = self.window.size;
        let video = self.media.as_ref().and_then(Media::video_size);
        let Some((width, height)) = video.filter(|(width, height)| *width > 0 && *height > 0) else {
            return Rect::sized(size.width, size.height);
        };
        let aspect = width as f32 / height as f32;
        let aspect_mode = self.media.as_ref().map(|media| media.aspect).unwrap_or_default();
        match aspect_mode {
            Aspect::File => Rect::sized(size.width, size.height),
            Aspect::Fill | Aspect::Cinema => {
                let target = if aspect_mode == Aspect::Fill { size.width / size.height.max(1.0) } else { 2.39 };
                let (w, h) = if aspect_mode == Aspect::Fill {
                    if aspect > target {
                        (size.height * aspect, size.height)
                    } else {
                        (size.width, size.width / aspect)
                    }
                } else {
                    let w = size.width.max(size.height * target);
                    (w, w / aspect)
                };
                Rect {
                    x: ((size.width - w) / 2.0).round() as i32,
                    y: ((size.height - h) / 2.0).round() as i32,
                    width: w.round() as i32,
                    height: h.round() as i32,
                }
            }
        }
    }

    pub(crate) fn place(&self) {
        if let Some(player) = self.media.as_ref().and_then(|media| media.player.as_ref()) {
            player.place(self.rect());
        }
    }

    #[must_use]
    pub fn wanted_aspect(&self) -> (u32, u32) {
        let Some(media) = self.media.as_ref().filter(|media| media.showing_video()) else { return (0, 0) };
        match media.aspect {
            Aspect::Fill => (0, 0),
            Aspect::Cinema => (239, 100),
            Aspect::File => media.video_size().filter(|(width, height)| *width > 0 && *height > 0).unwrap_or((0, 0)),
        }
    }

    pub(crate) fn sync_aspect(&mut self) {
        let wanted = self.wanted_aspect();
        if self.aspect_sent != Some(wanted) {
            self.aspect_sent = Some(wanted);
            window_traits::request(window_traits::Call::Aspect(wanted.0, wanted.1));
        }
    }

    #[must_use]
    pub fn blur_regions(&self) -> Vec<window_traits::Region> {
        use crate::view::edit::{CLIPS_PANEL, PANEL_GAP, PANEL_RADIUS, TRIM_PANEL};
        if !self.media.as_ref().is_some_and(|media| media.showing_video() && media.failure.is_none()) {
            return Vec::new();
        }
        let covered = self.pip || self.ocr.is_some() || matches!(self.exporting, Some(Exporting::Form(_)));
        if covered {
            return Vec::new();
        }
        let size = self.window.size;
        let region = |x: f32, y: f32, width: f32, height: f32, radius: f32| window_traits::Region {
            x: x.round() as i32,
            y: y.round() as i32,
            width: width.round() as i32,
            height: height.round() as i32,
            radius: radius.round() as i32,
        };
        let panel = |height: f32| {
            region(PANEL_GAP, size.height - PANEL_GAP - height, size.width - 2.0 * PANEL_GAP, height, PANEL_RADIUS)
        };
        match self.mode {
            Mode::Trim { .. } => vec![panel(TRIM_PANEL)],
            Mode::Clips { .. } => vec![panel(CLIPS_PANEL)],
            Mode::Play if self.chrome.shown => {
                let hud = crate::view::hud_rect(size);
                let disc = |x: f32| region(x, DISC_TOP, DISC, DISC, DISC / 2.0);
                vec![
                    region(hud.x, hud.y, hud.width, hud.height, PANEL_RADIUS),
                    disc(TOPLINE_INSET),
                    disc(size.width - TOPLINE_INSET - DISC),
                    disc(size.width - TOPLINE_INSET - 2.0 * DISC - TOPLINE_GAP),
                ]
            }
            Mode::Play => Vec::new(),
        }
    }

    pub(crate) fn sync_blur(&mut self) {
        let wanted = self.blur_regions();
        if self.blur_sent.as_ref() != Some(&wanted) {
            self.blur_sent = Some(wanted.clone());
            window_traits::request(window_traits::Call::Blur(wanted));
        }
    }

    pub(crate) fn set_pip(&mut self, on: bool) -> Task<Message> {
        let video = self.media.as_ref().is_some_and(Media::showing_video);
        if on == self.pip || (on && !video) {
            return Task::none();
        }
        self.pip = on;
        self.sync_aspect();
        self.chrome.shown = true;
        self.chrome.moved = Instant::now();
        let least = if on { PIP_LEAST } else { WINDOW_LEAST };
        iced::window::latest()
            .and_then(move |id| iced::window::set_min_size(id, Some(least)))
            .chain(Task::done(Message::PipAsk(on)))
    }
}
