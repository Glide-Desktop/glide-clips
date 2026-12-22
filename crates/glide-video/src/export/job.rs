use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Turn {
    #[default]
    None,
    Right,
    Half,
    Left,
}

impl Turn {
    #[must_use]
    pub fn clockwise(self) -> Self {
        match self {
            Self::None => Self::Right,
            Self::Right => Self::Half,
            Self::Half => Self::Left,
            Self::Left => Self::None,
        }
    }

    #[must_use]
    pub fn counter(self) -> Self {
        match self {
            Self::None => Self::Left,
            Self::Left => Self::Half,
            Self::Half => Self::Right,
            Self::Right => Self::None,
        }
    }

    #[must_use]
    pub fn degrees(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Right => 90,
            Self::Half => 180,
            Self::Left => 270,
        }
    }

    #[must_use]
    pub fn sideways(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Transform {
    pub turn: Turn,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Transform {
    #[must_use]
    pub fn is_identity(self) -> bool {
        self == Self::default()
    }

    #[must_use]
    pub fn method(self) -> &'static str {
        let (turn, mirrored) = match (self.flip_h, self.flip_v) {
            (false, false) => (self.turn, false),
            (true, true) => (self.turn.clockwise().clockwise(), false),
            (true, false) => (self.turn, true),
            (false, true) => (self.turn.clockwise().clockwise(), true),
        };
        match (turn, mirrored) {
            (Turn::None, false) => "none",
            (Turn::Right, false) => "clockwise",
            (Turn::Half, false) => "rotate-180",
            (Turn::Left, false) => "counterclockwise",
            (Turn::None, true) => "horizontal-flip",
            (Turn::Right, true) => "upper-left-diagonal",
            (Turn::Half, true) => "vertical-flip",
            (Turn::Left, true) => "upper-right-diagonal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub uri: String,
    pub start: Duration,
    pub end: Duration,
    pub transform: Transform,
}

impl Segment {
    #[must_use]
    pub fn length(&self) -> Duration {
        self.end.saturating_sub(self.start)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Quality {
    P2160,
    P1080,
    P720,
    AudioOnly,
}

impl Quality {
    #[must_use]
    pub fn height(self) -> Option<u32> {
        match self {
            Self::P2160 => Some(2160),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::AudioOnly => None,
        }
    }

    #[must_use]
    pub fn video_bitrate(self, codec: Codec) -> u32 {
        let base = match self {
            Self::P2160 => 25_000,
            Self::P1080 => 10_000,
            Self::P720 => 5_000,
            Self::AudioOnly => 0,
        };
        match codec {
            Codec::H264 => base,
            Codec::Hevc => base * 6 / 10,
            Codec::Av1 => base / 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

pub const AUDIO_KBPS: u32 = 192;

#[must_use]
pub fn estimate(length: Duration, quality: Quality, codec: Codec) -> u64 {
    let kbps = u64::from(quality.video_bitrate(codec) + AUDIO_KBPS);
    (length.as_secs_f64() * kbps as f64 * 1000.0 / 8.0) as u64
}

#[derive(Debug, Clone)]
pub struct Job {
    pub segments: Vec<Segment>,
    pub output: PathBuf,
    pub quality: Quality,
    pub codec: Codec,
    pub lossless: bool,
    pub source_height: u32,
    pub source_width: u32,
}

#[must_use]
pub fn container_of(uri: &str) -> &'static str {
    let extension = Path::new(uri).extension().map(|extension| extension.to_string_lossy().to_ascii_lowercase());
    if matches!(extension.as_deref(), Some("mkv" | "webm" | "mka")) { "mkv" } else { "mp4" }
}

#[must_use]
pub fn lossless_possible(segments: &[Segment]) -> bool {
    let Some(first) = segments.first() else { return false };
    segments.iter().all(|segment| segment.uri == first.uri && segment.length() > Duration::ZERO)
        && segments.iter().all(|segment| {
            segment.transform.is_identity()
                || (container_of(&segment.uri) == "mp4"
                    && !segment.transform.flip_h
                    && !segment.transform.flip_v
                    && segments.iter().all(|other| other.transform == segment.transform))
        })
}

#[must_use]
pub fn extension(job: &Job) -> &'static str {
    if job.quality == Quality::AudioOnly {
        "m4a"
    } else if job.lossless {
        job.segments.first().map_or("mp4", |first| container_of(&first.uri))
    } else {
        "mp4"
    }
}

#[must_use]
pub fn target_size(width: u32, height: u32, quality: Quality, sideways: bool) -> Option<(u32, u32)> {
    let limit = quality.height()?;
    let (width, height) = if sideways { (height, width) } else { (width, height) };
    if width == 0 || height == 0 {
        return None;
    }
    let short = width.min(height);
    let scale = (f64::from(limit) / f64::from(short)).min(1.0);
    let even = |value: f64| ((value / 2.0).round() as u32 * 2).max(2);
    Some((even(f64::from(width) * scale), even(f64::from(height) * scale)))
}

#[must_use]
pub fn unique(folder: &Path, stem: &str, extension: &str) -> PathBuf {
    let first = folder.join(format!("{stem}.{extension}"));
    if !first.exists() {
        return first;
    }
    (2..10_000)
        .map(|index| folder.join(format!("{stem} {index}.{extension}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}
