//! The notices that a newer rsail-cli is on GitHub, or that the upstream Laravel CLI has a newer
//! release, which is ported from laravel/installer. In a terminal, the first offers to update.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

use crate::{prompt, run, style};

/// rsail-cli's own version.
pub const RSAIL_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The upstream Laravel CLI release this is based on. Set it when merging a newer one.
pub const UPSTREAM_VERSION: &str = "0.5.5";

/// The public repository the CLI's releases are published to.
const REPOSITORY: &str = "https://github.com/laravel/cli-releases";

/// rsail-cli is a fork, and the official installer would replace it with the upstream CLI.
const CUSTOM_BUILD: bool = true;

/// Installs rsail-cli, or updates it.
const INSTALL: &str = "curl -fsSL https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh | sh";

/// Set while `rsail new` reruns itself after updating, so a failed update doesn't loop.
const ATTEMPTED: &str = "LARAVEL_CLI_UPDATE_ATTEMPTED";

/// The commit of `main` this was built from, which `install.sh` sets when it downloads one. A build
/// of a checkout has none, since it can hold changes that `main` doesn't.
const COMMIT: Option<&str> = option_env!("RSAIL_COMMIT");

/// Where rsail-cli is developed. It has no releases, so a new version is a new commit on `main`.
const RSAIL_REPOSITORY: &str = "https://github.com/trexrusty/rsail-cli";

/// The script behind [`INSTALL`], without the question it asks. It's downloaded whole first, since a
/// failed download piped to `sh` would look like a successful update.
const UPDATE: &str = "script=$(curl -fsSL https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh) && \
                      printf '%s\\n' \"$script\" | sh -s -- --yes";

/// The cache holding the commit the developer chose not to update to.
const DECLINED: &str = "rsail-declined-update";

/// Set in the rsail that starts after an update, so one that changed nothing doesn't ask again.
const UPDATED: &str = "RSAIL_UPDATED";

/// Say when a newer rsail-cli or a newer upstream CLI is available, once per run. In a terminal,
/// offer to update rsail-cli and start the command again.
pub fn check(interactive: bool) -> Result<()> {
    static CHECKED: std::sync::Once = std::sync::Once::new();
    let mut result = Ok(());
    CHECKED.call_once(|| {
        result = check_rsail(interactive).and_then(|()| check_upstream(interactive));
    });
    result
}

/// Run `rsail update`: ask GitHub again, whatever was saved, and say what it answers.
pub fn recheck(interactive: bool) -> Result<()> {
    style::intro("Updates", false);
    match COMMIT.filter(|commit| !commit.is_empty()) {
        None => style::info(format!(
            "This rsail was built from a clone, so it can't tell whether it's the latest. Install the latest with \
             `{INSTALL}`"
        )),
        Some(current) => match latest_commit(current, true) {
            None => style::warn("Couldn't reach GitHub to check for a new rsail."),
            Some(latest) if latest == current => style::success(format!("You have the latest rsail, {RSAIL_VERSION}.")),
            Some(latest) => offer_update(&latest, interactive && std::env::var_os(UPDATED).is_none())?,
        },
    }

    match latest_version(true) {
        Some(latest) if version(&latest) > version(UPSTREAM_VERSION) => say_upstream(&latest),
        Some(latest) => style::success(format!("rsail is based on the latest Laravel CLI, {latest}.")),
        None => style::warn("Couldn't reach GitHub to check for a new Laravel CLI."),
    }
    Ok(())
}

fn check_rsail(interactive: bool) -> Result<()> {
    let Some(current) = COMMIT.filter(|commit| !commit.is_empty()) else {
        return Ok(());
    };
    if std::env::var_os(UPDATED).is_some() {
        return Ok(());
    }
    let Some(latest) = latest_commit(current, false).filter(|latest| latest != current) else {
        return Ok(());
    };

    // Ask about each version once, and after that only say it's there.
    let is_declined = cache_path(DECLINED)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .is_some_and(|commit| commit.trim() == latest);
    offer_update(&latest, interactive && !is_declined)
}

