//! Agent mode, ported from laravel/installer and laravel/agent-detector. When a coding agent runs
//! `rsail new`, the CLI asks no questions, writes its progress to a log file, and prints one line
//! of JSON with the result.

use std::ffi::OsString;
use std::fs::File;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

/// A coding agent detected from the environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    /// A known coding agent from laravel/agent-detector, whose label is sent in `X-Agent`.
    Known(KnownAgent),
    /// An unrecognized `AI_AGENT` value: agent mode is enabled, without sending `X-Agent`.
    Unknown,
}

impl Agent {
    /// The `X-Agent` header value for this agent, matching laravel/installer.
    pub const fn header(self) -> Option<&'static str> {
        match self {
            Self::Known(agent) => Some(agent.header()),
            Self::Unknown => None,
        }
    }
}

/// Known coding agents from laravel/agent-detector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownAgent {
    Cursor,
    Claude,
    Cowork,
    Devin,
    Replit,
    Gemini,
    Codex,
    V0,
    AugmentCli,
    Opencode,
    Amp,
    Copilot,
    Antigravity,
    Pi,
    Junie,
    KiroCli,
    Kimi,
    Grok,
    Cline,
    Goose,
    OpenClaw,
    ZCode,
    QwenCode,
    Crush,
    Windsurf,
    Zed,
    Kiro,
    Jules,
}

impl KnownAgent {
    /// Resolve a `laravel/agent-detector` agent name or `AI_AGENT` alias.
    fn from_ai_agent(value: &str) -> Option<Self> {
        if matches!(value, "github-copilot" | "github-copilot-cli") {
            return Some(Self::Copilot);
        }
        if value.starts_with("claude-code") {
            return Some(Self::Claude);
        }
        match value {
            "cursor" => Some(Self::Cursor),
            "claude" => Some(Self::Claude),
            "cowork" => Some(Self::Cowork),
            "devin" => Some(Self::Devin),
            "replit" => Some(Self::Replit),
            "gemini" => Some(Self::Gemini),
            "codex" => Some(Self::Codex),
            "v0" => Some(Self::V0),
            "augment-cli" => Some(Self::AugmentCli),
            "opencode" => Some(Self::Opencode),
            "amp" => Some(Self::Amp),
            "copilot" => Some(Self::Copilot),
            "antigravity" => Some(Self::Antigravity),
            "pi" => Some(Self::Pi),
            "junie" => Some(Self::Junie),
            "kiro-cli" => Some(Self::KiroCli),
            "kimi" => Some(Self::Kimi),
            "grok" => Some(Self::Grok),
            "cline" => Some(Self::Cline),
            "goose" => Some(Self::Goose),
            "openclaw" => Some(Self::OpenClaw),
            "zcode" => Some(Self::ZCode),
            "qwen-code" => Some(Self::QwenCode),
            "crush" => Some(Self::Crush),
            "windsurf" => Some(Self::Windsurf),
            "zed" => Some(Self::Zed),
            "kiro" => Some(Self::Kiro),
            "jules" => Some(Self::Jules),
            _ => None,
        }
    }

    /// The `X-Agent` header value sent to `laravel.com/new-install`.
    const fn header(self) -> &'static str {
        match self {
            Self::Cursor => "Cursor",
            // Matches laravel/installer's legacy mapping for Claude Code.
            Self::Claude => "Claude Code",
            Self::Cowork => "Cowork",
            Self::Devin => "Devin",
            Self::Replit => "Replit",
            Self::Gemini => "Gemini",
            Self::Codex => "Codex",
            Self::V0 => "v0",
            Self::AugmentCli => "Augment CLI",
            Self::Opencode => "Opencode",
            Self::Amp => "Amp",
            Self::Copilot => "Copilot",
            Self::Antigravity => "Antigravity",
            Self::Pi => "Pi",
            Self::Junie => "Junie",
            Self::KiroCli => "Kiro CLI",
            Self::Kimi => "Kimi",
            Self::Grok => "Grok",
            Self::Cline => "Cline",
            Self::Goose => "Goose",
            Self::OpenClaw => "OpenClaw",
            Self::ZCode => "ZCode",
            Self::QwenCode => "Qwen Code",
            Self::Crush => "Crush",
            Self::Windsurf => "Windsurf",
            Self::Zed => "Zed Agent",
            Self::Kiro => "Kiro",
            Self::Jules => "Jules",
        }
    }
}

