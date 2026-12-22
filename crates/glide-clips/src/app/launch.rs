use std::path::PathBuf;

use super::uri_of;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchArgs {
    pub uri: Option<String>,
    pub path: Option<PathBuf>,
    pub trim: bool,
    pub enter_trim_on_load: bool,
}

impl LaunchArgs {
    pub fn parse<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut enter_trim_on_load = false;
        let mut target = None;
        let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
        for (i, item) in items.iter().enumerate() {
            if i == 0 && (item == "glide-clips" || item.ends_with("/glide-clips")) {
                continue;
            }
            if item == "--trim" || item == "-t" || item == "--preview" {
                enter_trim_on_load = true;
                continue;
            }
            if let Some(rest) = item.strip_prefix("--trim=") {
                enter_trim_on_load = true;
                if target.is_none() && !rest.is_empty() {
                    target = Some(rest.to_string());
                }
                continue;
            }
            if let Some(rest) = item.strip_prefix("--trim ") {
                enter_trim_on_load = true;
                if target.is_none() && !rest.trim().is_empty() {
                    target = Some(rest.trim().to_string());
                }
                continue;
            }
            if let Some(rest) = item.strip_prefix("-t ") {
                enter_trim_on_load = true;
                if target.is_none() && !rest.trim().is_empty() {
                    target = Some(rest.trim().to_string());
                }
                continue;
            }
            if item.starts_with("--") {
                continue;
            }
            if target.is_none() {
                target = Some(item.clone());
            }
        }
        let Some(mut raw) = target else {
            return Self { uri: None, path: None, trim: enter_trim_on_load, enter_trim_on_load };
        };
        if let Some(stripped) = raw.strip_suffix("#trim") {
            enter_trim_on_load = true;
            raw = stripped.to_string();
        }
        if let Some(path) = glide_sdk::chooser::uri_path(&raw) {
            return Self { uri: Some(uri_of(&path)), path: Some(path), trim: enter_trim_on_load, enter_trim_on_load };
        }
        if raw.contains("://") {
            return Self { uri: Some(raw), path: None, trim: enter_trim_on_load, enter_trim_on_load };
        }
        let path = std::fs::canonicalize(&raw).unwrap_or_else(|_| PathBuf::from(&raw));
        Self { uri: Some(uri_of(&path)), path: Some(path), trim: enter_trim_on_load, enter_trim_on_load }
    }

    #[must_use]
    pub fn from_env() -> Self {
        Self::parse(std::env::args())
    }

    #[must_use]
    pub fn trim(&self) -> bool {
        self.trim
    }
}
