//! The menu that `rsail` opens on its own in a terminal. Every choice becomes the arguments of the
//! command it stands for, so the menu does nothing the command line can't.

use std::ffi::OsString;

use anyhow::{Result, bail};

use crate::project::Project;
use crate::{prompt, run, style, update};

/// What a row of the menu does.
#[derive(Clone, PartialEq, Eq)]
enum Choice {
    /// Run `rsail` with these arguments.
    Run(&'static [&'static str]),
    Docker,
    Application,
    Exit,
}

type Row = (Choice, &'static str, &'static str);

const START_DEV: Row = (Choice::Run(&["dev"]), "Start the development server", "rsail dev");
const APPLICATION: Row = (Choice::Application, "Run an application command", "rsail <COMMAND>");
const DOCKER: Row = (Choice::Docker, "Manage Docker services", "rsail docker");
const DOCKER_INSTALL: Row = (
    Choice::Run(&["docker", "install"]),
    "Set up Docker services",
    "rsail docker install",
);
const NEW: Row = (Choice::Run(&["new"]), "Create a Laravel application", "rsail new");
const POSTBOX: Row = (
    Choice::Run(&["postbox"]),
    "Start Postbox, a local inbox",
    "rsail postbox",
);
const HELP: Row = (Choice::Run(&["--help"]), "Show every command", "rsail --help");
const UPDATE: Row = (Choice::Run(&["update"]), "Check for updates", "rsail update");
const EXIT: Row = (Choice::Exit, "Exit", "");

const DOCKER_MENU: [Row; 6] = [
    (Choice::Run(&["docker", "up", "-d"]), "Start", "rsail docker up -d"),
    (Choice::Run(&["docker", "stop"]), "Stop", "rsail docker stop"),
    (
        Choice::Run(&["docker", "status"]),
        "Show their status",
        "rsail docker status",
    ),
    (
        Choice::Run(&["docker", "logs", "-f"]),
        "Follow their logs",
        "rsail docker logs -f",
    ),
    (Choice::Run(&["docker", "add"]), "Add a service", "rsail docker add"),
    (Choice::Exit, "Back", ""),
];

/// Ask what to do. Returns the arguments to run `rsail` with, or nothing to leave.
pub fn open() -> Result<Option<Vec<OsString>>> {
    let project = Project::find(&std::env::current_dir()?).ok();
    style::intro(&title(project.as_ref()), true);
    update::check(true)?;

    let rows = rows(project.as_ref());
    loop {
        match (
            prompt::select("What would you like to do?", &rows, rows[0].0.clone())?,
            &project,
        ) {
            (Choice::Run(args), _) => return Ok(Some(chosen(args.iter().map(|arg| (*arg).to_owned()).collect()))),
            (Choice::Docker, _) => {
                let choice = prompt::select(
                    "What should happen to the Docker services?",
                    &DOCKER_MENU,
                    DOCKER_MENU[0].0.clone(),
                )?;
                if let Choice::Run(args) = choice {
                    return Ok(Some(chosen(args.iter().map(|arg| (*arg).to_owned()).collect())));
                }
            }
            (Choice::Application, Some(project)) => return application_command(project).map(Some),
            (Choice::Application | Choice::Exit, _) => return Ok(None),
        }
    }
}

fn title(project: Option<&Project>) -> String {
    let Some(project) = project else {
        return "What's next?".to_owned();
    };
    let language = match project {
        Project::Rust(_) => "Rust",
        Project::Go(_) => "Go",
        Project::Php(_) => "PHP",
    };
    let name = project.root().file_name().unwrap_or_default().to_string_lossy();
    format!("{name} ({language})")
}

/// The choices that make sense here: an application's own come first inside one.
fn rows(project: Option<&Project>) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(project) = project {
        rows.extend([START_DEV, APPLICATION]);
        if let Project::Rust(root) = project {
            let is_set_up = root.join("compose.yaml").exists();
            rows.push(if is_set_up { DOCKER } else { DOCKER_INSTALL });
        }
    }
    rows.extend([NEW, POSTBOX, HELP, UPDATE, EXIT]);
    rows
}

