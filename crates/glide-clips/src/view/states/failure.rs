use glide_sdk::theme::TextStyle;
use glide_sdk::widget::{self as ui, player::clock};
use glide_video::media::{Failure, TrackKind};
use iced::widget::{container, row};
use iced::{Alignment, Background, Border, Color, Element, Fill};

use super::{centre, glass_button};
use crate::app::{App, Media, Message};
use crate::i18n::Key;
use crate::icons::Icon;
use crate::view::player::ink;

#[must_use]
pub fn failure<'a>(app: &'a App, media: &'a Media) -> Option<Element<'a, Message>> {
    let failure = media.failure.as_ref()?;
    let warn = Color::from_rgb8(0xe5, 0xb3, 0x55);
    let danger = Color::from_rgb8(0xf0, 0x79, 0x6f);
    Some(match failure {
        Failure::Missing { what, detail } => {
            let package = detail.as_deref().and_then(package_of);
            let codec = codec_name(what);
            let title = match &codec {
                Some(codec) => app.t(Key::MissingTitle).replace("{what}", codec),
                None => app.t(Key::MissingSome).to_string(),
            };
            let command = package.map(|package| format!("sudo pacman -S {package}"));
            let details = (media.details && command.is_some()).then(|| {
                let command = command.clone().unwrap_or_default();
                let line = row![
                    ui::text(command.clone(), TextStyle { size_px: 11.5, line_height_px: 16.0, ..TextStyle::NUM })
                        .color(Color { a: 0.86, ..ink() })
                        .width(Fill),
                    glass_button(app.t(Key::CopyCommand), false, Message::CopyCommand(command)),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                container(line)
                    .padding([8.0, 10.0])
                    .width(420)
                    .style(|_| container::Style {
                        background: Some(Background::Color(Color { a: 0.08, ..Color::WHITE })),
                        border: Border { radius: 8.0.into(), ..Border::default() },
                        ..container::Style::default()
                    })
                    .into()
            });
            let mut actions = Vec::new();
            if media.tracks.of(TrackKind::Audio).next().is_some()
                || media.info.as_ref().is_some_and(|info| !info.audio.is_empty())
            {
                actions.push(glass_button(app.t(Key::SoundOnly), false, Message::SoundOnly));
            }
            if command.is_some() {
                actions.push(glass_button(app.t(Key::Details), true, Message::ToggleDetails));
            }
            centre(Icon::NoVideo, warn, title, app.t(Key::MissingBody).to_string(), actions, details)
        }
        Failure::NotFound => {
            centre(Icon::Warn, danger, app.t(Key::NotFoundTitle).into(), app.t(Key::NotFoundBody).into(), vec![], None)
        }
        Failure::Network(_) => centre(
            Icon::Warn,
            danger,
            app.t(Key::NetworkTitle).into(),
            app.t(Key::NetworkBody).into(),
            vec![glass_button(app.t(Key::TryAgain), true, Message::Retry)],
            None,
        ),
        Failure::Broken(_) if media.reached > std::time::Duration::from_secs(2) => {
            let body = app.t(Key::BrokenBody).replace("{time}", &clock(media.reached, true));
            let mut actions = Vec::new();
            if media.path.is_some() {
                actions.push(glass_button(app.t(Key::ShowInFiles), false, Message::ShowInFiles));
            }
            actions.push(glass_button(app.t(Key::FromStart), true, Message::FromStart));
            centre(Icon::Warn, danger, app.t(Key::BrokenTitle).into(), body, actions, None)
        }
        Failure::Broken(_) => {
            centre(Icon::Warn, danger, app.t(Key::BrokenStart).into(), app.t(Key::BrokenStartBody).into(), vec![], None)
        }
        Failure::Other(reason) => centre(
            Icon::Warn,
            danger,
            app.t(Key::OtherTitle).into(),
            reason.clone(),
            vec![glass_button(app.t(Key::TryAgain), true, Message::Retry)],
            None,
        ),
    })
}

#[must_use]
pub fn codec_name(what: &str) -> Option<String> {
    let lower = what.to_lowercase();
    let known = [
        ("h.265", "HEVC"),
        ("hevc", "HEVC"),
        ("h.264", "H.264"),
        ("av1", "AV1"),
        ("vp9", "VP9"),
        ("vp8", "VP8"),
        ("mpeg-2", "MPEG-2"),
        ("prores", "ProRes"),
        ("dts", "DTS"),
        ("ac-3", "AC-3"),
        ("aac", "AAC"),
        ("wmv", "WMV"),
        ("windows media", "WMV"),
    ];
    known.iter().find(|(key, _)| lower.contains(key)).map(|(_, name)| (*name).to_string())
}

#[must_use]
pub fn package_of(detail: &str) -> Option<&'static str> {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("h265")
        || lower.contains("x-h265")
        || lower.contains("h264")
        || lower.contains("x-h264")
        || lower.contains("libav")
        || lower.contains("x-wmv")
        || lower.contains("prores")
    {
        Some("gst-libav")
    } else if lower.contains("x-ac3") || lower.contains("x-dts") || lower.contains("mpeg2") || lower.contains("dvd") {
        Some("gst-plugins-ugly")
    } else if lower.contains("decoder") || lower.contains("demux") {
        Some("gst-plugins-bad")
    } else {
        None
    }
}
