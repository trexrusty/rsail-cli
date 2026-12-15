//! `rsail new` for PHP, ported from laravel/installer's `NewCommand`: the same questions, in the
//! same order and under the same conditions, followed by the same installation steps. The Git,
//! GitHub, `--dev`, and pnpm, Bun, and Yarn options aren't ported.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use clap::Args;

use crate::{prompt, run, style};

const DATABASE_DRIVERS: [&str; 5] = ["mysql", "mariadb", "pgsql", "sqlite", "sqlsrv"];

/// PHP applications' options, with laravel/installer's names and descriptions.
#[derive(Args, Default)]
#[command(next_help_heading = "PHP options")]
pub struct PhpOptions {
    /// The database driver your application will use
    #[arg(long, value_name = "DRIVER", value_parser = DATABASE_DRIVERS)]
    pub database: Option<String>,
    /// Install the React Starter Kit
    #[arg(long)]
    pub react: bool,
    /// Install the Svelte Starter Kit
    #[arg(long)]
    pub svelte: bool,
    /// Install the Vue Starter Kit
    #[arg(long)]
    pub vue: bool,
    /// Install the Livewire Starter Kit
    #[arg(long)]
    pub livewire: bool,
    /// Generate stand-alone Livewire class components
    #[arg(long)]
    pub livewire_class_components: bool,
    /// Use WorkOS for authentication
    #[arg(long)]
    pub workos: bool,
    /// Install team support
    #[arg(long)]
    pub teams: bool,
    /// Do not generate authentication scaffolding
    #[arg(long)]
    pub no_authentication: bool,
    /// Install the Pest testing framework
    #[arg(long)]
    pub pest: bool,
    /// Install the PHPUnit testing framework
    #[arg(long)]
    pub phpunit: bool,
    /// Install and build NPM dependencies
    #[arg(long)]
    pub npm: bool,
    /// Skip installing and building NPM dependencies
    #[arg(long)]
    pub no_node: bool,
    /// Install Laravel Boost to improve AI assisted coding
    #[arg(long)]
    pub boost: bool,
    /// Skip Laravel Boost installation
    #[arg(long)]
    pub no_boost: bool,
    /// Install a custom starter kit from a community maintained package
    #[arg(long, value_name = "PACKAGE")]
    pub using: Option<String>,
    /// Forces install even if the directory already exists
    #[arg(short, long)]
    pub force: bool,
}

