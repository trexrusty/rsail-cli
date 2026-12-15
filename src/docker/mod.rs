//! `rsail docker`: Sail-style Docker services for Laravel for Rust applications, ported from
//! rsail. It writes `compose.yaml`, fills in `.env` and `.env.example` to match, and passes any
//! other command to `docker compose`. `rsail new` reuses it to offer the same setup.

mod env;
mod services;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use toml_edit::DocumentMut;

use crate::project::Project;
use crate::style::{self, Colors, Tone};
use crate::{postbox, prompt, run};
use env::{Change, EnvFile};
use services::{ALL, Category, POSTBOX, POSTBOX_PROGRAM, Service, is_postbox};

const COMPOSE_FILE: &str = "compose.yaml";
/// The `compose.yaml` line that records the installed services.
const HEADER: &str = "# laravel-docker-services:";
/// The same line as the standalone rsail CLI writes it, still read so its files keep working.
const LEGACY_HEADER: &str = "# rsail-services:";
const ENV_FILES: [&str; 2] = [".env", ".env.example"];
const NEXT_COMMAND: &str = "rsail docker up -d";
const POSTBOX_COMMAND: &str = "rsail postbox";

/// Settings that can be moved onto Redis/Valkey, with the env key each one uses.
const REDIS_DRIVERS: [(&str, &str); 3] = [
    ("cache", "CACHE_STORE"),
    ("queue", "QUEUE_CONNECTION"),
    ("sessions", "SESSION_DRIVER"),
];

const EXAMPLES: &str = "\
Examples:
  rsail docker install                                  Interactive picker
  rsail docker install --db postgres --cache redis --s3 rustfs --mail mailpit -y
  rsail docker install --db mysql --s3 mini -y          Unique prefixes work (mini = minio)
  rsail docker install --with postgres,redis,rustfs -y  Same thing as a list
  rsail docker install --db postgres --cache redis --use-redis=cache,queue -y
  rsail docker install --db postgres --dry-run --json   Preview as JSON, write nothing
  rsail docker add --search meilisearch -y              Add to an existing setup
  rsail docker status --json                            What's installed, detected and running
  rsail docker list --json                              Every service and the env keys it sets
  rsail docker up -d                                    Anything else goes to `docker compose`

