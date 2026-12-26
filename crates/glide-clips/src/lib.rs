pub mod app;
pub mod i18n;
pub mod icons;
pub mod keys;
pub mod memory;
pub mod menus;
pub mod ocr;
mod portal;
mod still;
pub mod thumbs;
pub mod timeline;
mod update;
pub mod view;

use std::path::PathBuf;
use std::time::Instant;

use glide_sdk::glide_theme::Appearance;
use glide_sdk::{Paint, Shell};
use iced::{Element, Subscription, Task, keyboard};

pub use app::{App, LaunchArgs};
use app::{Chrome, Message, Mode};

pub const APP_ID: &str = "glide-clips";

fn argument() -> (Option<(String, Option<PathBuf>)>, bool) {
    let launch = app::LaunchArgs::from_env();
    let pending = launch.uri.map(|uri| (uri, launch.path));
    (pending, launch.enter_trim_on_load)
}

impl App {
    fn shell_paint(&mut self, shell: &mut Shell<Message>) {
        self.paint = *shell.paint();
        self.accent = self.paint.tokens.accent;
        self.dark = Paint::new(Appearance::Dark, self.accent);
        let want = self.media.is_some().then_some((Appearance::Dark, self.accent));
        if shell.previewing() != want {
            shell.preview_look(want);
        }
    }
}

impl glide_sdk::App for App {
    type Message = Message;

    fn new(shell: &mut Shell<Message>) -> (Self, Task<Message>) {
        let memory = memory::Memory::load();
        let saver = memory::Saver::spawn(memory::path());
        let paint = *shell.paint();
        let accent = paint.tokens.accent;
        let (mpris, commands) = match glide_video::mpris::Server::start("Clips", APP_ID) {
            Ok((server, commands)) => (Some(server), Some(commands)),
            Err(err) => {
                tracing::debug!("no MPRIS: {err}");
                (None, None)
            }
        };
        let (pending, open_in_trim) = argument();
        let mut app = Self {
            paint,
            dark: Paint::new(Appearance::Dark, accent),
            lang: shell.lang(),
            window: *shell.window(),
            handles: None,
            surface: None,
            pending,
            memory,
            saver,
            recents: Vec::new(),
            media: None,
            mode: Mode::Play,
            chrome: Chrome { shown: true, moved: Instant::now(), pointer: shell.pointer() },
            remaining: true,
            address: None,
            exporting: None,
            inspector: false,
            ocr: None,
            mpris,
            generation: 0,
            track: 0,
            accent,
            tick: None,
            saved_at: Instant::now(),
            export_done_at: None,
            dock: glide_sdk::system::Dock::new(APP_ID),
            clipboard: None,
            dropping: false,
            hovered_clip: None,
            queued: Vec::new(),
            pip: false,
            on_top: false,
            aspect_sent: None,
            blur_sent: None,
            open_in_trim,
        };
        let recents = app.refresh_recents();
        let handles = glide_sdk::window::handles().map(Message::Handles);
        let remote = match commands {
            Some(commands) => Task::run(commands, Message::Mpris),
            None => Task::none(),
        };
        (app, Task::batch([recents, handles, remote]))
    }

    fn title(&self, shell: &Shell<Message>) -> String {
        match &self.media {
            Some(media) => media.title.clone(),
            None => shell.t("Clips", "Clips").to_string(),
        }
    }

    fn update(&mut self, message: Message, shell: &mut Shell<Message>) -> Task<Message> {
        let had = self.media.is_some();
        let (ticked, announce) = (matches!(message, Message::Tick), !matches!(message, Message::Volume(_)));
        self.track_pointer(shell.pointer());
        self.follow();
        let task = self.dispatch(message, shell);
        if had != self.media.is_some() {
            self.shell_paint(shell);
        }
        self.settle(ticked, announce);
        self.sync_blur();
        let mut tasks = vec![task];
        tasks.append(&mut self.queued);
        if self.media.is_none() && had {
            tasks.push(self.refresh_recents());
        }
        Task::batch(tasks)
    }

    fn view<'a>(&'a self, _shell: &'a Shell<Message>) -> Element<'a, Message> {
        view::view(self)
    }

    fn paint(&self, shell: &Shell<Message>) -> Paint {
        if self.media.is_some() { self.dark } else { *shell.paint() }
    }

    fn subscription(&self) -> Subscription<Message> {
        self.tick
            .map_or_else(Subscription::none, |(from, after)| iced::time::every(after).with(from).map(|_| Message::Tick))
    }

    fn close_requested(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        self.quit(shell)
    }

    fn look_changed(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        self.lang = shell.lang();
        self.shell_paint(shell);
        Task::none()
    }

    fn window_changed(&mut self, shell: &mut Shell<Message>) -> Task<Message> {
        self.window = *shell.window();
        self.place();
        self.sync_blur();
        Task::none()
    }

    fn key(&mut self, event: &keyboard::Event, captured: bool, shell: &mut Shell<Message>) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, physical_key, modifiers, .. } = event else { return Task::none() };
        if captured || self.address.is_some() || matches!(self.exporting, Some(app::Exporting::Form(_))) {
            if self.address.is_some() && *key == keyboard::Key::Named(keyboard::key::Named::Escape) {
                self.address = None;
            }
            if matches!(self.exporting, Some(app::Exporting::Form(_)))
                && *key == keyboard::Key::Named(keyboard::key::Named::Escape)
            {
                self.exporting = None;
            }
            return Task::none();
        }
        let context = keys::Context {
            playing: self.media.as_ref().is_some_and(app::Media::playing),
            editing: self.mode != Mode::Play,
            loaded: self.media.is_some(),
        };
        match keys::command(key, *physical_key, *modifiers, context) {
            Some(command) => self.update(Message::Command(command), shell),
            None => Task::none(),
        }
    }

    fn reopened(&mut self, args: Vec<String>, shell: &mut Shell<Message>) -> Task<Message> {
        let launch = app::LaunchArgs::parse(&args);
        self.open_in_trim = launch.enter_trim_on_load;
        let task = if let Some(path) = launch.path {
            self.open_path(path, shell)
        } else if let Some(uri) = launch.uri {
            self.open_uri(uri, None)
        } else {
            Task::none()
        };
        self.shell_paint(shell);
        task
    }
}