/// Environment variables that coding agents set, in laravel/agent-detector's order.
const AGENT_VARIABLES: [(&str, KnownAgent); 34] = [
    ("CURSOR_AGENT", KnownAgent::Cursor),
    ("GROK_PLUGIN_ROOT", KnownAgent::Grok),
    ("GROK_PLUGIN_DATA", KnownAgent::Grok),
    ("QWEN_CODE", KnownAgent::QwenCode),
    ("GEMINI_CLI", KnownAgent::Gemini),
    ("CODEX_SANDBOX", KnownAgent::Codex),
    ("CODEX_CI", KnownAgent::Codex),
    ("CODEX_THREAD_ID", KnownAgent::Codex),
    ("CODEX_SANDBOX_NETWORK_DISABLED", KnownAgent::Codex),
    ("AUGMENT_AGENT", KnownAgent::AugmentCli),
    ("OPENCODE_CLIENT", KnownAgent::Opencode),
    ("OPENCODE", KnownAgent::Opencode),
    ("AMP_CURRENT_THREAD_ID", KnownAgent::Amp),
    ("CLAUDECODE", KnownAgent::Claude),
    ("CLAUDE_CODE", KnownAgent::Claude),
    ("REPL_ID", KnownAgent::Replit),
    ("COPILOT_MODEL", KnownAgent::Copilot),
    ("COPILOT_ALLOW_ALL", KnownAgent::Copilot),
    ("COPILOT_GITHUB_TOKEN", KnownAgent::Copilot),
    ("COPILOT_CLI", KnownAgent::Copilot),
    ("ANTIGRAVITY_AGENT", KnownAgent::Antigravity),
    ("ANTIGRAVITY_CLI_ALIAS", KnownAgent::Antigravity),
    ("PI_CODING_AGENT", KnownAgent::Pi),
    ("MATTERHORN_SESSION_ID", KnownAgent::Junie),
    ("JUNIE_DATA", KnownAgent::Junie),
    ("JUNIE_SHIM_PATH", KnownAgent::Junie),
    ("KIRO_AGENT_PATH", KnownAgent::KiroCli),
    ("KIMI_PLUGIN_ROOT", KnownAgent::Kimi),
    ("CLINE_ACTIVE", KnownAgent::Cline),
    ("GOOSE_TERMINAL", KnownAgent::Goose),
    ("OPENCLAW_SHELL", KnownAgent::OpenClaw),
    ("ZCODE_ENV", KnownAgent::ZCode),
    ("CRUSH", KnownAgent::Crush),
    ("WINDSURF_CASCADE_TERMINAL", KnownAgent::Windsurf),
];

/// The coding agent running the CLI, if one is detected.
pub fn detect() -> Option<Agent> {
    detect_with(
        |name| std::env::var_os(name),
        std::io::stdout().is_terminal(),
        Path::new("/opt/.devin").exists(),
    )
}

fn detect_with(
    env: impl Fn(&str) -> Option<OsString>,
    stdout_is_terminal: bool,
    has_devin_marker: bool,
) -> Option<Agent> {
    let set = |name: &str| env(name).is_some();
    let equals = |name: &str, value: &str| env(name).is_some_and(|actual| actual == value);

    if let Some(value) = env("AI_AGENT") {
        let trimmed = value.to_string_lossy();
        let trimmed = trimmed.trim();
        if !trimmed.is_empty() {
            return Some(match KnownAgent::from_ai_agent(trimmed) {
                Some(agent) => Agent::Known(agent),
                None => Agent::Unknown,
            });
        }
    }

    for (name, mut agent) in AGENT_VARIABLES {
        if set(name) {
            if agent == KnownAgent::Claude && set("CLAUDE_CODE_IS_COWORK") {
                agent = KnownAgent::Cowork;
            }
            return Some(Agent::Known(agent));
        }
    }

    if equals("TERM_PROGRAM", "zed") && equals("PAGER", "") && equals("GIT_PAGER", "cat") {
        return Some(Agent::Known(KnownAgent::Zed));
    }
    if equals("TERM_PROGRAM", "kiro") && !stdout_is_terminal {
        return Some(Agent::Known(KnownAgent::Kiro));
    }
    if set("COPILOT_AGENT_SESSION_ID") && set("GITHUB_ACTIONS") {
        return Some(Agent::Known(KnownAgent::Copilot));
    }
    if equals("HOME", "/home/jules") && equals("USER", "swebot") {
        return Some(Agent::Known(KnownAgent::Jules));
    }
    if has_devin_marker {
        return Some(Agent::Known(KnownAgent::Devin));
    }
    None
}

