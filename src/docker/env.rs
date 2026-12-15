//! Reading and updating `.env` and `.env.example`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::services::{Category, DEFAULTS, POSTBOX, find};

/// The comment above settings appended to an env file.
const APPENDED: &str = "# Added by rsail-cli";

pub struct EnvFile {
    /// The file's name relative to the application, such as `.env`.
    pub name: &'static str,
    path: PathBuf,
    lines: Vec<String>,
}

pub struct Change {
    pub key: &'static str,
    /// `None` when the key isn't in the file at all.
    pub old: Option<String>,
    pub new: &'static str,
}

impl EnvFile {
    pub fn load(root: &Path, name: &'static str) -> Option<Self> {
        let path = root.join(name);
        let text = fs::read_to_string(&path).ok()?;
        Some(Self {
            name,
            path,
            lines: text.lines().map(str::to_owned).collect(),
        })
    }

    /// The value of an uncommented `KEY=value` line, without quotes.
    pub fn get(&self, key: &str) -> Option<String> {
        self.lines.iter().find_map(|l| {
            let rest = l.trim_start().strip_prefix(key)?.strip_prefix('=')?;
            Some(rest.trim().trim_matches('"').trim_matches('\'').to_owned())
        })
    }

    fn has(&self, key: &str) -> bool {
        self.get(key).is_some_and(|v| !v.is_empty())
    }

    pub fn changes(&self, pairs: &[(&'static str, &'static str)]) -> Vec<Change> {
        pairs
            .iter()
            .filter(|(key, value)| self.get(key).as_deref() != Some(value))
            .map(|&(key, new)| Change {
                key,
                old: self.get(key),
                new,
            })
            .collect()
    }

    /// Sets each key, replacing an existing (or commented-out) line, else appending it.
    pub fn apply(&mut self, pairs: &[(&str, &str)]) -> Result<()> {
        let mut appended = Vec::new();
        for (key, value) in pairs {
            let new_line = format!("{key}={value}");
            let matches = |l: &str| {
                let l = l.trim_start().trim_start_matches('#').trim_start();
                l.strip_prefix(key).is_some_and(|rest| rest.starts_with('='))
            };
            let live = self
                .lines
                .iter()
                .position(|l| !l.trim_start().starts_with('#') && matches(l));
            let commented = self.lines.iter().position(|l| matches(l));
            match live.or(commented) {
                Some(i) => self.lines[i] = new_line,
                None => appended.push(new_line),
            }
        }
        if !appended.is_empty() {
            if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                self.lines.push(String::new());
            }
            self.lines.push(APPENDED.to_owned());
            self.lines.extend(appended);
        }
        fs::write(&self.path, self.lines.join("\n") + "\n").with_context(|| format!("couldn't write `{}`", self.name))
    }

    /// Guesses which services the app already expects from its settings.
    pub fn detect(&self) -> Vec<&'static str> {
        let mut found = Vec::new();

        let scheme = self
            .get("DATABASE_URL")
            .and_then(|u| u.split(':').next().map(str::to_owned));
        match scheme.or_else(|| self.get("DB_CONNECTION")).as_deref() {
            Some("postgres" | "postgresql" | "pgsql") => found.push("postgres"),
            Some("mysql") => found.push("mysql"),
            Some("mariadb") => found.push("mariadb"),
            _ => {}
        }

        let uses_redis = ["CACHE_STORE", "QUEUE_CONNECTION", "SESSION_DRIVER"]
            .iter()
            .any(|k| self.get(k).as_deref() == Some("redis"));
        if uses_redis || self.has("REDIS_URL") {
            found.push("redis");
        }

        if self.get("FILESYSTEM_DISK").as_deref() == Some("s3") || self.has("AWS_BUCKET") {
            let minio = self.get("AWS_ACCESS_KEY_ID").as_deref() == Some("minio");
            found.push(if minio { "minio" } else { "rustfs" });
        }

        match self.get("SEARCH_ENGINE").as_deref() {
            Some("meilisearch") => found.push("meilisearch"),
            Some("typesense") => found.push("typesense"),
            _ => {}
        }

        if self.has("MAIL_HOST") {
            found.push("mailpit");
        }
        if self
            .get("RESEND_BASE_URL")
            .is_some_and(|u| u.contains("127.0.0.1") || u.contains("localhost"))
        {
            found.push(POSTBOX);
        }
        if self
            .get("OTEL_EXPORTER_OTLP_ENDPOINT")
            .is_some_and(|u| u.contains("127.0.0.1") || u.contains("localhost"))
        {
            found.push("jaeger");
        }
        found
    }
}

/// Picker defaults: what the .env points at, falling back to the defaults per category.
pub fn suggested(detected: &[&'static str]) -> Vec<&'static str> {
    let category = |id: &str| find(id).map(|s| s.category);
    let covered: Vec<Category> = detected.iter().filter_map(|id| category(id)).collect();
    let mut out = detected.to_vec();
    out.extend(
        DEFAULTS
            .iter()
            .filter(|id| category(id).is_some_and(|c| !covered.contains(&c))),
    );
    out
}
