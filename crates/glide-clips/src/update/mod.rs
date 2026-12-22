mod clips;
mod commands;
mod events;
mod opening;
mod playing;
mod saving;
mod stills;
#[cfg(test)]
mod tests;
mod ticking;
mod trimming;

use std::time::Instant;

use glide_sdk::Shell;
use glide_sdk::window::Action;
use glide_video::export;
use glide_video::window_traits;
use iced::Task;

use crate::app::{App, Exporting, Message, Mode};
use crate::i18n::Key;

pub use opening::user_dir;

impl App {
    #[allow(clippy::too_many_lines)] // One arm per message; each arm is a short hand-off
    pub(crate) fn dispatch(&mut self, message: Message, shell: &mut Shell<Message>) -> Task<Message> {
        match message {
            Message::Handles(handles) => return self.attach(handles),
            Message::Dropped(dropped) => return self.dropped(dropped, shell),
            Message::SidecarLines(generation, lines) => self.sidecar_loaded(generation, lines),
            Message::Open => return self.choose(),
            Message::OpenPath(path) => return self.open_path(path, shell),
            Message::Chosen(Some(path)) | Message::OpenRecent(path) => {
                self.open_in_trim = false;
                return self.open_path(path, shell);
            }
            Message::Chosen(None) | Message::SubtitleChosen(None) | Message::Ignore => {}
            Message::AddressDialog => {
                self.address = Some(String::new());
                return iced::widget::operation::focus(crate::view::ADDRESS_FIELD);
            }
            Message::AddressEdited(text) => self.address = Some(text),
            Message::AddressConfirm => return self.confirm_address(shell),
            Message::AddressCancel => self.address = None,
            Message::Player(generation, event) => return self.on_player(generation, event),
            Message::Info(generation, info) => return self.on_info(generation, info),
            Message::Loaded(result) => return self.on_loaded(result),
            Message::Frame(generation, frame) => self.frame_ready(generation, frame),
            Message::Strip(generation, frame) => self.strip_ready(generation, frame),
            Message::Tick => return self.tick(shell),
            Message::Wake => {
                self.chrome.shown = true;
                self.chrome.moved = Instant::now();
                self.chrome.pointer = shell.pointer();
            }
            Message::Leave => self.pointer_left(),
            Message::TogglePlay => {
                let playing = self.media.as_ref().is_some_and(crate::app::Media::playing);
                self.set_playing(!playing);
            }
            Message::Skip(seconds) => self.skip(seconds),
            Message::Step(forward) => {
                let frame = self.frame_length();
                self.with_player(|player| player.step(forward, frame));
            }
            Message::Volume(volume) => self.set_volume(f64::from(volume)),
            Message::ToggleMute => self.toggle_mute(),
            Message::Seek(fraction) => return self.seek_fraction(fraction),
            Message::SeekReleased => self.publish(),
            Message::Hover(bucket) => return self.hover(bucket),
            Message::ToggleRemaining => self.remaining = !self.remaining,
            Message::Window(action) => shell.window_action(action),
            Message::WindowDrag => shell.window_action(Action::Drag),
            Message::Close => return self.quit(shell),
            Message::SpeedMenu => return self.menu(shell, crate::menus::Anchor::Speed),
            Message::TracksMenu => return self.menu(shell, crate::menus::Anchor::Tracks),
            Message::ChaptersMenu => return self.menu(shell, crate::menus::Anchor::Chapters),
            Message::MoreMenu => return self.menu(shell, crate::menus::Anchor::More),
            Message::AspectMenu => return self.menu(shell, crate::menus::Anchor::Aspect),
            Message::ContextMenu => {
                self.chrome.shown = true;
                shell.context_menu(crate::menus::context(self));
            }
            Message::SetSpeed(rate) => self.set_rate(rate),
            Message::KeepPitch => return self.toggle_pitch(),
            Message::PickText(pick) => self.select_text(pick),
            Message::PickAudio(id) => self.select_audio(&id),
            Message::SubtitleOffset(delta) => self.shift_subtitles(delta),
            Message::AddSubtitle => return self.choose_subtitle(),
            Message::SubtitleChosen(Some(path)) => return self.reopen_with_subtitle(&path),
            Message::GoChapter(index) => self.go_chapter(index),
            Message::ToggleRepeat => {
                if let Some(media) = &mut self.media {
                    media.repeat = !media.repeat;
                }
            }
            Message::ToggleOnTop => self.toggle_on_top(),
            Message::Pip => return self.set_pip(!self.pip),
            Message::PipAsk(on) => {
                if on == self.pip {
                    window_traits::request(window_traits::Call::PictureInPicture(on));
                }
            }
            Message::SetAspect(aspect) => self.set_aspect(aspect),
            Message::Command(command) => return self.command(command, shell),
            Message::EnterTrim => return self.enter_trim(),
            Message::TrimChanged(change) => return self.trim_changed(change),
            Message::TrimReset => {
                if let Mode::Trim { head, .. } = self.mode {
                    self.mode = Mode::Trim { start: 0.0, end: 1.0, head };
                }
            }
            Message::TrimApply => return self.trim_apply(),
            Message::TrimCancel | Message::ClipsDone => self.mode = Mode::Play,
            Message::TrimPlay => self.trim_play(),
            Message::EnterClips => {
                self.with_player(glide_video::player::Player::pause);
                self.mode = Mode::Clips { dragging: None };
                return self.request_strip();
            }
            Message::SelectClip(index) => self.select_clip(index),
            Message::HoverClip(index) => self.hovered_clip = index,
            Message::ExportFolder => return self.choose_export_folder(),
            Message::ExportFolderChosen(folder) => self.edit_form(|form| form.folder = folder),
            Message::DragClip(dragging) => {
                if matches!(self.mode, Mode::Clips { .. }) {
                    self.mode = Mode::Clips { dragging };
                }
            }
            Message::MoveClip(from, to) => return self.move_clip(from, to),
            Message::SplitClip => return self.split(),
            Message::RemoveClip => return self.remove_clip(),
            Message::AddClip => return self.choose_clip(),
            Message::ClipChosen(path) => {
                let Some(path) = path.filter(|path| path.is_file()) else { return Task::none() };
                return Self::probe_clip(path);
            }
            Message::ClipProbed(path, length) => return self.clip_probed(&path, length, shell),
            Message::TurnClip(clockwise) => self.turn_clip(clockwise),
            Message::FlipClip(horizontal) => self.flip_clip(horizontal),
            Message::ExportOpen => return self.export_open(),
            Message::ExportName(name) => self.edit_form(|form| form.name = name),
            Message::ExportQuality(quality) => self.edit_form(|form| form.quality = quality),
            Message::ExportCodec(codec) => self.edit_form(|form| {
                form.codec = codec;
                if codec == export::Codec::H264 {
                    form.hdr = false;
                }
            }),
            Message::ExportLossless(on) => self.edit_form(|form| form.lossless = on),
            Message::ExportHdr(on) => self.edit_form(|form| form.hdr = on && form.codec != export::Codec::H264),
            Message::ExportStart => return self.export_start(),
            Message::ExportProgress(progress) => return self.export_progress(progress, shell),
            Message::ExportCancel => self.export_cancel(),
            Message::ExportDismiss => self.exporting = None,
            Message::OpenSaved => {
                if let Some(Exporting::Done(path)) = self.exporting.take() {
                    return self.open_path(path, shell);
                }
            }
            Message::RevealSaved => {
                if let Some(Exporting::Done(path)) = &self.exporting {
                    let _ = glide_sdk::system::reveal(path, crate::APP_ID);
                }
            }
            Message::Inspector(open) => self.inspector = open,
            Message::CopyInspector => return self.copy_inspector(shell),
            Message::CopyFrame => return self.copy_frame(shell),
            Message::SaveFrame => return self.save_frame(),
            Message::FrameSaved(saved) => {
                if saved.is_some() {
                    shell.toast(self.t(Key::SavedFrame));
                }
            }
            Message::TextOnFrame => return self.text_on_frame(),
            Message::Recognised(generation, outcome) => self.recognised(generation, outcome),
            Message::OcrClose => self.ocr = None,
            Message::CopyText(text) => {
                shell.toast(self.t(Key::CopiedText));
                return iced::clipboard::write(text);
            }
            Message::SearchText(text) => Self::search_text(&text),
            Message::CopyTime => return self.copy_time(shell),
            Message::ShowInFiles => {
                if let Some(path) = self.media.as_ref().and_then(|media| media.path.as_ref()) {
                    let _ = glide_sdk::system::reveal(path, crate::APP_ID);
                }
            }
            Message::OpenWith => self.ask_other_app(),
            Message::SoundOnly => return self.reopen_sound_only(),
            Message::ToggleDetails => {
                if let Some(media) = &mut self.media {
                    media.details = !media.details;
                }
            }
            Message::CopyCommand(command) => {
                shell.toast(self.t(Key::CopiedText));
                return iced::clipboard::write(command);
            }
            Message::Retry => return self.retry(),
            Message::FromStart => self.play_from_start(),
            Message::ToLive => self.seek_live(),
            Message::Mpris(command) => return self.on_mpris(command, shell),
            Message::Cover(path, made) => self.cover_ready(&path, made),
            Message::ForgetHistory => {
                self.memory.forget();
                self.saver.save(&self.memory);
                self.recents.clear();
            }
            Message::Shortcuts => shell.dialog(crate::view::shortcuts(self)),
        }
        Task::none()
    }

    fn pointer_left(&mut self) {
        if self.media.as_ref().is_some_and(crate::app::Media::playing) && self.mode == Mode::Play {
            self.chrome.shown = false;
        }
    }

    pub(crate) fn quit(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        if let Some(Exporting::Running { handle, .. }) = &self.exporting {
            handle.cancel();
        }
        self.close_media();
        shell.exit();
        Task::none()
    }

    fn menu(&mut self, shell: &mut Shell<Message>, anchor: crate::menus::Anchor) -> Task<Message> {
        self.chrome.shown = true;
        self.chrome.moved = Instant::now();
        let (at, items) = crate::menus::build(self, anchor);
        shell.popover_at(at, items, crate::menus::POPOVER_LEAST);
        Task::none()
    }
}