/// The log an agent run writes its progress to, removed when the run succeeds.
pub struct Log {
    path: PathBuf,
}

impl Log {
    /// Open the log and send the CLI's messages to it.
    pub fn open() -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("rsail-cli-{}.log", std::process::id()));
        crate::style::log_to(File::create(&path)?);
        Ok(Self { path })
    }

    /// Print the result as one line of JSON on stdout, as laravel/installer does.
    pub fn finish(self, directory: Option<&Path>, result: &anyhow::Result<()>) {
        let mut payload = serde_json::Map::new();
        payload.insert("success".into(), result.is_ok().into());
        if let Some(directory) = directory {
            let name = directory.file_name().map(|name| name.to_string_lossy().into_owned());
            payload.insert("name".into(), name.into());
            payload.insert("directory".into(), directory.display().to_string().into());
        }
        match result {
            Ok(()) => {
                let _ = std::fs::remove_file(&self.path);
            }
            Err(error) => {
                payload.insert("error".into(), format!("{error:#}").into());
                payload.insert("log".into(), self.path.display().to_string().into());
                payload.insert("tail".into(), tail(&self.path).into());
            }
        }
        println!("{}", serde_json::Value::Object(payload));
    }
}

/// The log's last 50 lines.
fn tail(path: &Path) -> String {
    let contents = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<_> = contents.lines().collect();
    lines[lines.len().saturating_sub(50)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(vars: &[(&str, &str)], stdout_is_terminal: bool, has_devin_marker: bool) -> Option<Agent> {
        detect_with(
            |name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            },
            stdout_is_terminal,
            has_devin_marker,
        )
    }

    #[test]
    fn detects_known_and_unknown_agents_with_laravel_installer_headers() {
        assert_eq!(detect(&[], true, false), None);

        let claude = detect(&[("CLAUDECODE", "1")], true, false);
        assert_eq!(claude, Some(Agent::Known(KnownAgent::Claude)));
        assert_eq!(claude.and_then(Agent::header), Some("Claude Code"));

        let cowork = detect(&[("CLAUDECODE", "1"), ("CLAUDE_CODE_IS_COWORK", "1")], true, false);
        assert_eq!(cowork, Some(Agent::Known(KnownAgent::Cowork)));
        assert_eq!(cowork.and_then(Agent::header), Some("Cowork"));

        let ai_claude = detect(&[("AI_AGENT", "claude-code-2")], true, false);
        assert_eq!(ai_claude.and_then(Agent::header), Some("Claude Code"));

        let ai_copilot = detect(&[("AI_AGENT", "github-copilot-cli")], true, false);
        assert_eq!(ai_copilot.and_then(Agent::header), Some("Copilot"));

        let ai_custom = detect(&[("AI_AGENT", "test-agent")], true, false);
        assert_eq!(ai_custom, Some(Agent::Unknown));
        assert_eq!(ai_custom.and_then(Agent::header), None);

        let zed = detect(
            &[("TERM_PROGRAM", "zed"), ("PAGER", ""), ("GIT_PAGER", "cat")],
            true,
            false,
        );
        assert_eq!(zed.and_then(Agent::header), Some("Zed Agent"));

        let kiro = detect(&[("TERM_PROGRAM", "kiro")], false, false);
        assert_eq!(kiro.and_then(Agent::header), Some("Kiro"));
        assert_eq!(detect(&[("TERM_PROGRAM", "kiro")], true, false), None);

        let devin = detect(&[], true, true);
        assert_eq!(devin.and_then(Agent::header), Some("Devin"));
    }
}
