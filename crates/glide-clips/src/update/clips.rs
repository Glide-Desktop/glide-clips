use std::path::{Path, PathBuf};
use std::time::Duration;

use glide_sdk::Shell;
use iced::Task;

use super::user_dir;
use crate::app::{App, Message, Mode, later, uri_of};
use crate::i18n::Key;

impl App {
    pub(super) fn select_clip(&mut self, index: usize) {
        if let Some(media) = &mut self.media
            && index < media.timeline.clips.len()
        {
            media.timeline.selected = index;
            let at = media.timeline.offset_of(index);
            self.seek_timeline(at, true);
            self.orient();
        }
    }

    pub(super) fn move_clip(&mut self, from: usize, to: usize) -> Task<Message> {
        self.mode = Mode::Clips { dragging: None };
        if let Some(media) = &mut self.media
            && media.timeline.reorder(from, to)
        {
            return self.rearranged();
        }
        Task::none()
    }

    pub(super) fn remove_clip(&mut self) -> Task<Message> {
        if let Some(media) = &mut self.media {
            let index = media.timeline.selected;
            if media.timeline.remove(index) {
                return self.rearranged();
            }
        }
        Task::none()
    }

    pub(super) fn turn_clip(&mut self, clockwise: bool) {
        if let Some(media) = &mut self.media {
            media.timeline.turn(clockwise);
        }
        self.orient();
        self.place();
    }

    pub(super) fn flip_clip(&mut self, horizontal: bool) {
        if let Some(media) = &mut self.media {
            media.timeline.flip(horizontal);
        }
        self.orient();
    }

    pub(super) fn probe_clip(path: PathBuf) -> Task<Message> {
        let uri = uri_of(&path);
        later(
            move || {
                let length =
                    glide_video::info::discover(&uri, Duration::from_secs(15)).ok().and_then(|info| info.duration);
                (path, length)
            },
            |(path, length)| Message::ClipProbed(path, length),
        )
    }

    fn rearranged(&mut self) -> Task<Message> {
        if let Some(media) = &self.media {
            let at = media.timeline.offset_of(media.timeline.selected);
            self.seek_timeline(at, true);
            self.orient();
        }
        self.request_strip()
    }

    pub(super) fn choose_clip(&mut self) -> Task<Message> {
        self.set_playing(false);
        let folder = self
            .media
            .as_ref()
            .and_then(|media| media.path.as_deref())
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| user_dir("XDG_VIDEOS_DIR", "Videos"));
        self.pick(glide_sdk::chooser::Purpose::Open, self.t(Key::AddClip), folder, Message::ClipChosen)
    }

    pub(super) fn clip_probed(
        &mut self, path: &Path, length: Option<Duration>, shell: &mut Shell<Message>,
    ) -> Task<Message> {
        let Some(media) = &mut self.media else { return Task::none() };
        let added = length.is_some_and(|length| {
            media.timeline.append(crate::timeline::Source {
                uri: uri_of(path),
                title: crate::app::title_of(&uri_of(path), Some(path)),
                path: Some(path.to_path_buf()),
                length,
            })
        });
        if !added {
            shell.toast(self.t(Key::ClipUnreadable));
            return Task::none();
        }
        if !matches!(self.mode, Mode::Clips { .. }) {
            self.mode = Mode::Clips { dragging: None };
        }
        self.rearranged()
    }

    pub(super) fn split(&mut self) -> Task<Message> {
        let Some(media) = &mut self.media else { return Task::none() };
        if media.live {
            return Task::none();
        }
        let at = media.at();
        if media.timeline.split(at) {
            media.clip = media.timeline.selected;
            if !matches!(self.mode, Mode::Clips { .. }) {
                self.mode = Mode::Clips { dragging: None };
            }
            return self.request_strip();
        }
        Task::none()
    }

    pub(crate) fn orient(&self) {
        let Some(media) = &self.media else { return };
        let transform = media.timeline.clips.get(media.clip).map(|clip| clip.transform).unwrap_or_default();
        if let Some(player) = &media.player {
            player.orient(transform);
        }
    }
}