For scripts and AI agents:
  --json never prompts and prints one JSON object on stdout ({\"ok\": false, \"error\": ...} on failure).
  Without a terminal it never prompts: choose services with flags, and pass -y to write .env.
  Exit code is 0 on success, 1 on error.";

/// Set up and run Docker services for a Laravel for Rust application.
///
/// Any command not listed here (up, down, ps, logs, exec, ...) is passed to `docker compose`.
#[derive(Parser)]
#[command(name = "rsail docker", after_long_help = EXAMPLES, arg_required_else_help = true)]
pub struct Options {
    /// Print one machine-readable JSON object and never prompt
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Pick services and write compose.yaml and .env
    Install {
        #[command(flatten)]
        picks: Picks,
        /// Overwrite an existing compose.yaml without asking
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        opts: WriteArgs,
    },
    /// Add services to an existing compose.yaml
    Add {
        /// Services to add; opens the picker when nothing is given
        services: Vec<String>,
        #[command(flatten)]
        picks: Picks,
        #[command(flatten)]
        opts: WriteArgs,
    },
    /// List available services, by category
    List,
    /// Show installed services, what .env points at, and container state
    Status,
    #[command(external_subcommand)]
    Compose(Vec<OsString>),
}

/// Service choices as flags. Any of them skips the picker.
#[derive(clap::Args)]
struct Picks {
    /// Comma-separated services from any category (e.g. postgres,redis,rustfs)
    #[arg(long, value_delimiter = ',', value_name = "SERVICES")]
    with: Vec<String>,
    /// Database: postgres, mysql, mariadb or none
    #[arg(long, value_name = "SERVICE")]
    db: Option<String>,
    /// Cache & queues: redis, valkey or none
    #[arg(long, value_name = "SERVICE")]
    cache: Option<String>,
    /// S3 storage: rustfs, minio or none
    #[arg(long, visible_alias = "storage", value_name = "SERVICE")]
    s3: Option<String>,
    /// Search: meilisearch, typesense or none
    #[arg(long, value_name = "SERVICE")]
    search: Option<String>,
    /// Mail catcher: mailpit, postbox (for Resend), postbox-program (the same without Docker) or none
    #[arg(long, value_name = "SERVICE")]
    mail: Option<String>,
    /// Tracing: jaeger or none
    #[arg(long, visible_alias = "observability", value_name = "SERVICE")]
    tracing: Option<String>,
    /// Dev tools, comma-separated: adminer or none
    #[arg(long, value_delimiter = ',', value_name = "SERVICE")]
    tools: Vec<String>,
}

impl Picks {
    fn given(&self) -> bool {
        !self.with.is_empty()
            || !self.tools.is_empty()
            || [&self.db, &self.cache, &self.s3, &self.search, &self.mail, &self.tracing]
                .iter()
                .any(|o| o.is_some())
    }

    /// Resolves every flag to service ids, accepting unique prefixes.
    fn ids(&self) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        for input in &self.with {
            ids.extend(match_service(input, ALL.iter().map(|s| s.id), "service")?);
        }
        let single = [
            (Category::Database, &self.db, "--db"),
            (Category::Cache, &self.cache, "--cache"),
            (Category::Storage, &self.s3, "--s3"),
            (Category::Search, &self.search, "--search"),
            (Category::Mail, &self.mail, "--mail"),
            (Category::Observability, &self.tracing, "--tracing"),
        ];
        for (category, value, flag) in single {
            if let Some(v) = value {
                ids.extend(match_service(v, category.services().map(|s| s.id), flag)?);
            }
        }
        for v in &self.tools {
            ids.extend(match_service(v, Category::Tools.services().map(|s| s.id), "--tools")?);
        }
        Ok(ids)
    }
}

/// Exact id, `none`, or a prefix that matches exactly one candidate.
fn match_service(input: &str, candidates: impl Iterator<Item = &'static str>, what: &str) -> Result<Option<String>> {
    let input = input.trim().to_lowercase();
    if input.is_empty() || input == "none" {
        return Ok(None);
    }
    let candidates: Vec<&str> = candidates.collect();
    if candidates.contains(&input.as_str()) {
        return Ok(Some(input));
    }
    let matches: Vec<&str> = candidates.iter().copied().filter(|c| c.starts_with(&input)).collect();
    match matches.as_slice() {
        [one] => Ok(Some((*one).to_owned())),
        [] => bail!("unknown {what} `{input}`; choose from: {}, none", candidates.join(", ")),
        many => bail!("`{input}` is ambiguous for {what}: {}", many.join(", ")),
    }
}

#[derive(clap::Args, Default)]
struct WriteArgs {
    /// Update .env and .env.example without asking
    #[arg(short, long)]
    yes: bool,
    /// Leave .env and .env.example untouched
    #[arg(long, conflicts_with = "yes")]
    no_env: bool,
    /// Switch cache, queue and sessions to Redis/Valkey; optionally only some (--use-redis=cache,queue)
    #[arg(long, value_delimiter = ',', num_args = 0.., require_equals = true, value_parser = ["cache", "queue", "sessions"])]
    use_redis: Option<Vec<String>>,
    /// Show what would change without writing anything
    #[arg(long)]
    dry_run: bool,
}

/// Where the command runs and how it talks.
struct Ctx {
    /// The application's directory, which holds compose.yaml and the env files.
    root: PathBuf,
    /// One JSON object on stdout instead of messages.
    json: bool,
    /// Whether questions can be asked.
    interactive: bool,
}

impl Ctx {
    fn info(&self, message: impl std::fmt::Display) {
        if !self.json {
            style::info(message);
        }
    }

    fn success(&self, message: impl std::fmt::Display) {
        if !self.json {
            style::success(message);
        }
    }

    fn warn(&self, message: impl std::fmt::Display) {
        if !self.json {
            style::warn(message);
        }
    }

    fn compose(&self) -> PathBuf {
        self.root.join(COMPOSE_FILE)
    }
}

/// Run `rsail docker` with the arguments after `docker`.
pub fn main(args: Vec<OsString>) -> Result<ExitCode> {
    // Parser errors are JSON too when JSON was asked for.
    let json = args.iter().any(|arg| arg == "--json");
    let options = if json {
        use clap::CommandFactory;
        use clap::error::ErrorKind;

        let matches = Options::command()
            .try_get_matches_from(std::iter::once(OsString::from("rsail docker")).chain(args))
            .and_then(|matches| <Options as clap::FromArgMatches>::from_arg_matches(&matches));
        match matches {
            Ok(options) => options,
            Err(error) if matches!(error.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) => {
                let _ = error.print();
                return Ok(ExitCode::SUCCESS);
            }
            Err(error) => {
                println!("{}", json!({ "ok": false, "error": crate::parser_message(&error) }));
                return Ok(ExitCode::FAILURE);
            }
        }
    } else {
        match crate::parse::<Options>("rsail docker", args) {
            Ok(options) => options,
            Err(code) => return Ok(code),
        }
    };

    let interactive = !options.json
        && crate::agent::detect().is_none()
        && std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal();
    let ctx = Ctx {
        root: app_root()?,
        json: options.json,
        interactive,
    };
    match execute(&ctx, options.command) {
        Ok(code) => Ok(code),
        Err(error) if ctx.json => {
            println!("{}", json!({ "ok": false, "error": format!("{error:#}") }));
            Ok(ExitCode::FAILURE)
        }
        // The cancelled prompt already says so.
        Err(error) if error.is::<prompt::Cancelled>() => Ok(ExitCode::FAILURE),
        Err(error) => Err(error),
    }
}

/// The nearest application at or above the working directory, or the working directory itself.
fn app_root() -> Result<PathBuf> {
    let current = std::env::current_dir()?;
    Ok(Project::find(&current)
        .map(|project| project.root().to_path_buf())
        .unwrap_or(current))
}

fn execute(ctx: &Ctx, command: Cmd) -> Result<ExitCode> {
    let report = match command {
        Cmd::Install { picks, force, opts } => {
            let chosen = if picks.given() {
                picks.ids()?
            } else if ctx.interactive {
                style::intro("Docker Services", false);
                let detected = detect_from_env(ctx);
                pick(&env::suggested(&detected), &[])?
            } else {
                bail!("no terminal to pick services in; use flags, e.g. `--db postgres --cache redis`");
            };
            let services = resolve(&chosen)?;
            if ctx.compose().exists() && !force && !opts.dry_run {
                if !ctx.interactive {
                    bail!("`{COMPOSE_FILE}` already exists; pass `--force` to overwrite it, or use `rsail docker add`");
                }
                if !prompt::confirm(&format!("`{COMPOSE_FILE}` already exists. Overwrite it?"), false)? {
                    bail!("`{COMPOSE_FILE}` was left as it was");
                }
            }
            write(ctx, &services, &opts, true)?
        }
        Cmd::Add {
            services: named,
            picks,
            opts,
        } => {
            let existing = installed(ctx)?.with_context(|| {
                format!("no `{COMPOSE_FILE}` from `rsail docker` here; run `rsail docker install` first")
            })?;
            let mut added = picks.ids()?;
            for input in &named {
                added.extend(match_service(input, ALL.iter().map(|s| s.id), "service")?);
            }
            if named.is_empty() && !picks.given() {
                if !ctx.interactive {
                    bail!("no terminal to pick services in; name them, e.g. `rsail docker add meilisearch`");
                }
                style::intro("Docker Services", false);
                let current: Vec<&str> = existing.iter().map(String::as_str).collect();
                added = pick(&detect_from_env(ctx), &current)?;
            }
            let mut all = existing;
            // Choosing the other way to run Postbox replaces the current one...
            if added.iter().any(|id| is_postbox(id)) {
                all.retain(|id| !is_postbox(id));
            }
            all.extend(added);
            write(ctx, &resolve(&all)?, &opts, true)?
        }
        Cmd::List => list(ctx),
        Cmd::Status => status(ctx)?,
        Cmd::Compose(args) => {
            update_postbox(ctx, &args);
            let mut command = Command::new("docker");
            command.arg("compose").args(args).current_dir(&ctx.root);
            return run::replace_with(command, "couldn't run `docker compose`; is Docker installed?");
        }
    };
    if ctx.json {
        let mut out = json!({ "ok": true });
        if let (Some(out), Value::Object(report)) = (out.as_object_mut(), report) {
            out.extend(report);
        }
        println!("{}", serde_json::to_string_pretty(&out)?);
    }
    Ok(ExitCode::SUCCESS)
}

/// Download the newest Postbox before `rsail docker up`, since Docker keeps using the copy it has.
/// Postbox still starts from that copy when there's no connection, which `pull_policy: always` in
/// `compose.yaml` would prevent.
fn update_postbox(ctx: &Ctx, args: &[OsString]) {
    let is_starting = args.first().is_some_and(|arg| arg == "up")
        && !args.iter().any(|arg| arg.to_string_lossy().starts_with("--pull"));
    let has_postbox =
        || fs::read_to_string(ctx.compose()).is_ok_and(|file| file.contains("ghcr.io/trexrusty/postbox:latest"));
    if !is_starting || !has_postbox() {
        return;
    }

    let pulled = Command::new("docker")
        .args(["compose", "pull", "--quiet", POSTBOX])
        .current_dir(&ctx.root)
        .output();
    if pulled.is_ok_and(|output| !output.status.success()) {
        eprintln!("Couldn't check for a newer Postbox, so this uses the one you have.");
    }
}

/// What `rsail new` should do about Docker services.
pub enum Plan {
    /// Ask whether to set them up, then open the picker.
    Ask,
    /// Set up these services (already validated), or the suggested ones when empty.
    Services(Vec<String>),
}

/// Check `rsail new --docker=...`'s services before the application is created. An empty list
/// means the suggested defaults.
pub fn validate(inputs: &[String]) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for input in inputs {
        ids.extend(match_service(input, ALL.iter().map(|s| s.id), "service")?);
    }
    if !ids.is_empty() {
        resolve(&ids)?;
    }
    Ok(ids)
}

