use glide_sdk::theme::TextStyle;
use glide_sdk::widget::{self as ui, player::fit};
use iced::widget::{Space, container, mouse_area, row, stack};
use iced::{Alignment, Background, Border, Color, Element, Fill, Padding, Size};

use super::{bubble_button, glass_button};
use crate::app::{App, Media, Message, Ocr};
use crate::i18n::{self, Key};
use crate::icons::Icon;
use crate::view::glass_panel;
use crate::view::player::ink;

#[must_use]
pub fn ocr<'a>(app: &'a App, media: &'a Media, state: &'a Ocr) -> Element<'a, Message> {
    let size = app.window.size;
    let video = media.video_size().map_or(size, |(width, height)| Size::new(width as f32, height as f32));
    let frame = fit(size, video);
    let mut layers: Vec<Element<'a, Message>> = vec![
        mouse_area(container(Space::new().width(Fill).height(Fill)).style(|_| container::Style {
            background: Some(Background::Color(Color { a: 0.12, ..Color::BLACK })),
            ..container::Style::default()
        }))
        .on_press(Message::OcrClose)
        .into(),
    ];
    let footer = match state {
        Ocr::Busy => {
            row![ui::spinner(&app.dark, false), ui::text(app.t(Key::Recognising), TextStyle::CAP).color(ink())]
                .spacing(8)
                .align_y(Alignment::Center)
        }
        Ocr::Missing => row![ui::text(app.t(Key::NoTesseract), TextStyle::CAP).color(ink())],
        Ocr::Failed => row![ui::text(app.t(Key::NothingRecognised), TextStyle::CAP).color(ink())],
        Ocr::Lines(lines) if lines.is_empty() => {
            row![ui::text(app.t(Key::NothingRecognised), TextStyle::CAP).color(ink())]
        }
        Ocr::Lines(lines) => {
            row![
                ui::text(
                    app.t(Key::Recognised).replace("{lines}", &i18n::lines(app.lang, lines.len())),
                    TextStyle::CAP
                )
                .color(ink())
            ]
        }
    };
    if let Ocr::Lines(lines) = state {
        let all = lines.iter().map(|line| line.text.clone()).collect::<Vec<_>>().join("\n");
        for line in lines {
            let (x, y) = (frame.x + line.x * frame.width, frame.y + line.y * frame.height);
            let (width, height) = ((line.width * frame.width).max(4.0), (line.height * frame.height).max(4.0));
            let accent = Color::from_rgb8(91, 155, 236);
            let mark =
                mouse_area(container(Space::new().width(width).height(height)).style(move |_| container::Style {
                    background: Some(Background::Color(Color { a: 0.28, ..accent })),
                    border: Border { radius: 3.0.into(), color: accent, width: 1.5 },
                    ..container::Style::default()
                }))
                .on_press(Message::CopyText(line.text.clone()))
                .interaction(iced::mouse::Interaction::Pointer);
            layers.push(container(mark).padding(Padding::from([0.0, 0.0]).left(x).top(y)).into());
        }
        if let Some(first) = lines.first() {
            let (x, y) = (frame.x + first.x * frame.width, (frame.y + first.y * frame.height - 40.0).max(8.0));
            let bubble = glass_panel(
                row![
                    bubble_button(Icon::Copy, app.t(Key::Copy), Message::CopyText(all.clone())),
                    bubble_button(Icon::Search, app.t(Key::SearchWeb), Message::SearchText(all)),
                ]
                .spacing(2),
                Padding::from(3.0),
            );
            layers.push(container(bubble).padding(Padding::from([0.0, 0.0]).left(x).top(y)).into());
        }
    }
    let bar = glass_panel(
        row![footer, Space::new().width(Fill), glass_button(app.t(Key::Done), false, Message::OcrClose)]
            .align_y(Alignment::Center),
        Padding::from([6.0, 10.0]),
    );
    layers.push(container(bar).width(Fill).height(Fill).align_y(Alignment::End).padding(24).into());
    stack(layers).width(Fill).height(Fill).into()
}
