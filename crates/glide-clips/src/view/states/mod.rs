mod failure;
mod inspector;
mod ocr;
#[cfg(test)]
mod tests;

use glide_sdk::theme::TextStyle;
use glide_sdk::widget::{self as ui};
use iced::widget::{Space, button, column, container, image, row};
use iced::{Alignment, Background, Border, Color, Element, Fill, Padding};

use crate::app::{App, Media, Message};
use crate::i18n::{self, Key};
use crate::icons::Icon;
use crate::view::glass_panel;
use crate::view::player::ink;

pub use failure::{codec_name, failure, package_of};
pub use inspector::{inspector, inspector_rows, primaries};
pub use ocr::ocr;

fn glass_button(label: &str, primary: bool, message: Message) -> Element<'_, Message> {
    let accent = glide_sdk::Paint::default().acc_bg();
    button(
        container(
            ui::text(label, TextStyle { size_px: 13.0, line_height_px: 16.0, weight: 500, ..TextStyle::CALL })
                .color(if primary { Color::WHITE } else { ink() }),
        )
        .center_y(30.0)
        .padding([0.0, 12.0]),
    )
    .padding(0)
    .height(30)
    .on_press(message)
    .style(move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match (primary, hover) {
            (true, _) => accent,
            (false, false) => Color { a: 0.12, ..Color::WHITE },
            (false, true) => Color { a: 0.2, ..Color::WHITE },
        };
        button::Style {
            background: Some(Background::Color(background)),
            border: Border { radius: 8.0.into(), ..Border::default() },
            ..button::Style::default()
        }
    })
    .into()
}

fn bubble_button(glyph: Icon, label: &str, message: Message) -> Element<'_, Message> {
    let content = row![
        ui::icon(glyph, 15.0, ink()),
        ui::text(label, TextStyle { size_px: 13.0, line_height_px: 16.0, weight: 500, ..TextStyle::CALL }).color(ink()),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    button(container(content).center_y(30.0).padding([0.0, 12.0]))
        .padding(0)
        .height(30)
        .on_press(message)
        .style(move |_, status| {
            let layer = if matches!(status, button::Status::Hovered | button::Status::Pressed) { 0.12 } else { 0.0 };
            button::Style {
                background: Some(Background::Color(Color { a: layer, ..Color::WHITE })),
                border: Border { radius: 8.0.into(), ..Border::default() },
                ..button::Style::default()
            }
        })
        .into()
}

fn centre<'a>(
    glyph: Icon, tint: Color, title: String, body: String, actions: Vec<Element<'a, Message>>,
    extra: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut content = column![
        ui::icon(glyph, 36.0, tint),
        ui::text(title, TextStyle::T3).color(ink()),
        container(
            ui::text(body, TextStyle::CALL)
                .color(Color { a: 0.72, ..ink() })
                .wrapping(ui::Wrapping::WordOrGlyph)
                .align_x(Alignment::Center)
        )
        .max_width(460),
    ]
    .spacing(8)
    .align_x(Alignment::Center);
    if !actions.is_empty() {
        content = content.push(Space::new().height(4)).push(row(actions).spacing(8));
    }
    if let Some(extra) = extra {
        content = content.push(extra);
    }
    container(content).center(Fill).padding(28).into()
}

#[must_use]
pub fn audio<'a>(app: &'a App, media: &'a Media) -> Element<'a, Message> {
    let info = media.info.as_ref();
    let title = info.and_then(|info| info.title.clone()).unwrap_or_else(|| media.title.clone());
    let artist = info
        .and_then(|info| info.artist.clone().or_else(|| info.album.clone()))
        .unwrap_or_else(|| app.t(Key::Podcast).to_string());
    let format = info
        .and_then(|info| info.audio.first())
        .map(|audio| {
            let mut parts = vec![audio.codec.clone()];
            if audio.rate > 0 {
                parts.push(format!(
                    "{} {}",
                    i18n::decimal(app.lang, f64::from(audio.rate) / 1000.0, 1),
                    app.lang.pick("кГц", "kHz")
                ));
            }
            if audio.bitrate > 0 {
                parts.push(format!("{} {}", audio.bitrate / 1000, app.lang.pick("кбіт/с", "kbit/s")));
            }
            parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
        })
        .unwrap_or_default();
    let cover: Element<'a, Message> = match &media.cover {
        Some(handle) => {
            image(handle.clone()).width(160).height(160).content_fit(iced::ContentFit::Cover).border_radius(8.0).into()
        }
        None => container(ui::icon(Icon::Pitch, 44.0, Color { a: 0.7, ..ink() }))
            .center(160.0)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgb8(0x2f, 0x2e, 0x34))),
                border: Border { radius: 8.0.into(), ..Border::default() },
                ..container::Style::default()
            })
            .into(),
    };
    let text = column![
        ui::text(title, TextStyle::T2).color(ink()).wrapping(ui::Wrapping::WordOrGlyph),
        ui::text(artist, TextStyle::CALL).color(Color { a: 0.72, ..ink() }),
        ui::text(format, TextStyle::CAP).color(Color { a: 0.55, ..ink() }),
    ]
    .spacing(4);
    let wave = waveform(media);
    let content = column![row![cover, text].spacing(24).align_y(Alignment::Center), wave].spacing(28).max_width(720);
    container(content)
        .center(Fill)
        .padding(Padding::from([0.0, 48.0]).bottom(140.0))
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgb8(0x18, 0x17, 0x1b))),
            ..container::Style::default()
        })
        .into()
}

pub const WAVE_BARS: usize = 96;

fn waveform(media: &Media) -> Element<'_, Message> {
    let bars = WAVE_BARS;
    let played = (media.fraction() * bars as f32) as usize;
    let seed = media.title.bytes().fold(7u32, |hash, byte| hash.wrapping_mul(31).wrapping_add(u32::from(byte)));
    let line = (0..bars).fold(row![].spacing(2).align_y(Alignment::Center), |line, index| {
        let x = index as f32;
        let wobble = ((x * 0.7 + seed as f32 * 0.01).sin() * 18.0
            + (x * 0.23).sin() * 14.0
            + (x * 1.9 + seed as f32).cos() * 6.0)
            .abs();
        let height = (6.0 + wobble).min(44.0);
        let colour = if index < played { ink() } else { Color { a: 0.28, ..Color::WHITE } };
        line.push(container(Space::new().width(3).height(height)).style(move |_| container::Style {
            background: Some(Background::Color(colour)),
            border: Border { radius: 2.0.into(), ..Border::default() },
            ..container::Style::default()
        }))
    });
    container(line).height(44).center_y(44).into()
}

#[must_use]
pub fn buffering<'a>(app: &'a App, media: &'a Media) -> Option<Element<'a, Message>> {
    let percent = media.buffering?;
    if media.failure.is_some() {
        return None;
    }
    let mut content = column![
        ui::spinner(&app.dark, true),
        ui::text(app.t(Key::Buffering).replace("{n}", &percent.to_string()), TextStyle::CALL).color(ink()),
    ]
    .spacing(10)
    .align_x(Alignment::Center);
    if media.live {
        content = content.push(glass_button(app.t(Key::ToLive), false, Message::ToLive));
    }
    Some(container(glass_panel(content, Padding::from([14.0, 18.0]))).center(Fill).into())
}