impl PhpOptions {
    /// The first PHP-only option given, such as `--react`, which picks PHP without asking.
    pub fn first_given(&self) -> Option<&'static str> {
        [
            (self.database.is_some(), "--database"),
            (self.react, "--react"),
            (self.svelte, "--svelte"),
            (self.vue, "--vue"),
            (self.livewire, "--livewire"),
            (self.livewire_class_components, "--livewire-class-components"),
            (self.workos, "--workos"),
            (self.teams, "--teams"),
            (self.no_authentication, "--no-authentication"),
            (self.pest, "--pest"),
            (self.phpunit, "--phpunit"),
            (self.npm, "--npm"),
            (self.no_node, "--no-node"),
            (self.boost, "--boost"),
            (self.no_boost, "--no-boost"),
            (self.using.is_some(), "--using"),
            (self.force, "--force"),
        ]
        .into_iter()
        .find_map(|(given, name)| given.then_some(name))
    }

    /// The starter kit package or repository URL, if any.
    fn starter_kit(&self) -> Option<String> {
        let kit = |name: &str| {
            let blank = if self.no_authentication { "blank-" } else { "" };
            Some(format!("laravel/{blank}{name}-starter-kit"))
        };
        match () {
            () if self.react => kit("react"),
            () if self.svelte => kit("svelte"),
            () if self.vue => kit("vue"),
            () if self.livewire => kit("livewire"),
            () => self.using.clone(),
        }
    }

    /// The GitHub repository the application starts from: `laravel/laravel`, a Laravel starter kit,
    /// or a community starter kit given as a GitHub URL.
    pub fn github_repository(&self) -> Option<String> {
        let Some(kit) = self.starter_kit() else {
            return Some("laravel/laravel".to_owned());
        };
        if self.using_laravel_starter_kit() {
            return Some(kit);
        }
        let path = kit.split_once("github.com/")?.1.trim_end_matches(".git");
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        Some(format!("{}/{}", parts.next()?, parts.next()?))
    }

    fn using_starter_kit(&self) -> bool {
        self.react || self.svelte || self.vue || self.livewire || self.using.is_some()
    }

    fn using_laravel_starter_kit(&self) -> bool {
        self.starter_kit().is_some_and(|kit| kit.starts_with("laravel/"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Frontend {
    Blade,
    React,
    Svelte,
    Vue,
    Livewire,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Authentication {
    Laravel,
    WorkOs,
}

/// Why `name` can't name a new PHP application, if it can't.
pub fn invalid_name(name: &str, options: &PhpOptions) -> Option<String> {
    if name.is_empty() {
        return Some("The project name is required.".to_owned());
    }
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Some("The name may only contain letters, numbers, dashes, underscores, and periods.".to_owned());
    }
    (!options.force && installation_directory(name).ok()?.exists()).then(|| "Application already exists.".to_owned())
}

/// Check PHP's tools and extensions, then ask laravel/installer's questions, recording each
/// answer as the option it stands for.
pub fn ask(options: &mut PhpOptions, interactive: bool) -> Result<()> {
    for (tool, install) in [
        ("php", "install PHP from https://php.new"),
        ("composer", "install Composer from https://getcomposer.org"),
    ]
    .into_iter()
    .chain((!options.no_node).then_some(("npm", "install Node.js from https://nodejs.org")))
    {
        anyhow::ensure!(
            Command::new(run::program(tool)).arg("--version").output().is_ok(),
            "`{tool}` isn't installed; {install}"
        );
    }
    ensure_extensions_are_available()?;

    // Set some quick options...
    if options.database.is_none() {
        options.database = Some("sqlite".to_owned());
    }
    if !options.phpunit {
        options.pest = true;
    }
    if !options.no_boost {
        options.boost = true;
    }
    if !options.no_node {
        options.npm = true;
    }

    // Starter kit questions...
    if options.using_starter_kit() {
        return Ok(());
    }
    let use_starter_kit = interactive && prompt::confirm("Do you want to use a starter kit?", false)?;
    if !use_starter_kit {
        let stack = if interactive {
            prompt::select(
                "Which frontend stack do you want to build on?",
                &[
                    (Frontend::Blade, "Blade", "No additional frontend scaffolding"),
                    (Frontend::React, "React", "Laravel, Inertia, React, Tailwind"),
                    (Frontend::Svelte, "Svelte", "Laravel, Inertia, Svelte, Tailwind"),
                    (Frontend::Vue, "Vue", "Laravel, Inertia, Vue, Tailwind"),
                    (Frontend::Livewire, "Livewire", "Laravel, Livewire, Tailwind"),
                ],
                Frontend::Blade,
            )?
        } else {
            Frontend::Blade
        };
        set_frontend(options, stack);
        options.no_authentication = true;
        return Ok(());
    }

    let stack = prompt::select(
        "Which frontend stack should your starter kit use?",
        &[
            (Frontend::React, "React", ""),
            (Frontend::Svelte, "Svelte", ""),
            (Frontend::Vue, "Vue", ""),
            (Frontend::Livewire, "Livewire", ""),
        ],
        Frontend::React,
    )?;
    let authentication = prompt::select(
        "Which authentication provider do you prefer?",
        &[
            (Authentication::Laravel, "Laravel's built-in authentication", ""),
            (Authentication::WorkOs, "WorkOS (Requires WorkOS account)", ""),
        ],
        Authentication::Laravel,
    )?;
    let single_file =
        (stack == Frontend::Livewire && authentication == Authentication::Laravel && !options.no_authentication)
            .then(|| prompt::confirm("Would you like to use single-file Livewire components?", true))
            .transpose()?;
    let teams = (authentication == Authentication::Laravel
        && single_file.unwrap_or(true)
        && !options.no_authentication
        && !options.teams)
        .then(|| prompt::confirm("Would you like to add teams support to your application?", false))
        .transpose()?;

    set_frontend(options, stack);
    options.workos = authentication == Authentication::WorkOs;
    if let Some(single_file) = single_file {
        options.livewire_class_components = !single_file;
    }
    if let Some(teams) = teams {
        options.teams = teams;
    }
    Ok(())
}

fn set_frontend(options: &mut PhpOptions, stack: Frontend) {
    match stack {
        Frontend::Blade => {}
        Frontend::React => options.react = true,
        Frontend::Svelte => options.svelte = true,
        Frontend::Vue => options.vue = true,
        Frontend::Livewire => options.livewire = true,
    }
}

fn ensure_extensions_are_available() -> Result<()> {
    let output = Command::new(run::program("php"))
        .args(["-r", "echo implode(PHP_EOL, get_loaded_extensions());"])
        .output()
        .context("couldn't run PHP")?;
    let loaded = String::from_utf8_lossy(&output.stdout).to_lowercase();
    let loaded: Vec<_> = loaded.lines().map(str::trim).collect();
    let missing: Vec<_> = ["ctype", "filter", "hash", "mbstring", "openssl", "session", "tokenizer"]
        .into_iter()
        .filter(|extension| !loaded.contains(extension))
        .map(|extension| format!("`{extension}`"))
        .collect();
    match missing.as_slice() {
        [] => Ok(()),
        [extension] => bail!("PHP extension {extension} is required but isn't installed"),
        [rest @ .., last] => bail!(
            "PHP extensions {} and {last} are required but aren't installed",
            rest.join(", ")
        ),
    }
}

/// The application's directory: `name` itself when it's absolute, or under the current directory.
pub fn installation_directory(name: &str) -> Result<PathBuf> {
    let name = name.trim_end_matches(['/', '\\']);
    if name == "." {
        return Ok(PathBuf::from("."));
    }
    let path = Path::new(name);
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    })
}

/// Install the application, then return the steps to start developing it.
pub fn create(name: &str, options: &PhpOptions, interactive: bool) -> Result<Vec<String>> {
    let name = name.trim_end_matches(['/', '\\']);
    let directory = installation_directory(name)?;
    if options.force && name == "." {
        bail!("Cannot use --force option when using current directory for installation!");
    }
    if !options.force && directory.exists() {
        bail!("Application already exists!");
    }

    let composer = run::program("composer");
    let php = run::program("php");
    let target = directory.to_string_lossy().into_owned();

    if options.force && directory.exists() {
        style::task(
            "Removing the existing directory...",
            &format!("Removed existing directory `{name}`"),
            || fs::remove_dir_all(&directory).context("couldn't remove the existing directory"),
        )?;
    }

    style::task("Creating Laravel application...", "Application installed", || {
        let mut commands = Vec::new();
        match options.starter_kit() {
            None => commands.push(command(
                &composer,
                &[
                    "create-project",
                    "laravel/laravel",
                    &target,
                    "--remove-vcs",
                    "--prefer-dist",
                    "--no-scripts",
                ],
            )),
            Some(kit) if !options.using_laravel_starter_kit() && kit.contains("://") => {
                commands.push(command(&run::program("npx"), &["tiged@latest", &kit, &target]));
                let mut install = command(&composer, &["install"]);
                install.current_dir(&directory);
                commands.push(install);
            }
            Some(kit) => {
                let mut kit = kit;
                if options.using_laravel_starter_kit() && options.livewire_class_components {
                    kit.push_str(":dev-components");
                }
                if options.using_laravel_starter_kit() {
                    let branch = match (options.workos, options.teams) {
                        (true, true) => Some("dev-workos-teams"),
                        (true, false) => Some("dev-workos"),
                        (false, true) => Some("dev-teams"),
                        (false, false) => None,
                    };
                    if let Some(branch) = branch {
                        kit = format!("{kit}:{branch}");
                    }
                }
                commands.push(command(
                    &composer,
                    &["create-project", &kit, &target, "--stability=dev"],
                ));
            }
        }
        for mut command in commands {
            // Starter kits need to defer execution of hooks until after create-project completes...
            succeed(command.env("LARAVEL_INSTALLER_DEFER_HOOKS", "1"))?;
        }
        Ok(())
    })?;

    style::task("Initializing the application...", "Application initialized", || {
        succeed(
            command(&composer, &["run", "post-root-package-install", "-d", &target])
                .env("LARAVEL_INSTALLER_DEFER_HOOKS", "1"),
        )?;
        let artisan = directory.join("artisan");
        succeed(&mut command(
            &php,
            &[&artisan.to_string_lossy(), "key:generate", "--no-ansi"],
        ))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&artisan, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })?;

    let hooks = installer_hooks(&directory, "post-create-project");
    if !hooks.is_empty() {
        style::task("Running starter kit hooks...", "Starter kit hooks ran", || {
            for hook in &hooks {
                let mut hook = shell(hook);
                hook.current_dir(&directory);
                if options.no_node {
                    hook.env("LARAVEL_INSTALLER_NO_NODE", "1");
                }
                succeed(&mut hook)?;
            }
            Ok(())
        })?;
    }

    if options.using_starter_kit() {
        configure_workflow_php_version(&directory);
    }

    let parked = is_parked_on_herd_or_valet(&directory);
    let app_url = app_url(name, parked);
    if name != "." {
        replace_lines(&directory.join(".env"), |line| {
            (line == "APP_URL=http://localhost").then(|| format!("APP_URL={app_url}"))
        });

        let database = options.database.as_deref().unwrap_or("sqlite");
        configure_default_database_connection(&directory, database, name);
        if database == "sqlite" {
            let _ = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join("database/database.sqlite"));
        }
        let mut arguments = vec!["artisan", "migrate"];
        if !interactive {
            arguments.push("--no-interaction");
        }
        let mut migrate = command(&php, &arguments);
        migrate.current_dir(&directory);
        optional(style::task(
            "Running database migrations...",
            "Database migrated",
            || succeed(&mut migrate),
        ));
    }

    if options.pest {
        install_pest(&directory, options);
    }

    let ran_npm = !options.no_node && {
        for lock in ["yarn.lock", "pnpm-lock.yaml", "bun.lock", "bun.lockb"] {
            let _ = fs::remove_file(directory.join(lock));
        }
        let npm = run::program("npm");
        let in_app = |arguments: &[&str]| {
            let mut command = command(&npm, arguments);
            command.current_dir(&directory);
            command
        };
        optional(style::task("Installing npm packages...", "Packages installed", || {
            succeed(&mut in_app(&["install", "--ignore-scripts"]))
        }));
        optional(style::task("Building assets...", "Assets built", || {
            succeed(&mut in_app(&["run", "build"]))
        }));
        true
    };

    if options.boost && !options.no_boost {
        install_boost(&directory);
    }

    let mut steps = vec![format!("cd {name}")];
    if !ran_npm && !options.no_node {
        steps.push("npm install --ignore-scripts && npm run build".to_owned());
    }
    steps.push(match parked {
        true => format!("Open: {app_url}"),
        false => "composer run dev".to_owned(),
    });
    Ok(steps)
}

