//! `rsail postbox`: the [Postbox](../postbox) inbox, with the settings that point the current
//! application at it. It only prints them: an application's real Resend key isn't ours to replace.

use std::ffi::OsString;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use clap::Parser;

use crate::project::Project;
use crate::style::{self, Colors, Tone};

#[derive(Parser)]
#[command(
    about = "Catch email sent through the Resend API in a local inbox",
    long_about = "Catch email sent through the Resend API in a local inbox. Nothing is delivered.\n\n\
                  There is no login, so anyone who can reach the address can read every email."
)]
struct Options {
    /// Port to listen on [default: 8026]
    #[arg(long)]
    port: Option<u16>,
    /// Address to listen on [default: 127.0.0.1]
    #[arg(long, value_name = "ADDRESS")]
    host: Option<String>,
}

pub fn main(args: Vec<OsString>) -> Result<ExitCode> {
    let flags = match crate::parse::<Options>("rsail postbox", args) {
        Ok(flags) => flags,
        Err(code) => return Ok(code),
    };
    let mut options = ::postbox::Options::from_env().map_err(|error| anyhow!(error))?;
    if let Some(port) = flags.port {
        options.port = port;
    }
    if let Some(host) = flags.host {
        options.host = host;
    }
    // It runs anywhere; being inside an application only makes the instructions specific...
    let project = std::env::current_dir()
        .ok()
        .and_then(|directory| Project::find(&directory).ok());

    ::postbox::run(options, |url| {
        style::success(format!("Postbox is ready at {url}"));
        eprintln!("\n{}\n", instructions(project.as_ref(), url));
        if let Some(Project::Php(root)) = &project
            && root.join("bootstrap/cache/config.php").exists()
        {
            style::warn(
                "This application's configuration is cached, so it ignores `.env` and may send real email; \
                 run `php artisan config:clear` first",
            );
        }
        style::info("Press Ctrl+C to stop");
    })
    .map_err(|error| anyhow!(error))?;

    Ok(ExitCode::SUCCESS)
}

fn instructions(project: Option<&Project>, url: &str) -> String {
    let colors = Colors::stderr();
    let code = |text: String| {
        text.lines()
            .map(|line| format!("  {}", Tone::Accent.paint(line, colors)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let env = code(format!(
        "MAIL_MAILER=resend\nRESEND_BASE_URL={url}\nRESEND_API_KEY=re_local"
    ));

    match project {
        Some(Project::Php(_)) => format!("In this application's `.env`, with a made-up key:\n\n{env}"),
        Some(Project::Rust(_)) => format!(
            "In this application's `.env`, with a made-up key:\n\n{env}\n\n\
             Laravel for Rust doesn't read `RESEND_BASE_URL` itself, so in `src/config/mail.rs`:\n\n{}",
            code(
                "if let Some(url) = env.get::<String>(\"RESEND_BASE_URL\") {\n    \
                 mail.add_mailer(\"resend\", Resend::from_env(env).endpoint(url));\n}"
                    .to_owned()
            )
        ),
        Some(Project::Go(_)) | None => {
            format!("Point an application's Resend client at {url}. For Laravel for PHP, in `.env`:\n\n{env}")
        }
    }
}