/// Say there's a new rsail-cli and, if `ask`, offer to update to it.
fn offer_update(latest: &str, ask: bool) -> Result<()> {
    // The install script needs a Unix shell.
    if !ask || !cfg!(unix) {
        style::warn(format!("A new version of rsail is out. Update with `{INSTALL}`"));
        return Ok(());
    }
    style::warn(
        "A new version of rsail is out. Updating rebuilds rsail on your computer, which can take a few minutes.",
    );
    if !prompt::confirm("Would you like to update rsail now?", true)? {
        if let Some(path) = cache_path(DECLINED) {
            save(&path, latest);
        }
        style::info(format!("You can update later with `{INSTALL}`"));
        return Ok(());
    }
    update_rsail()
}

/// Run the install script in the terminal, then start this command again in the new version.
fn update_rsail() -> Result<()> {
    // Found first, because the path of a running program changes when its file is replaced.
    let program = std::env::current_exe().context("couldn't find rsail")?;
    style::close();
    let is_updated = Command::new("sh")
        .args(["-c", UPDATE])
        .status()
        .is_ok_and(|status| status.success());
    if !is_updated {
        style::warn("rsail couldn't be updated, so this is still the version you had.");
        return Ok(());
    }

    let mut command = Command::new(program);
    command.args(std::env::args_os().skip(1)).env(UPDATED, "1");
    run::replace_with(command, "rsail was updated, but couldn't start again").map(drop)
}

/// The newest commit on `main`, checked at most once a day unless `again`. `None` when GitHub can't
/// be reached.
fn latest_commit(current: &str, again: bool) -> Option<String> {
    let cache = cache_path("rsail-latest-commit")?;
    if !again
        && is_fresh(&cache)
        && let Some(latest) = std::fs::read_to_string(&cache)
            .ok()
            .and_then(|contents| cached_commit(&contents, current))
    {
        return Some(latest);
    }

    let output = Command::new("curl")
        .args(["-fsS", "--max-time", "3"])
        .arg(format!("{RSAIL_REPOSITORY}.git/info/refs?service=git-upload-pack"))
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let latest = main_commit(&String::from_utf8_lossy(&output.stdout))?;
    save(&cache, &format!("{current} {latest}"));
    Some(latest)
}

/// The latest commit in the cache, which holds the commit that was installed and the latest one.
/// One from before an update is out of date, however new it is.
fn cached_commit(contents: &str, current: &str) -> Option<String> {
    let (installed, latest) = contents.trim().split_once(' ')?;
    (installed == current).then(|| latest.to_owned())
}

/// The commit `main` is on, from the list of refs Git servers send before a fetch. Each line is a
/// four-digit length, a commit, and a ref.
fn main_commit(refs: &str) -> Option<String> {
    refs.lines()
        .find_map(|line| line.strip_suffix(" refs/heads/main"))
        .and_then(|line| line.get(4..))
        .filter(|commit| commit.len() == 40 && commit.chars().all(|character| character.is_ascii_hexdigit()))
        .map(str::to_owned)
}

/// Say when the upstream CLI has a newer release than the one this is based on.
fn check_upstream(interactive: bool) -> Result<()> {
    let current = UPSTREAM_VERSION;
    let Some(latest) = latest_version(false) else {
        return Ok(());
    };
    if version(&latest) <= version(current) {
        return Ok(());
    }

    if std::env::var_os(ATTEMPTED).is_some() {
        style::warn(format!(
            "rsail-cli couldn't be updated to version {latest}. You may need to update manually. \
             Continuing with the current version..."
        ));
        return Ok(());
    }
    if CUSTOM_BUILD {
        say_upstream(&latest);
        return Ok(());
    }
    style::warn(format!("Version {latest} is available; this is {current}."));
    if !interactive || !prompt::confirm("Would you like to update now?", true)? {
        return Ok(());
    }

    style::task("Updating rsail-cli...", "CLI updated", install)?;
    // The installer puts the new CLI in `~/.laravel/bin`, which may not be first on `PATH`...
    let installed = std::env::home_dir()
        .context("couldn't find your home directory")?
        .join(".laravel/bin")
        .join(if cfg!(windows) { "laravel.exe" } else { "laravel" });
    let mut command = Command::new(installed);
    command.args(std::env::args_os().skip(1)).env(ATTEMPTED, "1");
    style::hand_over(&mut command);
    run::replace(command).map(drop)
}

fn say_upstream(latest: &str) {
    style::info(format!(
        "Laravel CLI {latest} is out. This rsail is based on {UPSTREAM_VERSION}, and a later rsail will include it."
    ));
}