fn install_pest(directory: &Path, options: &PhpOptions) {
    let composer = run::program("composer");
    let php = run::program("php");
    let in_app = |program: &str, arguments: &[&str]| {
        let mut command = command(program, arguments);
        command.current_dir(directory).env("PEST_NO_SUPPORT", "true");
        command
    };
    let installed = style::task("Setting up Pest...", "Pest installed", || {
        succeed(&mut in_app(
            &composer,
            &["remove", "phpunit/phpunit", "--dev", "--no-update"],
        ))?;
        succeed(&mut in_app(
            &composer,
            &[
                "require",
                "pestphp/pest",
                "pestphp/pest-plugin-laravel",
                "--no-update",
                "--dev",
            ],
        ))?;
        succeed(&mut in_app(&composer, &["update"]))
    });
    if optional(installed).is_none() {
        return;
    }
    optional(style::task("Initializing Pest...", "Pest initialized", || {
        succeed(&mut in_app(&php, &["./vendor/bin/pest", "--init"]))?;
        succeed(&mut in_app(
            &composer,
            &["require", "pestphp/pest-plugin-drift", "--dev"],
        ))?;
        succeed(&mut in_app(&php, &["./vendor/bin/pest", "--drift"]))?;
        succeed(&mut in_app(
            &composer,
            &["remove", "pestphp/pest-plugin-drift", "--dev"],
        ))
    }));

    if options.using_starter_kit() {
        let workflow = directory.join(".github/workflows/tests.yml");
        if let Ok(contents) = fs::read_to_string(&workflow) {
            let _ = fs::write(&workflow, contents.replace("./vendor/bin/phpunit", "./vendor/bin/pest"));
        }
        let pest = directory.join("tests/Pest.php");
        if let Ok(contents) = fs::read_to_string(&pest) {
            let _ = fs::write(
                &pest,
                contents.replace(" // ->use(RefreshDatabase::class)", "    ->use(RefreshDatabase::class)"),
            );
        }
        for test in files(&directory.join("tests")) {
            if let Ok(contents) = fs::read_to_string(&test) {
                let _ = fs::write(
                    &test,
                    contents.replace(
                        "\n\nuses(\\Illuminate\\Foundation\\Testing\\RefreshDatabase::class);",
                        "",
                    ),
                );
            }
        }
    }

    if directory.join("vendor/bin/pint").exists() {
        let mut pint = in_app(&php, &["./vendor/bin/pint", "tests"]);
        optional(style::task(
            "Fixing test code style...",
            "Test code style fixed",
            || succeed(&mut pint),
        ));
    }
}

