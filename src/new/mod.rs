//! `rsail new`: ask which language to use, then hand off to that language's installer.

mod php;
mod star;
mod starter;

use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Result, bail};
use clap::Parser;

use crate::agent::Agent;
use crate::style::{self, Colors, Tone};
use crate::{docker, prompt, update};

pub use starter::Stack;

/// Where `rsail new` reports an application creation. Empty: this fork doesn't report to laravel.com,
/// which counts installs of the official CLI; set `LARAVEL_CLI_NEW_INSTALL_URL` to report elsewhere.
const NEW_INSTALL_URL: &str = "";

/// Create a Laravel application.
#[derive(Parser)]
#[command(name = "rsail new")]
pub struct Options {
    /// The application's directory name
    name: Option<String>,
    /// Use Laravel for PHP without asking
    #[arg(long, conflicts_with_all = ["rust", "go"])]
    php: bool,
    /// Use Laravel for Rust without asking
    #[arg(long, conflicts_with = "go")]
    rust: bool,
    /// Use Laravel for Go without asking
    #[arg(long)]
    go: bool,
    /// Set up Docker services in a Rust application: the suggested ones, or a comma-separated list
    /// (--docker=postgres,redis,rustfs)
    #[arg(long, value_name = "SERVICES", num_args = 0.., value_delimiter = ',', require_equals = true)]
    docker: Option<Vec<String>>,
    /// Don't offer to set up Docker services
    #[arg(long, conflicts_with = "docker")]
    no_docker: bool,
    #[command(flatten)]
    php_options: php::PhpOptions,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    Rust,
    Go,
    Php,
}

impl Language {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Php => "php",
            Self::Rust => "rust",
            Self::Go => "go",
        }
    }
}

/// Create the application. `directory` holds the application's directory once it's known, for
/// agent mode's result.
pub fn run(
    mut options: Options,
    interactive: bool,
    agent: Option<Agent>,
    directory: &mut Option<PathBuf>,
) -> Result<()> {
    if agent.is_none() {
        style::intro("New Laravel Application", interactive);
        update::check(interactive)?;
    }

    let language = language(&options, interactive)?;
    let name = match options.name.take() {
        Some(name) => name,
        None if interactive => prompt::text("What is the name of your project?", "E.g. example-app", {
            let force = options.php_options.force;
            move |name: &String| match language {
                Language::Php => php::invalid_name(
                    name,
                    &php::PhpOptions {
                        force,
                        ..Default::default()
                    },
                )
                .map_or(Ok(()), Err),
                _ => starter::invalid_name(name).map_or(Ok(()), Err),
            }
        })?,
        None => bail!("missing required argument `<NAME>`"),
    };

    match language {
        Language::Rust | Language::Go => {
            let stack = if language == Language::Rust {
                Stack::Rust
            } else {
                Stack::Go
            };
            *directory = Some(std::env::current_dir()?.join(&name));
            if let Some(problem) = starter::invalid_name(&name) {
                bail!(problem);
            }
            // Check `--docker`'s services before creating anything...
            let docker = match (&options.docker, options.no_docker) {
                (Some(services), _) => Some(docker::Plan::Services(docker::validate(services)?)),
                (None, false) if interactive && stack == Stack::Rust => Some(docker::Plan::Ask),
                _ => None,
            };
            ping_new_install(language, agent);
            let destination = starter::create(&name, stack, interactive)?;
            let mut steps = vec![format!("cd {name}")];
            if let Some(plan) = docker {
                let commands = docker::offer(&destination, plan, interactive)?;
                steps.extend(commands.into_iter().map(str::to_owned));
            }
            if interactive {
                star::offer(stack.github_repository())?;
            }
            let docs = match stack {
                Stack::Rust => "https://laravel.com/rust/docs",
                Stack::Go => "https://laravel.com/go/docs",
            };
            steps.extend(["rsail migrate".to_owned(), "rsail dev".to_owned()]);
            ready(&steps, "Check out the documentation:", docs);
        }
        Language::Php => {
            if !options.php_options.force && php::installation_directory(&name)?.exists() {
                bail!("Application already exists!");
            }
            php::ask(&mut options.php_options, interactive)?;
            *directory = Some(php::installation_directory(&name)?);
            ping_new_install(language, agent);
            let steps = php::create(&name, &options.php_options, interactive)?;
            if interactive && let Some(repository) = options.php_options.github_repository() {
                star::offer(&repository)?;
            }
            ready(&steps, "Check out our documentation:", "https://laravel.com/php/docs");
        }
    }
    Ok(())
}

/// Ping `NEW_INSTALL_URL` (or `LARAVEL_CLI_NEW_INSTALL_URL`) with the chosen language and any detected coding agent,
/// ignoring errors so offline or failing requests never interrupt installation.
fn ping_new_install(language: Language, agent: Option<Agent>) {
    let url = std::env::var("LARAVEL_CLI_NEW_INSTALL_URL").unwrap_or_else(|_| NEW_INSTALL_URL.to_owned());
    if url.is_empty() {
        return;
    }
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut command = Command::new("curl");
    command
        .args(["-s", "--max-time", "3", "-o", null])
        .args(["-H", "User-Agent: rsail-cli"])
        .args(["-H", &format!("X-Language: {}", language.as_str())]);
    if let Some(name) = agent.and_then(Agent::header) {
        command.args(["-H", &format!("X-Agent: {name}")]);
    }
    let _ = command
        .arg(&url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The language from `--rust`, `--go`, `--php`, or a PHP-only option, or the one the developer picks.
fn language(options: &Options, interactive: bool) -> Result<Language> {
    let php_option = options.php_options.first_given();
    // `--docker` is Rust-only, so it picks Rust the way a PHP-only option picks PHP.
    if options.docker.is_some() {
        if options.go || options.php || php_option.is_some() {
            bail!("the `--docker` option only applies to Rust applications");
        }
        return Ok(Language::Rust);
    }
    match (options.rust, options.go, options.php, php_option) {
        (true, _, _, Some(option)) | (_, true, _, Some(option)) => {
            bail!("the `{option}` option only applies to PHP applications")
        }
        (true, _, _, None) => Ok(Language::Rust),
        (_, true, _, None) => Ok(Language::Go),
        (_, _, true, _) | (_, _, _, Some(_)) => Ok(Language::Php),
        _ if !interactive => bail!("choose a language with `--php`, `--rust`, or `--go`"),
        _ => prompt::select(
            "Which language would you like to use?",
            &[
                (Language::Php, "PHP", ""),
                (Language::Rust, "Rust", ""),
                (Language::Go, "Go", ""),
            ],
            Language::Php,
        ),
    }
}

/// The installer's closing message: the steps to start developing, and where the docs are.
fn ready(steps: &[String], docs_label: &str, docs: &str) {
    let colors = Colors::stderr();
    let mut lines = vec!["You can start your local development using:".to_owned(), String::new()];
    lines.extend(
        steps
            .iter()
            .enumerate()
            .map(|(index, step)| format!("{}. {}", index + 1, Tone::Accent.paint(step, colors))),
    );
    lines.extend([
        String::new(),
        format!("{} {docs_label}", style::bold("New to Laravel?", colors)),
        Tone::Accent.paint(docs, colors),
        String::new(),
        style::bold("Build something amazing!", colors),
    ]);
    style::callout("Application ready", &lines);
}