/// Offer Docker services in an application `rsail new` just created. Returns the commands that
/// start what was chosen.
pub fn offer(root: &Path, plan: Plan, interactive: bool) -> Result<Vec<&'static str>> {
    let ctx = Ctx {
        root: root.to_path_buf(),
        json: false,
        interactive,
    };
    let ids = match plan {
        Plan::Ask => {
            if !interactive || !prompt::confirm("Would you like to set up Docker services?", false)? {
                return Ok(Vec::new());
            }
            let detected = detect_from_env(&ctx);
            pick(&env::suggested(&detected), &[])?
        }
        Plan::Services(ids) if ids.is_empty() => {
            let detected = EnvFile::load(root, ".env").map(|f| f.detect()).unwrap_or_default();
            env::suggested(&detected).into_iter().map(str::to_owned).collect()
        }
        Plan::Services(ids) => ids,
    };
    let services = resolve(&ids)?;
    // Choosing services in `rsail new` is consent to write them, so nothing asks about the env
    // files without a terminal...
    let opts = WriteArgs {
        yes: !interactive,
        ..WriteArgs::default()
    };
    write(&ctx, &services, &opts, false)?;
    Ok(start_commands(&services))
}

fn list(ctx: &Ctx) -> Value {
    if !ctx.json {
        let colors = Colors::stdout();
        let mut out = Vec::new();
        for category in Category::ALL {
            let hint = if category.single() { " (pick one)" } else { "" };
            out.push(format!(
                "{}{}  {}",
                style::bold(category.title(), colors),
                Tone::Muted.paint(hint, colors),
                Tone::Muted.paint(category.flag(), colors)
            ));
            for s in category.services() {
                out.push(format!(
                    "  {}{}  {}",
                    Tone::Accent.paint(s.id, colors),
                    " ".repeat(12usize.saturating_sub(s.id.len())),
                    s.description
                ));
            }
            out.push(String::new());
        }
        print!("{}", out.join("\n"));
    }
    let categories: Vec<Value> = Category::ALL
        .iter()
        .map(|c| {
            json!({
                "id": c.slug(),
                "title": c.title(),
                "flag": c.flag(),
                "pick_one": c.single(),
                "services": c.services().map(service_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({ "categories": categories, "defaults": services::DEFAULTS })
}

fn service_json(s: &Service) -> Value {
    json!({
        "id": s.id,
        "description": s.description,
        "category": s.category.slug(),
        "url": s.url,
        "env": s.env.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
        "cargo_feature": s.feature,
        "note": s.note,
    })
}

fn status(ctx: &Ctx) -> Result<Value> {
    let installed = installed(ctx)?;
    let detected = EnvFile::load(&ctx.root, ".env").map(|f| f.detect()).unwrap_or_default();
    let services: Vec<&Service> = installed.iter().flatten().filter_map(|id| services::find(id)).collect();
    let containers = containers(ctx);
    let missing = missing_features(&ctx.root, &services);

    if !ctx.json {
        let colors = Colors::stdout();
        let label = |text: &str| style::bold(text, colors);
        let code = |text: &str| Tone::Accent.paint(format!("`{text}`"), colors);
        match &installed {
            Some(ids) => println!("{} {}", label("Installed:"), ids.join(", ")),
            None if ctx.compose().exists() => println!(
                "{} {} exists but wasn't made by `rsail docker`",
                label("Installed:"),
                code(COMPOSE_FILE)
            ),
            None => println!(
                "{} nothing yet; run {}",
                label("Installed:"),
                code("rsail docker install")
            ),
        }
        let found = if detected.is_empty() {
            "nothing".to_owned()
        } else {
            detected.join(", ")
        };
        println!("{} {found}", label("Found in .env:"));
        if !containers.is_empty() {
            println!("{}", label("Containers:"));
            for c in &containers {
                let state = c["state"].as_str().unwrap_or("?");
                let tone = if state == "running" {
                    Tone::Success
                } else {
                    Tone::Warning
                };
                let service = c["service"].as_str().unwrap_or("?");
                println!(
                    "  {service}{}  {} {}",
                    " ".repeat(12usize.saturating_sub(service.len())),
                    tone.paint(state, colors),
                    c["health"].as_str().unwrap_or("")
                );
            }
        }
        if !missing.is_empty() {
            println!(
                "{} add these `laravel-rust` features in Cargo.toml: {}",
                Tone::Warning.paint("▲", colors),
                missing.join(", ")
            );
        }
    }

    Ok(json!({
        "compose_file": ctx.compose().exists().then_some(COMPOSE_FILE),
        "installed": installed,
        "detected_in_env": detected,
        "containers": containers,
        "missing_cargo_features": missing,
    }))
}

/// Container state from `docker compose ps`, or empty when there's nothing to ask about.
fn containers(ctx: &Ctx) -> Vec<Value> {
    if !ctx.compose().exists() {
        return Vec::new();
    }
    let Ok(out) = Command::new("docker")
        .args(["compose", "ps", "-a", "--format", "json"])
        .current_dir(&ctx.root)
        .stdin(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    // Older Compose prints one array, newer prints one object per line.
    let rows: Vec<Value> = match serde_json::from_str::<Value>(text.trim()) {
        Ok(Value::Array(rows)) => rows,
        _ => text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect(),
    };
    rows.iter()
        .map(|r| json!({ "service": r["Service"], "state": r["State"], "health": r["Health"], "status": r["Status"] }))
        .collect()
}

/// Asks category by category. `checked` are pre-selected; `installed` are already in compose.yaml.
fn pick(checked: &[&str], installed: &[&str]) -> Result<Vec<String>> {
    let mut picked: Vec<&'static str> = Vec::new();
    for category in Category::ALL {
        let has_database = picked
            .iter()
            .chain(installed)
            .any(|id| services::find(id).is_some_and(|s| s.category == Category::Database));
        let options: Vec<&Service> = category
            .services()
            .filter(|s| !installed.contains(&s.id))
            // Adminer needs a database, so it's only offered with one.
            .filter(|s| s.id != "adminer" || has_database)
            // Postbox is one choice, and then asks how to run it.
            .filter(|s| s.id != POSTBOX_PROGRAM)
            .filter(|s| s.id != POSTBOX || !installed.contains(&POSTBOX_PROGRAM))
            .collect();
        let taken = category.services().any(|s| installed.contains(&s.id));
        if options.is_empty() || (category.single() && taken) {
            continue;
        }

        if category.single() {
            let mut items: Vec<(Option<&'static str>, &str, &str)> =
                options.iter().map(|s| (Some(s.id), s.id, s.description)).collect();
            items.push((None, "none", "Skip this"));
            let default = options.iter().find(|s| checked.contains(&s.id)).map(|s| s.id);
            if let Some(id) = prompt::select(category.question(), &items, default)? {
                picked.push(id);
            }
        } else {
            let items: Vec<(&'static str, &str, &str)> = options.iter().map(|s| (s.id, s.id, s.description)).collect();
            let defaults: Vec<&'static str> = options.iter().map(|s| s.id).filter(|id| checked.contains(id)).collect();
            picked.extend(prompt::multiselect(category.question(), &items, &defaults)?);
            if category == Category::Mail
                && let Some(choice) = picked.iter_mut().find(|id| **id == POSTBOX)
            {
                *choice = pick_postbox()?;
            }
        }
    }
    if picked.is_empty() {
        bail!("no services selected");
    }
    Ok(picked.into_iter().map(str::to_owned).collect())
}

/// Postbox runs in a container like the other services, or as a program without Docker.
fn pick_postbox() -> Result<&'static str> {
    let program = if postbox::is_installed() {
        "Start it yourself with `rsail postbox`"
    } else {
        "Start it yourself with `rsail postbox` (not installed yet)"
    };

    prompt::select(
        "How would you like to run Postbox?",
        &[
            (POSTBOX, "Docker container", "Starts with the other services"),
            (POSTBOX_PROGRAM, "Program on this computer", program),
        ],
        POSTBOX,
    )
}

/// Reads .env and says which services it already points at.
fn detect_from_env(ctx: &Ctx) -> Vec<&'static str> {
    let Some(file) = EnvFile::load(&ctx.root, ".env") else {
        return Vec::new();
    };
    let detected = file.detect();
    if !detected.is_empty() {
        ctx.info(format!("Found in `.env`: {}", detected.join(", ")));
    }
    detected
}

/// Validates the ids and returns the services in a stable order.
fn resolve(ids: &[String]) -> Result<Vec<&'static Service>> {
    let mut wanted = BTreeSet::new();
    for id in ids {
        if services::find(id).is_none() {
            let known: Vec<&str> = ALL.iter().map(|s| s.id).collect();
            bail!("unknown service `{id}`; available: {}", known.join(", "));
        }
        wanted.insert(id.as_str());
    }
    let chosen: Vec<&Service> = ALL.iter().filter(|s| wanted.contains(s.id)).collect();

    for category in Category::ALL.into_iter().filter(|c| c.single()) {
        let clash: Vec<&str> = chosen.iter().filter(|s| s.category == category).map(|s| s.id).collect();
        if clash.len() > 1 {
            bail!(
                "pick only one {} (`{}`): {}",
                category.title().to_lowercase(),
                category.flag(),
                clash.join(", ")
            );
        }
    }
    if wanted.contains(POSTBOX) && wanted.contains(POSTBOX_PROGRAM) {
        bail!("pick either `{POSTBOX}` or `{POSTBOX_PROGRAM}`: they're the same inbox, in Docker and outside it");
    }
    if wanted.contains("adminer") && database(&chosen).is_none() {
        bail!("adminer needs a database: add `--db postgres`, `mysql` or `mariadb`");
    }
    if chosen.is_empty() {
        bail!("no services selected");
    }
    Ok(chosen)
}

fn database(services: &[&Service]) -> Option<&'static str> {
    services.iter().find(|s| s.category == Category::Database).map(|s| s.id)
}

/// Services listed in compose.yaml's header; `None` when there's no such file or it has no header.
fn installed(ctx: &Ctx) -> Result<Option<Vec<String>>> {
    let path = ctx.compose();
    if !path.exists() {
        return Ok(None);
    }
    let compose = fs::read_to_string(&path).with_context(|| format!("couldn't read `{COMPOSE_FILE}`"))?;
    Ok(compose
        .lines()
        .find_map(|l| l.strip_prefix(HEADER).or_else(|| l.strip_prefix(LEGACY_HEADER)))
        .map(|line| {
            line.split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        }))
}

/// The commands that start `services`.
fn start_commands(services: &[&Service]) -> Vec<&'static str> {
    let has = |outside_docker: bool| services.iter().any(|s| s.compose.is_empty() == outside_docker);

    [(has(false), NEXT_COMMAND), (has(true), POSTBOX_COMMAND)]
        .into_iter()
        .filter_map(|(is_needed, command)| is_needed.then_some(command))
        .collect()
}

/// What's left to do before Postbox catches the application's email.
fn postbox_notes(ctx: &Ctx, needs_program: bool) -> Vec<String> {
    let mut notes = Vec::new();
    if needs_program && !postbox::is_installed() {
        notes.push(format!(
            "Postbox isn't installed; install it with `{}`",
            postbox::INSTALL
        ));
    }
    if Project::find(&ctx.root).is_ok_and(|project| matches!(project, Project::Rust(_)))
        && !postbox::is_configured(&ctx.root)
    {
        notes.push(
            "Laravel for Rust doesn't read `RESEND_BASE_URL` itself, so add it to `src/config/mail.rs`: \
             https://github.com/trexrusty/postbox#laravel-for-rust"
                .to_owned(),
        );
    }
    if real_resend_key(ctx) {
        notes.push(
            "`.env` already has a Resend key, so `RESEND_API_KEY` and `MAIL_MAILER` were left alone; change them to \
             `re_local` and `resend` to send to Postbox"
                .to_owned(),
        );
    }
    notes
}

/// Whether `.env` holds a Resend key that rsail didn't write, which must not be lost, nor used by
/// an application that isn't pointed at Postbox yet.
fn real_resend_key(ctx: &Ctx) -> bool {
    EnvFile::load(&ctx.root, ".env")
        .and_then(|file| file.get("RESEND_API_KEY"))
        .is_some_and(|key| !key.is_empty() && key != "re_local")
}

/// Write compose.yaml and the env files, and describe the result. `closing` ends with how to start
/// the services, which `rsail new` lists in its own closing message instead.
fn write(ctx: &Ctx, services: &[&Service], opts: &WriteArgs, closing: bool) -> Result<Value> {
    let existed = ctx.compose().exists();
    let commands = start_commands(services);
    // Nothing needs the file when everything runs outside Docker, but an old one must not go stale...
    let writes_compose = existed || commands.contains(&NEXT_COMMAND);
    if opts.dry_run {
        ctx.info("Dry run: nothing will be written");
    } else if writes_compose {
        fs::write(ctx.compose(), render(&ctx.root, services))
            .with_context(|| format!("couldn't write `{COMPOSE_FILE}`"))?;
        ctx.success(if existed {
            format!("Replaced `{COMPOSE_FILE}`")
        } else {
            format!("Wrote `{COMPOSE_FILE}`")
        });
    }

    let env = if opts.no_env {
        json!({ "skipped": true })
    } else {
        update_env_files(ctx, services, opts)?
    };

    if !ctx.json {
        let rows: Vec<(&str, String)> = services
            .iter()
            .map(|s| {
                let value = match s.url {
                    Some(url) => format!("{}\n{url}", s.description),
                    None => s.description.to_owned(),
                };
                (s.id, value)
            })
            .collect();
        style::summary("Docker services", &rows, if opts.dry_run { "dry run" } else { "" });
    }

    let missing = missing_features(&ctx.root, services);
    let mut notes: Vec<String> = Vec::new();
    if !missing.is_empty() {
        notes.push(format!(
            "Add these laravel-rust features in Cargo.toml: {}",
            missing.join(", ")
        ));
    }
    let mut seen = BTreeSet::new();
    notes.extend(
        services
            .iter()
            .filter_map(|s| s.note)
            .filter(|n| seen.insert(*n))
            .map(str::to_owned),
    );
    if services.iter().any(|s| is_postbox(s.id)) {
        let needs_program = services.iter().any(|s| s.id == POSTBOX_PROGRAM);
        notes.extend(postbox_notes(ctx, needs_program));
    }
    for note in &notes {
        ctx.warn(note);
    }
    if closing {
        let commands: Vec<String> = commands.iter().map(|command| format!("`{command}`")).collect();
        ctx.info(format!("Start with {}", commands.join(" and ")));
    }

    Ok(json!({
        "dry_run": opts.dry_run,
        "compose_file": COMPOSE_FILE,
        "compose_written": writes_compose && !opts.dry_run,
        "services": services.iter().map(|s| json!({ "id": s.id, "category": s.category.slug(), "url": s.url })).collect::<Vec<_>>(),
        "env": env,
        "missing_cargo_features": missing,
        "notes": notes,
        "next_command": commands[0],
        "start_commands": commands,
    }))
}

fn render(root: &Path, services: &[&Service]) -> String {
    let ids: Vec<&str> = services.iter().map(|s| s.id).collect();
    let project = root
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .map(|n| {
            n.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '-'
                    }
                })
                .collect()
        })
        .unwrap_or_else(|| "app".to_owned());

    let mut out = format!(
        "# Generated by `rsail docker`. Edit freely, but `rsail docker add` regenerates the file from the list below.\n\
         {HEADER} {}\n\
         # Every port is bound to 127.0.0.1 so nothing is exposed to your network.\n\n\
         name: {project}\n\nservices:{}\n",
        ids.join(","),
        if services.iter().all(|s| s.compose.is_empty()) {
            " {}"
        } else {
            ""
        }
    );
    let db = database(services).unwrap_or("postgres");
    for (i, s) in services.iter().filter(|s| !s.compose.is_empty()).enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&s.compose.replace("{db}", db));
    }
    let volumes: Vec<&str> = services.iter().filter_map(|s| s.volume).collect();
    if !volumes.is_empty() {
        out.push_str("\nvolumes:\n");
        for v in volumes {
            out.push_str(&format!("  {v}:\n"));
        }
    }
    out
}