fn install_boost(directory: &Path) {
    let composer = run::program("composer");
    let mut require = command(&composer, &["require", "laravel/boost:^2.2", "--dev", "-W"]);
    require.current_dir(directory);
    if optional(style::task("Setting up Laravel Boost...", "Boost installed", || {
        succeed(&mut require)
    }))
    .is_none()
    {
        return;
    }

    // `boost:install --no-interaction` takes Boost's defaults: every feature, for the agents it
    // finds installed. Running `boost:install` again later changes them.
    let mut install = command(&run::program("php"), &["artisan", "boost:install", "--no-interaction"]);
    install.current_dir(directory);
    if optional(style::task("Configuring Laravel Boost...", "Boost configured", || {
        succeed(&mut install)
    }))
    .is_some()
    {
        boost_summary(directory);
    }

    // Add `boost:update` to the `post-update-cmd` Composer script...
    let path = directory.join("composer.json");
    let Ok(mut content) = fs::read_to_string(&path)
        .map_err(anyhow::Error::from)
        .and_then(|json| Ok(serde_json::from_str::<serde_json::Value>(&json)?))
    else {
        return;
    };
    let scripts = &mut content["scripts"]["post-update-cmd"];
    match scripts {
        serde_json::Value::Array(scripts) => scripts.push("@php artisan boost:update --ansi".into()),
        _ => *scripts = serde_json::json!(["@php artisan boost:update --ansi"]),
    }
    let _ = write_composer_json(&path, &content);
}