/// Pick one of the application's own commands, and its arguments.
fn application_command(project: &Project) -> Result<Vec<OsString>> {
    let commands = parse_commands(&run::list(project)?);
    if commands.is_empty() {
        bail!("couldn't read the application's commands; list them with `rsail list`");
    }
    let rows: Vec<(&str, &str, &str)> = commands
        .iter()
        .map(|(name, description)| (name.as_str(), name.as_str(), description.as_str()))
        .collect();
    let name = prompt::search("Which command? Type to search", &rows)?;
    let arguments = prompt::optional_text(
        &format!("Any arguments for `{name}`?"),
        "Press Enter for none, or try --help",
        |arguments| {
            split(arguments)
                .map(drop)
                .ok_or_else(|| "A quote isn't closed.".to_owned())
        },
    )?;

    // These would otherwise run rsail's own command of that name.
    let is_reserved = ["new", "dev", "docker", "postbox", "update"].contains(&name);
    let mut args: Vec<String> = is_reserved.then(|| "--".to_owned()).into_iter().collect();
    args.push(name.to_owned());
    args.extend(split(&arguments).unwrap_or_default());
    Ok(chosen(args))
}

/// Show the command that was chosen, so it can be typed next time.
fn chosen(args: Vec<String>) -> Vec<OsString> {
    let shown: Vec<String> = args.iter().map(|arg| quote(arg)).collect();
    style::info(format!("Running `rsail {}`", shown.join(" ")));
    args.into_iter().map(OsString::from).collect()
}

fn quote(arg: &str) -> String {
    let is_plain = |character: char| character.is_alphanumeric() || "-_=:/.,@%+".contains(character);
    if !arg.is_empty() && arg.chars().all(is_plain) {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

/// Split typed arguments on spaces, keeping quoted ones whole. `None` when a quote isn't closed.
fn split(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut open = None;
    for character in text.chars() {
        match open {
            Some(quote) if character == quote => open = None,
            Some(_) => word.get_or_insert_default().push(character),
            None if character == '\'' || character == '"' => {
                open = Some(character);
                word.get_or_insert_default();
            }
            None if character.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(character),
        }
    }
    words.extend(word);
    open.is_none().then_some(words)
}

/// The names and descriptions in an application's `list`, which looks the same in every language:
/// commands are indented by two spaces below a `Commands:` heading, and their groups by one.
fn parse_commands(list: &str) -> Vec<(String, String)> {
    list.lines()
        .skip_while(|line| !line.to_lowercase().ends_with("commands:"))
        .skip(1)
        .filter_map(|line| line.strip_prefix("  ").filter(|line| !line.starts_with(' ')))
        .filter_map(|line| {
            let (name, description) = line.split_once(' ').unwrap_or((line, ""));
            (!name.is_empty() && !["help", "list", "completion"].contains(&name))
                .then(|| (name.to_owned(), description.trim().to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_commands_an_application_lists() {
        let list = "Laravel for Rust 0.3.0\n\nOptions:\n  -h, --help  Print help\n\nCommands:\n  help     Display help\n  \
                    migrate  Run the pending migrations\n\n cache\n  cache:clear  Clear the application cache\n";
        assert_eq!(
            parse_commands(list),
            [
                ("migrate".to_owned(), "Run the pending migrations".to_owned()),
                ("cache:clear".to_owned(), "Clear the application cache".to_owned()),
            ]
        );
        assert!(parse_commands("something else").is_empty());
    }

    #[test]
    fn splits_arguments_like_a_shell() {
        assert_eq!(split("  a --b=c  ").unwrap(), ["a", "--b=c"]);
        assert_eq!(
            split(r#"--name="two words" '' x"#).unwrap(),
            ["--name=two words", "", "x"]
        );
        assert!(split("").unwrap().is_empty());
        assert_eq!(split("'open"), None);
    }

    #[test]
    fn quotes_only_what_a_shell_would_split() {
        assert_eq!(quote("--step=1"), "--step=1");
        assert_eq!(quote("it's here"), r"'it'\''s here'");
        assert_eq!(quote(""), "''");
    }
}
