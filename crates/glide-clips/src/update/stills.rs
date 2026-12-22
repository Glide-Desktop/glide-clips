use std::path::PathBuf;

use glide_sdk::Shell;
use glide_video::export;
use iced::Task;

use super::user_dir;
use crate::app::{App, Message, Ocr, later};
use crate::i18n::Key;
use crate::ocr;

impl App {
    pub(super) fn copy_inspector(&self, shell: &mut Shell<Message>) -> Task<Message> {
        let text = crate::view::states::inspector_rows(self)
            .into_iter()
            .map(|(key, value)| format!("{key}: {value}"))
            .collect::<Vec<_>>()
            .join("\n");
        shell.toast(self.t(Key::CopiedInfo));
        iced::clipboard::write(text)
    }

    pub(super) fn recognised(&mut self, generation: u64, outcome: ocr::Outcome) {
        if self.ocr.as_ref().is_some_and(|(asked, _)| *asked == generation) {
            let state = match outcome {
                crate::ocr::Outcome::Lines(lines) => Ocr::Lines(lines),
                crate::ocr::Outcome::Missing => Ocr::Missing,
                crate::ocr::Outcome::Failed => Ocr::Failed,
            };
            self.ocr = Some((generation, state));
        }
    }

    pub(super) fn search_text(text: &str) {
        let query: String =
            text.chars().map(|character| if character.is_whitespace() { '+' } else { character }).collect();
        let _ = glide_sdk::system::open(&format!("https://duckduckgo.com/?q={query}"), crate::APP_ID);
    }

    pub(super) fn copy_time(&self, shell: &mut Shell<Message>) -> Task<Message> {
        let Some(media) = &self.media else { return Task::none() };
        let text = glide_sdk::widget::player::clock(media.at(), true);
        shell.toast(self.t(Key::CopiedTime));
        iced::clipboard::write(text)
    }

    pub(super) fn ask_other_app(&self) {
        if let Some(uri) = self.media.as_ref().map(|media| media.uri.clone()) {
            let _ = std::thread::Builder::new().name("glide-clips-open-with".into()).spawn(move || {
                if let Err(err) = crate::portal::open_with(&uri) {
                    tracing::debug!("could not ask for another app: {err}");
                }
            });
        }
    }

    fn current_frame(&self) -> Option<image::RgbaImage> {
        let sample = self.media.as_ref()?.player.as_ref()?.frame()?;
        crate::still::rgba(&sample)
    }

    pub(super) fn copy_frame(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        let Some(frame) = self.current_frame() else { return Task::none() };
        let mut png = Vec::new();
        if image::DynamicImage::ImageRgba8(frame)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .is_err()
        {
            return Task::none();
        }
        if let Some(Some(handles)) = self.handles {
            self.clipboard.get_or_insert_with(|| glide_video::clipboard::Clipboard::new(handles)).offer_png(png);
            shell.toast(self.t(Key::CopiedFrame));
        }
        Task::none()
    }

    pub(super) fn save_frame(&mut self) -> Task<Message> {
        let Some(frame) = self.current_frame() else { return Task::none() };
        let Some(media) = &self.media else { return Task::none() };
        let folder = user_dir("XDG_PICTURES_DIR", "Pictures").unwrap_or_else(|| PathBuf::from("/tmp"));
        let stem = media.stem();
        let time = glide_sdk::widget::player::clock(media.at(), true).replace(':', "-");
        let name = format!("{stem} {time}");
        later(
            move || {
                let _ = std::fs::create_dir_all(&folder);
                let path = export::unique(&folder, &name, "png");
                frame.save_with_format(&path, image::ImageFormat::Png).ok().map(|()| path)
            },
            Message::FrameSaved,
        )
    }

    pub(super) fn text_on_frame(&mut self) -> Task<Message> {
        let Some(frame) = self.current_frame() else { return Task::none() };
        self.set_playing(false);
        self.generation += 1;
        let asked = self.generation;
        self.ocr = Some((asked, Ocr::Busy));
        let (width, height) = frame.dimensions();
        later(
            move || {
                let path = std::env::temp_dir().join(format!("glide-clips-frame-{}.png", std::process::id()));
                if frame.save_with_format(&path, image::ImageFormat::Png).is_err() {
                    return crate::ocr::Outcome::Failed;
                }
                let outcome = crate::ocr::recognise(&path, width, height);
                let _ = std::fs::remove_file(&path);
                outcome
            },
            move |outcome| Message::Recognised(asked, outcome),
        )
    }
}