/// What `boost:install` set up, from the `boost.json` it writes.
fn boost_summary(directory: &Path) {
    let rows = fs::read_to_string(directory.join("boost.json"))
        .ok()
        .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
        .and_then(|config| boost_rows(&config));
    if let Some(rows) = rows {
        style::summary("Laravel Boost", &rows, "run `php artisan boost:install` to change");
    }
}

/// The summary's rows, or none when `boost.json` isn't shaped as expected, so a change in Boost
/// hides the summary instead of making it wrong. A row with nothing to show is left out.
fn boost_rows(config: &serde_json::Value) -> Option<Vec<(&'static str, String)>> {
    let agents: Vec<String> = config
        .get("agents")?
        .as_array()?
        .iter()
        .map(|agent| agent.as_str().map(agent_name))
        .collect::<Option<_>>()?;
    let agents = if agents.is_empty() {
        "None found".to_owned()
    } else {
        agents.join(", ")
    };

    let skills = config
        .get("skills")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    let enabled = |key: &str| config.get(key).and_then(serde_json::Value::as_bool) == Some(true);
    let installed: Vec<String> = [
        enabled("guidelines").then(|| "Guidelines".to_owned()),
        (skills > 0).then(|| format!("{skills} skill{}", if skills == 1 { "" } else { "s" })),
        enabled("mcp").then(|| "MCP server".to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut rows = vec![("Agents", agents)];
    if !installed.is_empty() {
        rows.push(("Installed", installed.join(", ")));
    }
    Some(rows)
}

/// The name Boost shows for an agent in `boost.json`, or the key in title case for one it added
/// since.
fn agent_name(key: &str) -> String {
    match key {
        "claude_code" => "Claude Code".to_owned(),
        "copilot" => "GitHub Copilot".to_owned(),
        "opencode" => "OpenCode".to_owned(),
        _ => key
            .split('_')
            .map(|word| {
                let mut characters = word.chars();
                characters
                    .next()
                    .map(|first| first.to_uppercase().chain(characters).collect::<String>())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// Write `composer.json` the way Composer does: four-space indents and a trailing newline.
fn write_composer_json(path: &Path, content: &serde_json::Value) -> Result<()> {
    use serde::Serialize;
    let mut json = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    content.serialize(&mut serde_json::Serializer::with_formatter(&mut json, formatter))?;
    json.push(b'\n');
    fs::write(path, json)?;
    Ok(())
}

/// The commands in `composer.json`'s `extra.laravel.installer.<hook>`, with Composer's `@php` and
/// `@composer` replaced by the programs.
fn installer_hooks(directory: &Path, hook: &str) -> Vec<String> {
    let Ok(composer) = fs::read_to_string(directory.join("composer.json")) else {
        return Vec::new();
    };
    let composer: serde_json::Value = serde_json::from_str(&composer).unwrap_or_default();
    composer["extra"]["laravel"]["installer"][hook]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|command| command.as_str().filter(|command| !command.is_empty()))
        .map(|command| {
            for (marker, program) in [("@php", "php"), ("@composer", "composer")] {
                if let Some(rest) = command
                    .strip_prefix(marker)
                    .filter(|rest| rest.is_empty() || rest.starts_with(' '))
                {
                    return format!("{}{rest}", run::program(program));
                }
            }
            command.to_owned()
        })
        .collect()
}

/// Point the starter kit's GitHub Actions workflow at this machine's PHP version.
fn configure_workflow_php_version(directory: &Path) {
    let workflow = directory.join(".github/workflows/tests.yml");
    let Ok(contents) = fs::read_to_string(&workflow) else {
        return;
    };
    let Ok(output) = Command::new(run::program("php"))
        .args(["-r", "echo PHP_MAJOR_VERSION.'.'.PHP_MINOR_VERSION;"])
        .output()
    else {
        return;
    };
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let key = "php-version: '";
    let mut updated = String::new();
    let mut rest = contents.as_str();
    while let Some(start) = rest.find(key) {
        let value_start = start + key.len();
        updated.push_str(&rest[..value_start]);
        rest = &rest[value_start..];
        let end = rest.find('\'').unwrap_or(0);
        let value = &rest[..end];
        let numeric = value.split_once('.').is_some_and(|(major, minor)| {
            [major, minor]
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        });
        if numeric {
            updated.push_str(&version);
            rest = &rest[end..];
        }
    }
    updated.push_str(rest);
    let _ = fs::write(&workflow, updated);
}

fn configure_default_database_connection(directory: &Path, database: &str, name: &str) {
    let files = [directory.join(".env"), directory.join(".env.example")];
    for file in &files {
        replace_lines(file, |line| {
            line.find("DB_CONNECTION=")
                .map(|at| format!("{}DB_CONNECTION={database}", &line[..at]))
        });
    }

    let defaults = [
        "DB_HOST=127.0.0.1",
        "DB_PORT=3306",
        "DB_DATABASE=laravel",
        "DB_USERNAME=root",
        "DB_PASSWORD=",
    ];
    if database == "sqlite" {
        let environment = fs::read_to_string(&files[0]).unwrap_or_default();
        // If database options aren't commented, comment them for SQLite...
        if !environment.contains("# DB_HOST=127.0.0.1") {
            for file in &files {
                replace_lines(file, |line| defaults.contains(&line).then(|| format!("# {line}")));
            }
        }
        return;
    }

    // Any commented database configuration options should be uncommented when not on SQLite...
    let port = match database {
        "pgsql" => "5432",
        "sqlsrv" => "1433",
        _ => "3306",
    };
    let database_name = name.to_lowercase().replace('-', "_");
    for file in &files {
        replace_lines(file, |line| {
            let line = line
                .strip_prefix("# ")
                .filter(|line| defaults.contains(line))
                .unwrap_or(line);
            Some(match line {
                "DB_PORT=3306" => format!("DB_PORT={port}"),
                "DB_DATABASE=laravel" => format!("DB_DATABASE={database_name}"),
                line => line.to_owned(),
            })
        });
    }
}

/// Whether Herd or Valet serves the application's parent directory.
fn is_parked_on_herd_or_valet(directory: &Path) -> bool {
    let Some(paths) = herd_or_valet("paths") else {
        return false;
    };
    let Ok(paths) = serde_json::from_str::<Vec<String>>(&paths) else {
        return false;
    };
    let Some(parent) = directory.parent().map(|parent| parent.to_string_lossy().into_owned()) else {
        return false;
    };
    let separated = format!("{parent}{}", std::path::MAIN_SEPARATOR);
    paths.iter().any(|path| *path == parent || *path == separated)
}

/// The application's URL: `http://<name>.test` when Herd or Valet serves it, and otherwise the
/// development server's.
fn app_url(name: &str, parked: bool) -> String {
    if !parked {
        return "http://localhost:8000".to_owned();
    }
    let tld = herd_or_valet("tld").unwrap_or_else(|| "test".to_owned());
    let hostname = format!("{}.{tld}", name.to_lowercase());
    use std::net::ToSocketAddrs;
    match (hostname.as_str(), 80).to_socket_addrs() {
        Ok(_) => format!("http://{hostname}"),
        Err(_) => "http://localhost".to_owned(),
    }
}

/// Run `herd <command> -v`, or Valet's when Herd isn't installed.
fn herd_or_valet(subcommand: &str) -> Option<String> {
    ["herd", "valet"].into_iter().find_map(|tool| {
        let output = Command::new(run::program(tool))
            .args([subcommand, "-v"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    })
}

fn command(program: &str, arguments: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    command
}

/// A command line from `composer.json`, run by the shell.
fn shell(command_line: &str) -> Command {
    #[cfg(windows)]
    return command("cmd", &["/d", "/c", command_line]);
    #[cfg(not(windows))]
    command("sh", &["-c", command_line])
}

/// Run `command`, showing its output only when it fails.
fn succeed(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command.output().with_context(|| format!("couldn't run `{program}`"))?;
    if !output.status.success() {
        let mut detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if detail.is_empty() {
            detail = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        }
        let arguments: Vec<_> = command.get_args().map(|argument| argument.to_string_lossy()).collect();
        bail!("`{program} {}` failed\n{detail}", arguments.join(" "));
    }
    Ok(())
}

/// A step the installation continues past when it fails, as laravel/installer does.
fn optional<T>(result: Result<T>) -> Option<T> {
    result.map_err(|error| style::warn(format!("{error:#}"))).ok()
}

/// Rewrite each line of `file` that `replace` returns a new line for.
fn replace_lines(file: &Path, replace: impl Fn(&str) -> Option<String>) {
    let Ok(contents) = fs::read_to_string(file) else {
        return;
    };
    let mut updated: String = contents
        .lines()
        .map(|line| replace(line).unwrap_or_else(|| line.to_owned()))
        .collect::<Vec<_>>()
        .join("\n");
    if contents.ends_with('\n') {
        updated.push('\n');
    }
    let _ = fs::write(file, updated);
}

/// Every file under `directory`.
fn files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() { files(&path) } else { vec![path] }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn boost_rows_summarize_what_boost_set_up() {
        let config = json!({
            "agents": ["claude_code", "cursor", "new_agent"],
            "guidelines": true,
            "mcp": true,
            "skills": ["a", "b"],
        });
        assert_eq!(
            boost_rows(&config).unwrap(),
            [
                ("Agents", "Claude Code, Cursor, New Agent".to_owned()),
                ("Installed", "Guidelines, 2 skills, MCP server".to_owned()),
            ]
        );
    }

    #[test]
    fn boost_rows_say_when_no_agents_were_found_and_skip_an_empty_row() {
        let config = json!({ "agents": [], "guidelines": false });
        assert_eq!(boost_rows(&config).unwrap(), [("Agents", "None found".to_owned())]);
    }

    #[test]
    fn boost_rows_are_hidden_when_agents_arent_a_list_of_names() {
        assert_eq!(boost_rows(&json!({ "guidelines": true })), None);
        assert_eq!(boost_rows(&json!({ "agents": "claude_code" })), None);
        assert_eq!(boost_rows(&json!({ "agents": [{ "name": "claude_code" }] })), None);
    }
}