/// Run the one-line installer, which replaces this binary.
fn install() -> Result<()> {
    #[cfg(windows)]
    let (mut command, moved) = {
        // Windows can't overwrite a running program, but it can rename one...
        let current = std::env::current_exe()?;
        let moved = current.with_extension("old.exe");
        let _ = std::fs::remove_file(&moved);
        std::fs::rename(&current, &moved).context("couldn't move the current CLI aside")?;
        let mut command = Command::new("powershell");
        command.args([
            "-ExecutionPolicy",
            "Bypass",
            "-c",
            "irm https://laravel.com/install.ps1 | iex",
        ]);
        (command, (moved, current))
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("sh");
        command.args(["-c", "curl -fsSL https://laravel.com/install.sh | sh"]);
        command
    };

    let output = command.output().context("couldn't run the installer")?;
    if !output.status.success() {
        #[cfg(windows)]
        let _ = std::fs::rename(&moved.0, &moved.1);
        anyhow::bail!(
            "couldn't update rsail-cli\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

/// The latest release's version, checked at most once a day. `None` when GitHub can't be reached
/// and no earlier answer is cached.
fn latest_version(again: bool) -> Option<String> {
    let cache = cache_path("latest-version")?;
    let cached = std::fs::read_to_string(&cache)
        .ok()
        .map(|version| version.trim().to_owned());
    if !again && is_fresh(&cache) {
        return cached;
    }

    let fetched = latest_release(REPOSITORY, 3)
        .ok()
        .flatten()
        .map(|tag| tag.trim_start_matches('v').to_owned())
        .filter(|version| !version.is_empty());
    match fetched {
        Some(version) => {
            save(&cache, &version);
            Some(version)
        }
        None => cached,
    }
}

/// The tag of the GitHub `repository`'s latest release, which skips drafts and prereleases, or
/// `None` when it has no release. `max_time` limits the request in seconds.
pub fn latest_release(repository: &str, max_time: u32) -> Result<Option<String>> {
    // GitHub redirects the latest release to its tag, such as `.../releases/tag/v0.1.1`, and to
    // `.../releases` when there's none...
    let url = format!("{repository}/releases/latest");
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let output = Command::new("curl")
        .args(["-sS", "--max-time", &max_time.to_string(), "-o", null])
        .args(["-w", "%{http_code} %{redirect_url}", &url])
        .output()
        .context("couldn't run `curl`")?;
    if !output.status.success() {
        anyhow::bail!(
            "couldn't reach `{url}`\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let written = String::from_utf8_lossy(&output.stdout);
    let (status, location) = written.split_once(' ').unwrap_or((&written, ""));
    if let Some((_, tag)) = location
        .trim()
        .rsplit_once("/releases/tag/")
        .filter(|(_, tag)| !tag.is_empty())
    {
        return Ok(Some(tag.to_owned()));
    }
    if status.starts_with('3') {
        return Ok(None);
    }
    anyhow::bail!("couldn't find `{repository}` (HTTP {status})")
}

fn cache_path(name: &str) -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".laravel").join(name))
}

/// Whether a cache was written in the last day.
fn is_fresh(cache: &Path) -> bool {
    std::fs::metadata(cache)
        .and_then(|metadata| metadata.modified())
        .is_ok_and(|modified| {
            SystemTime::now().duration_since(modified).unwrap_or_default() < Duration::from_secs(24 * 60 * 60)
        })
}

fn save(cache: &Path, contents: &str) {
    if let Some(parent) = cache.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(cache, contents);
}

/// A version's numbers for comparison, ignoring any prerelease suffix.
fn version(version: &str) -> Vec<u64> {
    version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_commit_main_is_on() {
        let (head, main) = ("a".repeat(40), "b".repeat(40));
        let refs = format!(
            "001e# service=git-upload-pack\n0000015a{head} HEAD\0multi_ack\n003f{head} refs/heads/mainline\n\
             003d{main} refs/heads/main\n0000"
        );
        assert_eq!(main_commit(&refs), Some(main));
        assert_eq!(main_commit("<html>not a Git server</html>"), None);
    }

    #[test]
    fn forgets_the_latest_commit_after_an_update() {
        assert_eq!(cached_commit("old new\n", "old").as_deref(), Some("new"));
        assert_eq!(cached_commit("old new", "new"), None);
        assert_eq!(cached_commit("", "new"), None);
    }
}
