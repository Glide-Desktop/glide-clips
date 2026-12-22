use std::time::{Duration, Instant};

use glide_sdk::Shell;
use glide_sdk::window::Action;
use glide_video::media::TrackKind;
use iced::Task;

use crate::app::{App, Exporting, Message, Mode};
use crate::keys::{self, Command};

impl App {
    pub(super) fn command(&mut self, command: Command, shell: &mut Shell<Message>) -> Task<Message> {
        self.chrome.shown = true;
        self.chrome.moved = Instant::now();
        match command {
            Command::PlayPause => return self.dispatch(Message::TogglePlay, shell),
            Command::Pause => self.pause(),
            Command::Shuttle(forward) => self.shuttle(forward),
            Command::Skip(seconds) => return self.dispatch(Message::Skip(seconds), shell),
            Command::Step(forward) => return self.dispatch(Message::Step(forward), shell),
            Command::Volume(delta) => {
                let volume = self.media.as_ref().map_or(0.7, |media| media.volume) + f64::from(delta);
                self.set_volume(volume);
            }
            Command::Mute => return self.dispatch(Message::ToggleMute, shell),
            Command::Fullscreen => return self.dispatch(Message::Window(Action::ToggleFullscreen), shell),
            Command::Escape => return self.escape(shell),
            Command::Subtitles => self.toggle_subtitles(),
            Command::NextText => self.cycle(TrackKind::Text),
            Command::NextAudio => self.cycle(TrackKind::Audio),
            Command::Slower | Command::Faster => {
                let rate = self.media.as_ref().map_or(1.0, |media| media.rate);
                self.set_rate(keys::step_speed(rate, command == Command::Faster));
            }
            Command::NormalSpeed => self.set_rate(1.0),
            Command::Chapter(forward) => return self.step_chapter(forward, shell),
            Command::Trim => return self.enter_trim(),
            Command::Split => return self.split(),
            Command::Export => return self.export_open(),
            Command::Inspector => self.inspector = !self.inspector,
            Command::Pip => return self.dispatch(Message::Pip, shell),
            Command::Open => return self.choose(),
            Command::OpenAddress => return self.dispatch(Message::AddressDialog, shell),
            Command::Shortcuts => return self.dispatch(Message::Shortcuts, shell),
            Command::MarkIn | Command::MarkOut => self.mark(command),
            Command::Confirm => {
                return match self.mode {
                    Mode::Trim { .. } => self.trim_apply(),
                    Mode::Clips { .. } => self.dispatch(Message::ClipsDone, shell),
                    Mode::Play => Task::none(),
                };
            }
            Command::Delete => return self.dispatch(Message::RemoveClip, shell),
            Command::CopyFrame => return self.copy_frame(shell),
            Command::TextOnFrame => return self.text_on_frame(),
            Command::RotateLeft => return self.dispatch(Message::TurnClip(false), shell),
        }
        Task::none()
    }

    fn pause(&mut self) {
        if let Some(media) = &self.media {
            if (media.rate - 1.0).abs() > f64::EPSILON && media.playing() {
                self.set_rate(1.0);
            }
            self.set_playing(false);
        }
    }

    fn shuttle(&mut self, forward: bool) {
        let rate = self.media.as_ref().map_or(1.0, |media| media.rate);
        let playing = self.media.as_ref().is_some_and(crate::app::Media::playing);
        let next = if playing {
            keys::shuttle(rate, forward)
        } else if forward {
            1.0
        } else {
            -1.0
        };
        self.set_rate(next);
        self.set_playing(true);
    }

    fn escape(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        if self.pip {
            return self.set_pip(false);
        } else if self.ocr.is_some() {
            self.ocr = None;
        } else if self.inspector {
            self.inspector = false;
        } else if matches!(self.exporting, Some(Exporting::Form(_))) {
            self.exporting = None;
        } else if self.mode != Mode::Play {
            self.mode = Mode::Play;
        } else if self.window.frame == glide_sdk::window::Frame::Fullscreen {
            shell.window_action(Action::ToggleFullscreen);
        }
        Task::none()
    }

    fn step_chapter(&mut self, forward: bool, shell: &mut Shell<Message>) -> Task<Message> {
        let Some(media) = &self.media else { return Task::none() };
        let current = media.chapter();
        let target = match (current, forward) {
            (Some(at), true) => Some(at + 1),
            (None, true) => Some(0),
            (Some(at), false) => {
                let into = media
                    .chapters
                    .get(at)
                    .map_or(Duration::ZERO, |chapter| media.position.saturating_sub(chapter.start));
                Some(if into > Duration::from_secs(3) { at } else { at.saturating_sub(1) })
            }
            (None, false) => None,
        };
        match target.filter(|index| *index < media.chapters.len()) {
            Some(index) => self.dispatch(Message::GoChapter(index), shell),
            None => Task::none(),
        }
    }

    fn mark(&mut self, command: Command) {
        if let Mode::Trim { start, end, head } = self.mode {
            let least = 0.01;
            self.mode = if command == Command::MarkIn {
                Mode::Trim { start: head.min(end - least).max(0.0), end, head }
            } else {
                Mode::Trim { start, end: head.max(start + least).min(1.0), head }
            };
        }
    }

    pub(super) fn on_mpris(
        &mut self, command: glide_video::mpris::Command, shell: &mut Shell<Message>,
    ) -> Task<Message> {
        use glide_video::mpris::Command as Remote;
        match command {
            Remote::PlayPause => self.dispatch(Message::TogglePlay, shell),
            Remote::Play => {
                self.set_playing(true);
                Task::none()
            }
            Remote::Pause | Remote::Stop => {
                self.set_playing(false);
                Task::none()
            }
            Remote::Next => self.command(Command::Chapter(true), shell),
            Remote::Previous => self.command(Command::Chapter(false), shell),
            Remote::SeekBy(micros) => {
                let Some(media) = &self.media else { return Task::none() };
                let offset = Duration::from_micros(micros.unsigned_abs());
                let at = if micros < 0 { media.at().saturating_sub(offset) } else { media.at() + offset };
                let at = at.min(media.length());
                self.seek_timeline(at, false);
                Task::none()
            }
            Remote::SetPosition(position) => {
                self.seek_source(position);
                Task::none()
            }
            Remote::Raise => {
                shell.window_action(Action::Activate);
                Task::none()
            }
            Remote::Quit => self.quit(shell),
        }
    }
}