/// Shows what would change in the env files, then asks before writing it.
fn update_env_files(ctx: &Ctx, services: &[&Service], opts: &WriteArgs) -> Result<Value> {
    let mut pairs: Vec<(&'static str, &'static str)> = services.iter().flat_map(|s| s.env.iter().copied()).collect();
    if real_resend_key(ctx) && services.iter().any(|s| is_postbox(s.id)) {
        pairs.retain(|(key, _)| !["RESEND_API_KEY", "MAIL_MAILER"].contains(key));
    }
    if let Some(kv) = services.iter().find(|s| s.category == Category::Cache) {
        pairs.extend(redis_drivers(ctx, kv.id, opts.use_redis.as_deref())?);
    }

    let mut files: Vec<(EnvFile, Vec<Change>)> = ENV_FILES
        .into_iter()
        .filter_map(|name| EnvFile::load(&ctx.root, name))
        .map(|f| {
            let changes = f.changes(&pairs);
            (f, changes)
        })
        .collect();
    if files.is_empty() {
        ctx.info("No `.env` file found, so no settings were changed");
        return Ok(json!({ "applied": false, "files": [] }));
    }

    let colors = Colors::stderr();
    for (file, changes) in &files {
        if changes.is_empty() {
            ctx.success(format!("`{}` already has the right settings", file.name));
            continue;
        }
        let n = changes.len();
        let width = changes.iter().map(|c| c.key.len()).max().unwrap_or(0);
        let mut message = format!("`{}` needs {n} change{}:", file.name, if n == 1 { "" } else { "s" });
        for c in changes {
            let old = match &c.old {
                None => Tone::Success.paint("new", colors),
                Some(v) if v.is_empty() => Tone::Muted.paint("empty", colors),
                Some(v) => Tone::Error.paint(v, colors),
            };
            message.push_str(&format!(
                "\n  {:<width$}  {old} {} {}",
                c.key,
                Tone::Muted.paint("→", colors),
                Tone::Success.paint(c.new, colors)
            ));
        }
        ctx.info(message);
    }

    let pending: Vec<String> = files
        .iter()
        .filter(|(_, c)| !c.is_empty())
        .map(|(f, _)| format!("`{}`", f.name))
        .collect();
    let names = pending.join(" and ");
    let apply = if pending.is_empty() || opts.dry_run {
        false
    } else if opts.yes {
        true
    } else if ctx.interactive {
        prompt::confirm(&format!("Would you like to update {names}?"), true)?
    } else {
        ctx.warn(format!(
            "Left {names} as they were, since there's no terminal to ask in; rerun with `-y` to apply"
        ));
        false
    };

    if apply {
        for (file, changes) in &mut files {
            if !changes.is_empty() {
                file.apply(&pairs)?;
                ctx.success(format!("Updated `{}`", file.name));
            }
        }
    } else if ctx.interactive && !pending.is_empty() && !opts.dry_run {
        ctx.info(format!("Left {names} as they were"));
    }

    Ok(json!({
        "applied": apply,
        "files": files.iter().map(|(f, changes)| json!({
            "path": f.name,
            "changes": changes.iter().map(|c| json!({ "key": c.key, "old": c.old, "new": c.new })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    }))
}

/// Which of cache, queue and sessions move to the key-value service: from `--use-redis`, else asked.
fn redis_drivers(ctx: &Ctx, service: &str, flag: Option<&[String]>) -> Result<Vec<(&'static str, &'static str)>> {
    let current = EnvFile::load(&ctx.root, ".env");
    let now = |key: &str| current.as_ref().and_then(|f| f.get(key)).unwrap_or_default();
    let pending: Vec<(&str, &'static str)> = REDIS_DRIVERS
        .into_iter()
        .filter(|(_, key)| now(key) != "redis")
        .collect();

    let chosen: Vec<&'static str> = match flag {
        _ if pending.is_empty() => Vec::new(),
        Some(only) => pending
            .iter()
            .filter(|(what, _)| only.is_empty() || only.iter().any(|o| o == what))
            .map(|(_, key)| *key)
            .collect(),
        None if ctx.interactive => {
            let name = format!("{}{}", service[..1].to_uppercase(), &service[1..]);
            let hints: Vec<String> = pending
                .iter()
                .map(|(_, key)| match now(key) {
                    v if v.is_empty() => format!("{key}, not set"),
                    v => format!("{key}, now {v}"),
                })
                .collect();
            let items: Vec<(&'static str, &str, &str)> = pending
                .iter()
                .zip(&hints)
                .map(|((what, key), hint)| (*key, *what, hint.as_str()))
                .collect();
            let all: Vec<&'static str> = pending.iter().map(|(_, key)| *key).collect();
            prompt::multiselect(
                &format!("Which would you like to switch to {name}? (space to toggle)"),
                &items,
                &all,
            )?
        }
        None => Vec::new(),
    };
    Ok(chosen.into_iter().map(|key| (key, "redis")).collect())
}

/// The `laravel-rust` features `services` need that the application's Cargo.toml doesn't enable.
/// Cargo.toml itself is never edited.
fn missing_features(root: &Path, services: &[&Service]) -> Vec<String> {
    let Some(manifest) = fs::read_to_string(root.join("Cargo.toml"))
        .ok()
        .and_then(|text| text.parse::<DocumentMut>().ok())
    else {
        return Vec::new();
    };
    let Some(dependency) = manifest
        .get("dependencies")
        .and_then(|dependencies| dependencies.get("laravel-rust"))
    else {
        return Vec::new();
    };
    let enabled: Vec<&str> = dependency
        .get("features")
        .and_then(|features| features.as_array())
        .map(|features| features.iter().filter_map(|feature| feature.as_str()).collect())
        .unwrap_or_default();
    let missing: BTreeSet<&str> = services
        .iter()
        .filter_map(|s| s.feature)
        .filter(|f| !enabled.contains(f))
        .collect();
    missing.into_iter().map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn match_service_takes_ids_none_and_unique_prefixes() {
        let storage = || Category::Storage.services().map(|s| s.id);
        assert_eq!(
            match_service("mini", storage(), "--s3").unwrap().as_deref(),
            Some("minio")
        );
        assert_eq!(
            match_service("RustFS", storage(), "--s3").unwrap().as_deref(),
            Some("rustfs")
        );
        assert_eq!(match_service("none", storage(), "--s3").unwrap(), None);
        let all = || ALL.iter().map(|s| s.id);
        assert!(
            match_service("m", all(), "service")
                .unwrap_err()
                .to_string()
                .contains("ambiguous")
        );
        assert!(
            match_service("oracle", all(), "service")
                .unwrap_err()
                .to_string()
                .contains("unknown")
        );
    }

    #[test]
    fn resolve_orders_services_and_refuses_conflicts() {
        let chosen = resolve(&ids(&["mailpit", "postgres", "redis"])).unwrap();
        assert_eq!(
            chosen.iter().map(|s| s.id).collect::<Vec<_>>(),
            ["postgres", "redis", "mailpit"]
        );
        assert!(
            resolve(&ids(&["postgres", "mysql"]))
                .err()
                .unwrap()
                .to_string()
                .contains("pick only one database")
        );
        assert!(
            resolve(&ids(&["adminer"]))
                .err()
                .unwrap()
                .to_string()
                .contains("needs a database")
        );
        assert!(resolve(&[]).is_err());
    }

    #[test]
    fn missing_features_reads_inline_and_table_dependencies() {
        let root = std::env::temp_dir().join(format!("laravel-docker-features-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let services = resolve(&ids(&["postgres", "redis", "rustfs"])).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[dependencies]\nlaravel-rust = { version = \"0.3\", features = [\"redis\"] }\n",
        )
        .unwrap();
        assert_eq!(missing_features(&root, &services), ["database-postgres", "s3"]);
        fs::write(
            root.join("Cargo.toml"),
            "[dependencies.laravel-rust]\nversion = \"0.3\"\nfeatures = [\"s3\", \"database-postgres\"]\n",
        )
        .unwrap();
        assert_eq!(missing_features(&root, &services), ["redis"]);
        fs::remove_dir_all(&root).unwrap();
    }
}
