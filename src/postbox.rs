//! [Postbox](https://github.com/trexrusty/postbox), a local inbox for email sent through Resend.
//! It's a separate program. `rsail docker` can run it in a container like the other services, or
//! outside Docker, where rsail says how to install it and `rsail postbox` starts it.

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Result, bail};

use crate::{run, toolchain};

pub const INSTALL: &str =
    "curl -fsSL https://raw.githubusercontent.com/trexrusty/postbox/main/install.sh | sh -s -- --program";

pub fn is_installed() -> bool {
    let program = format!("postbox{}", std::env::consts::EXE_SUFFIX);

    std::env::split_paths(&toolchain::path()).any(|directory| directory.join(&program).is_file())
}

/// Run `rsail postbox` with the arguments after `postbox`.
pub fn main(args: Vec<OsString>) -> Result<ExitCode> {
    if !is_installed() {
        bail!(
            "Postbox isn't installed; install it with `{INSTALL}`, or run it in Docker with `rsail docker add postbox`"
        );
    }
    let mut command = run::tool("postbox");
    command.args(args);

    run::replace_with(command, "couldn't start Postbox")
}

/// Whether an application's mail configuration sends to `RESEND_BASE_URL`, which Laravel for Rust
/// doesn't read by itself.
pub fn is_configured(root: &Path) -> bool {
    std::fs::read_to_string(root.join("src/config/mail.rs")).is_ok_and(|source| source.contains("RESEND_BASE_URL"))
}
