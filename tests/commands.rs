use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use tempfile::TempDir;

fn laravel(directory: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rsail"));
    command.current_dir(directory);
    command
}

fn successful(output: Output) -> Output {
    assert!(output.status.success(), "{output:?}");
    output
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// An application binary that echoes its arguments, fails on `fail`, and echoes stdin on `stdin`.
const RUST_MAIN: &str = r#"
fn main() {
    let unused = 1;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "fail") {
        eprintln!("application diagnostic");
        std::process::exit(37);
    }
    if args.first().is_some_and(|arg| arg == "stdin") {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        print!("{line}");
    } else {
        for arg in args { println!("{arg:?}"); }
    }
}
"#;

/// A stand-in for github.com: a local HTTP server and the files it serves, which `site` holds.
struct GitHub {
    root: TempDir,
    url: String,
}

impl GitHub {
    /// Serve `site/<path>` with 200 and `site/<path>.redirect` as a 302 to the URL inside it.
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let site = root.path().join("site");
        fs::create_dir(&site).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                let path = site.join(request.split(' ').nth(1).unwrap().trim_start_matches('/'));
                let redirect = path.with_file_name(format!("{}.redirect", path.file_name().unwrap().display()));
                let (head, body) = if path.is_file() {
                    ("200 OK".to_owned(), fs::read(&path).unwrap())
                } else if let Ok(location) = fs::read_to_string(&redirect) {
                    (format!("302 Found\r\nLocation: {location}"), Vec::new())
                } else {
                    ("404 Not Found".to_owned(), Vec::new())
                };
                let head = format!(
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        Self { root, url }
    }

    fn path(&self) -> &Path {
        self.root.path()
    }

    /// Publish `files` as `repository`'s latest release, tagged `tag`, the way GitHub archives tags.
    fn release(&self, repository: &str, tag: &str, files: &[(&str, &str)]) {
        let name = repository.rsplit('/').next().unwrap();
        let staging = self.path().join("staging");
        let directory = format!("{name}-{}", tag.trim_start_matches('v'));
        for (path, contents) in files {
            write(&staging.join(&directory).join(path), contents);
        }
        let repository = self.path().join("site").join(repository);
        let archive = repository.join(format!("archive/refs/tags/{tag}.tar.gz"));
        fs::create_dir_all(archive.parent().unwrap()).unwrap();
        successful(
            Command::new("tar")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(&staging)
                .arg(&directory)
                .output()
                .unwrap(),
        );
        self.redirect_latest(&repository, &format!("releases/tag/{tag}"));
    }

    /// Redirect `releases/latest` under the site's `repository` directory to `location` beside it.
    fn redirect_latest(&self, repository: &Path, location: &str) {
        let relative = repository.strip_prefix(self.path().join("site")).unwrap();
        let url = format!("{}/{}/{location}", self.url, relative.display());
        write(&repository.join("releases/latest.redirect"), &url);
    }
}

/// GitHub with a release of the Rust starter app, which depends on a local `laravel-rust` by path.
fn github() -> GitHub {
    let github = GitHub::new();
    let framework = github.path().join("framework");
    write(
        &framework.join("Cargo.toml"),
        "[package]\nname = \"laravel-rust\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&framework.join("src/lib.rs"), "");
    github.release(
        "laravel/rust",
        "v0.2.0",
        &[
            ("Cargo.toml", &rust_manifest(&framework)),
            ("src/lib.rs", ""),
            ("src/main.rs", RUST_MAIN),
            (".env.example", "APP_NAME=Example\nAPP_KEY=\nREVERB_APP_KEY=\n"),
        ],
    );
    github
}

fn rust_manifest(framework: &Path) -> String {
    format!(
        "[package]\nname = \"starter\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [lib]\nname = \"app\"\n\n\
         [dependencies]\nlaravel-rust = {{ path = {:?}, features = [] }}\n",
        framework.display().to_string()
    )
}

/// `rsail new` against `github`, with a fake `npm` and a temporary home directory.
fn new_command(github: &GitHub, parent: &Path) -> Command {
    let bin = github.path().join("bin");
    write(&bin.join("npm"), "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(bin.join("npm"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .unwrap();
    let mut command = laravel(parent);
    command
        .arg("new")
        .env("LARAVEL_CLI_REPOSITORIES", &github.url)
        .env("LARAVEL_CLI_NEW_INSTALL_URL", "")
        .env("HOME", github.path().join("home"))
        .env("PATH", path);
    command
}

fn created_app(github: &GitHub) -> PathBuf {
    let parent = github.path().join("projects with spaces");
    fs::create_dir(&parent).unwrap();
    successful(
        new_command(github, &parent)
            .args(["my-app", "--rust"])
            .output()
            .unwrap(),
    );
    parent.join("my-app")
}

#[test]
fn creates_rust_applications_from_the_starter_apps_latest_release() {
    let github = github();
    let parent = github.path().join("projects with spaces");
    fs::create_dir(&parent).unwrap();
    let output = successful(
        new_command(&github, &parent)
            .args(["my-app", "--rust"])
            .output()
            .unwrap(),
    );
    let app = parent.join("my-app");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<_> = stderr.lines().collect();
    assert_eq!(lines.len(), 15, "{stderr}");
    for (line, step) in lines.iter().zip([
        "Starter app downloaded  ",
        "npm dependencies installed  ",
        "Application compiled  ",
    ]) {
        assert!(line.starts_with(step) && line.ends_with('s'), "{stderr}");
    }
    assert_eq!(
        lines[3..].join("\n"),
        "Application ready\n\n\
         You can start your local development using:\n\n\
         1. cd my-app\n2. rsail migrate\n3. rsail dev\n\n\
         New to Laravel? Check out the documentation:\nhttps://laravel.com/rust/docs\n\n\
         Build something amazing!"
    );

    // Only the package name changes; the release's dependencies stay as they are...
    let framework = github.path().join("framework");
    assert_eq!(
        fs::read_to_string(app.join("Cargo.toml")).unwrap(),
        rust_manifest(&framework).replace("\"starter\"", "\"my-app\"")
    );
    assert!(app.join("src/main.rs").is_file());
    assert!(!github.path().join("home/.laravel/sources").exists());

    let env = fs::read_to_string(app.join(".env")).unwrap();
    let key = env.lines().nth(1).unwrap().strip_prefix("APP_KEY=base64:").unwrap();
    use base64::Engine;
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(key).unwrap().len(), 32);
    assert_eq!(
        [env.lines().next(), env.lines().nth(2)],
        [Some("APP_NAME=Example"), Some("REVERB_APP_KEY=")]
    );
    assert!(
        !app.join(".git").exists(),
        "no Git repository, and no history from the starter app"
    );
}

#[test]
fn creates_go_applications_from_the_starter_apps_latest_release() {
    let github = GitHub::new();
    let framework = github.path().join("framework");
    write(&framework.join("go.mod"), "module go.laravel.com\n\ngo 1.22\n");
    write(&framework.join("laravel.go"), "package laravel\n");
    let manifest = format!(
        "module app\n\ngo 1.22\n\nrequire go.laravel.com v0.1.0\n\nreplace go.laravel.com => {}\n",
        framework.display()
    );
    github.release(
        "laravel/go",
        "v0.1.0",
        &[
            ("go.mod", &manifest),
            (
                "main.go",
                "package main\n\nimport _ \"go.laravel.com\"\n\nfunc main() {}\n",
            ),
            (".env.example", "APP_KEY=\n"),
        ],
    );

    // A fake `go` records `go get` and hands everything else to the real Go...
    let go = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join("go"))
        .find(|go| go.is_file())
        .unwrap();
    let gets = github.path().join("go-get.log");
    write(
        &github.path().join("bin/go"),
        &format!("#!/bin/sh\nif [ \"$1\" = get ]; then echo \"$PWD $*\" >> {gets:?}; exit 0; fi\nexec {go:?} \"$@\"\n"),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(github.path().join("bin/go"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let output = successful(
        new_command(&github, github.path())
            .args(["my-app", "--go"])
            .output()
            .unwrap(),
    );
    let app = github.path().join("my-app");
    assert!(String::from_utf8_lossy(&output.stderr).contains("https://laravel.com/go/docs"));

    // The application gets the newest framework release compatible with the starter's...
    assert_eq!(
        fs::read_to_string(&gets).unwrap(),
        format!("{} get go.laravel.com@v0.1\n", app.display())
    );
    assert_eq!(fs::read_to_string(app.join("go.mod")).unwrap(), manifest);
    assert!(app.join("app").is_file(), "the application is compiled");
    assert!(!app.join(".git").exists(), "no Git repository");
    assert!(
        fs::read_to_string(app.join(".env"))
            .unwrap()
            .starts_with("APP_KEY=base64:")
    );
}

#[test]
fn new_explains_starter_apps_without_a_release() {
    let github = GitHub::new();
    let parent = github.path();
    let go = github.path().join("site/laravel/go");

    // GitHub sends `releases/latest` to the release list when only prereleases or drafts exist...
    github.redirect_latest(&go, "releases");
    let output = new_command(&github, parent).args(["my-app", "--go"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).lines().last(),
        Some(format!("`{}/laravel/go` has no stable release yet", github.url).as_str())
    );
    assert!(!parent.join("my-app").exists());

    let output = new_command(&github, parent)
        .args(["my-app", "--rust"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).lines().last(),
        Some(format!("couldn't find `{}/laravel/rust` (HTTP 404)", github.url).as_str())
    );

    // A release whose archive is missing leaves no partial application behind...
    github.redirect_latest(&go, "releases/tag/v0.1.0");
    let output = new_command(&github, parent).args(["my-app", "--go"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!(
            "couldn't download `{}/laravel/go/archive/refs/tags/v0.1.0.tar.gz`",
            github.url
        )),
        "{stderr}"
    );
    assert!(!parent.join("my-app").exists());
}

#[test]
fn new_refuses_existing_directories_and_unsafe_names_and_needs_a_language_without_a_terminal() {
    let github = github();
    let parent = github.path();
    fs::create_dir(parent.join("existing")).unwrap();
    fs::write(parent.join("existing/keep"), "unchanged").unwrap();
    let output = new_command(&github, parent)
        .args(["existing", "--rust"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(parent.join("existing/keep")).unwrap(), "unchanged");

    assert!(
        !new_command(&github, parent)
            .args(["../escape", "--rust"])
            .status()
            .unwrap()
            .success()
    );
    assert!(!parent.parent().unwrap().join("escape").exists());

    let output = new_command(&github, parent)
        .arg("my-app")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"choose a language with `--php`, `--rust`, or `--go`\n");

    let output = new_command(&github, parent)
        .args(["my-app", "--rust", "--react"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        output.stderr,
        b"the `--react` option only applies to PHP applications\n"
    );
    assert!(!parent.join("my-app").exists());

    let output = new_command(&github, parent)
        .args(["my-app", "--rust", "--go"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output
            .stderr
            .starts_with(b"argument `--rust` can't be used with `--go`\n"),
        "{output:?}"
    );
    assert!(!parent.join("my-app").exists());

    let output = new_command(&github, parent)
        .args(["my-app", "--database", "sqlite", "--database", "mysql"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output
            .stderr
            .starts_with(b"argument `--database` can't be used multiple times\n"),
        "{output:?}"
    );
}

#[test]
fn runs_rust_commands_from_subdirectories_without_cargo_output() {
    let github = github();
    let app = created_app(&github);
    fs::create_dir(app.join("src/nested")).unwrap();
    let output = successful(
        laravel(&app.join("src/nested"))
            .args(["route:list", "--json", "a b", "", "--", "-q"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "\"route:list\"\n\"--json\"\n\"a b\"\n\"\"\n\"--\"\n\"-q\"\n"
    );
    assert!(output.stderr.is_empty(), "warnings stay hidden: {output:?}");

    let output = successful(laravel(&app).args(["--", "dev", "--help"]).output().unwrap());
    assert_eq!(output.stdout, b"\"dev\"\n\"--help\"\n");

    let output = laravel(&app).arg("fail").output().unwrap();
    assert_eq!(output.status.code(), Some(37));
    assert_eq!(output.stderr, b"application diagnostic\n");

    let mut child = laravel(&app)
        .arg("stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(b"interactive input\n").unwrap();
    assert_eq!(
        successful(child.wait_with_output().unwrap()).stdout,
        b"interactive input\n"
    );

    fs::write(
        app.join("src/main.rs"),
        "fn main() { let unused = 1; let _: u8 = \"broken\"; }",
    )
    .unwrap();
    let output = laravel(&app).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(101));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("error[E0308]"), "{error}");
    assert!(!error.contains("warning"), "{error}");
    assert!(!error.contains("Compiling "), "{error}");
}

#[test]
fn runs_rust_commands_when_cargo_reports_a_noncanonical_manifest_path() {
    let root = TempDir::new().unwrap();
    let framework = root.path().join("framework");
    write(
        &framework.join("Cargo.toml"),
        "[package]\nname = \"laravel-rust\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&framework.join("src/lib.rs"), "");

    let app = root.path().join("app");
    let manifest = app.join("Cargo.toml");
    write(&manifest, &rust_manifest(&framework));
    write(&app.join("src/lib.rs"), "");
    write(&app.join("src/main.rs"), RUST_MAIN);

    #[cfg(unix)]
    {
        // Cargo retains the symlink on Unix; on Windows its ordinary path omits the verbatim prefix...
        let target = app.join("App.toml");
        fs::rename(&manifest, &target).unwrap();
        std::os::unix::fs::symlink(&target, &manifest).unwrap();
    }

    let output = successful(laravel(&app).arg("route:list").output().unwrap());
    assert_eq!(output.stdout, b"\"route:list\"\n");
}

#[test]
fn runs_go_commands_with_the_application_exit_status() {
    let root = TempDir::new().unwrap();
    let app = root.path().join("app");
    write(
        &app.join("go.mod"),
        "module app\n\ngo 1.22\n\nrequire go.laravel.com v0.1.0\n\nreplace go.laravel.com => ./framework\n",
    );
    write(&app.join("framework/go.mod"), "module go.laravel.com\n\ngo 1.22\n");
    write(&app.join("framework/laravel.go"), "package laravel\n");
    write(
        &app.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t_ \"go.laravel.com\"\n)\n\nfunc main() {\n\tfor _, arg := range os.Args[1:] {\n\t\tfmt.Println(arg)\n\t}\n\tif len(os.Args) > 1 && os.Args[1] == \"fail\" {\n\t\tos.Exit(37)\n\t}\n}\n",
    );
    let output = successful(
        laravel(&app.join("framework"))
            .args(["route:list", "--json"])
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"route:list\n--json\n");
    assert!(output.stderr.is_empty(), "{output:?}");

    let output = laravel(&app).arg("fail").output().unwrap();
    assert_eq!(output.status.code(), Some(37));
    assert!(
        output.stderr.is_empty(),
        "no `exit status` line from `go run`: {output:?}"
    );

    fs::write(app.join("main.go"), "package main\n\nfunc main() { broken }\n").unwrap();
    let output = laravel(&app).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("broken"), "{output:?}");
}

#[cfg(unix)]
#[test]
fn finds_go_installed_by_the_cli_before_it_is_on_path() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let go = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join("go"))
        .find(|go| go.is_file())
        .unwrap();
    let path = std::env::join_paths(
        std::env::split_paths(&std::env::var_os("PATH").unwrap()).filter(|directory| !directory.join("go").is_file()),
    )
    .unwrap();

    // Without a terminal to ask in, a missing Go fails the way it always has...
    let output = laravel(root.path())
        .args(["new", "my-app", "--go"])
        .env("HOME", &home)
        .env("PATH", &path)
        .env("LARAVEL_CLI_NEW_INSTALL_URL", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).lines().last(),
        Some("`go` isn't installed; install Go from https://go.dev/dl")
    );
    assert!(!root.path().join("my-app").exists());

    // ...and Go in `~/.laravel/go` builds and runs commands before a new terminal puts it on `PATH`.
    fs::create_dir_all(home.join(".laravel")).unwrap();
    std::os::unix::fs::symlink(go.parent().unwrap().parent().unwrap(), home.join(".laravel/go")).unwrap();
    let app = root.path().join("app");
    write(
        &app.join("go.mod"),
        "module app\n\ngo 1.22\n\nrequire go.laravel.com v0.1.0\n\nreplace go.laravel.com => ./framework\n",
    );
    write(&app.join("framework/go.mod"), "module go.laravel.com\n\ngo 1.22\n");
    write(&app.join("framework/laravel.go"), "package laravel\n");
    write(
        &app.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t_ \"go.laravel.com\"\n)\n\nfunc main() { fmt.Println(os.Args[1:]) }\n",
    );
    let output = successful(
        laravel(&app)
            .arg("route:list")
            .env("HOME", &home)
            .env("PATH", &path)
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"[route:list]\n");
}

#[test]
fn runs_php_commands_through_artisan() {
    let root = TempDir::new().unwrap();
    let app = root.path().join("app");
    write(
        &app.join("composer.json"),
        r#"{"require": {"php": "^8.2", "laravel/framework": "^12.0"}}"#,
    );
    write(
        &app.join("artisan"),
        "<?php\nforeach (array_slice($argv, 1) as $arg) { echo $arg, \"\\n\"; }\nexit($argv[1] === 'fail' ? 37 : 0);\n",
    );
    fs::create_dir_all(app.join("app/Models")).unwrap();
    let output = successful(
        laravel(&app.join("app/Models"))
            .args(["route:list", "--json"])
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"route:list\n--json\n");

    let output = laravel(&app).arg("fail").output().unwrap();
    assert_eq!(output.status.code(), Some(37));

    // An `artisan` file alone isn't a Laravel application...
    write(&app.join("composer.json"), r#"{"require": {"php": "^8.2"}}"#);
    let output = laravel(&app).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("no Laravel application found"));
}

#[cfg(unix)]
#[test]
fn forwards_non_unicode_arguments_without_loss() {
    use std::os::unix::ffi::OsStringExt;
    let github = github();
    let app = created_app(&github);
    let output = successful(
        laravel(&app)
            .arg(std::ffi::OsString::from_vec(vec![b'a', 0xff]))
            .output()
            .unwrap(),
    );
    assert_eq!(output.stdout, b"\"a\\xFF\"\n");
}

#[test]
fn rsail_alone_prints_help_without_a_terminal() {
    let root = TempDir::new().unwrap();
    let help = successful(laravel(root.path()).arg("--help").output().unwrap());
    let alone = successful(laravel(root.path()).output().unwrap());
    assert_eq!(alone.stdout, help.stdout);
}

#[test]
fn cli_help_works_outside_an_application() {
    let root = TempDir::new().unwrap();
    let version = successful(laravel(root.path()).arg("--version").output().unwrap());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout),
        format!("rsail-cli {} (Laravel CLI 0.5.5)\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(
        String::from_utf8(successful(laravel(root.path()).arg("--help").output().unwrap()).stdout)
            .unwrap()
            .contains("rsail route:list --json")
    );
    let output = laravel(root.path()).arg("route:list").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "no Laravel application found; run this command inside a Laravel application\n"
    );

    let output = laravel(root.path()).args(["new", "--rust"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "missing required argument `<NAME>`\n"
    );
}

#[test]
fn agents_get_one_line_of_json_instead_of_progress() {
    let github = github();
    let parent = github.path();
    let output = new_command(&github, parent)
        .args(["my-app", "--rust"])
        .env("AI_AGENT", "test-agent")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["success"], true);
    assert_eq!(result["name"], "my-app");
    assert_eq!(result["directory"], parent.join("my-app").display().to_string());

    let output = new_command(&github, parent)
        .args(["my-app", "--rust"])
        .env("AI_AGENT", "test-agent")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["success"], false);
    assert!(result["error"].as_str().unwrap().contains("already exists"), "{result}");
    assert!(std::path::Path::new(result["log"].as_str().unwrap()).is_file());
}

struct PingRequest {
    line: String,
    headers: HashMap<String, String>,
}

/// A local HTTP server that records each ping's request line and lowercased headers.
struct PingServer {
    url: String,
    requests: Arc<Mutex<Vec<PingRequest>>>,
}

impl PingServer {
    fn new(status: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/new-install", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(&stream);
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).unwrap() == 0 {
                    continue;
                }
                let mut headers = HashMap::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((name, value)) = trimmed.split_once(':') {
                        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
                    }
                }
                recorded.lock().unwrap().push(PingRequest {
                    line: request_line.trim().to_owned(),
                    headers,
                });
                let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self { url, requests }
    }

    fn take(&self) -> Vec<PingRequest> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

#[test]
fn new_pings_with_language_and_agent_headers_and_ignores_ping_failures() {
    let github = github();
    let ping = PingServer::new("200 OK");
    let parent = github.path();

    // Rust without an agent: sends User-Agent and X-Language, omits X-Agent.
    successful(
        new_command(&github, parent)
            .args(["rust-app", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
            .output()
            .unwrap(),
    );
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].line, "GET /new-install HTTP/1.1");
    assert_eq!(
        requests[0].headers.get("user-agent").map(String::as_str),
        Some("rsail-cli")
    );
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("rust"));
    assert_eq!(requests[0].headers.get("x-agent"), None);

    // Go under Claude Code: maps Claude to "Claude Code" and sends x-language: go.
    let _ = new_command(&github, parent)
        .args(["go-app", "--go"])
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .env("CLAUDECODE", "1")
        .output()
        .unwrap();
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers.get("user-agent").map(String::as_str),
        Some("rsail-cli")
    );
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("go"));
    assert_eq!(
        requests[0].headers.get("x-agent").map(String::as_str),
        Some("Claude Code")
    );

    // PHP under Cursor: fake php/composer so ask() succeeds and ping runs before composer create-project.
    let php_bin = github.path().join("php-bin");
    write(
        &php_bin.join("php"),
        "#!/bin/sh\nprintf 'ctype\\nfilter\\nhash\\nmbstring\\nopenssl\\nsession\\ntokenizer\\n'\n",
    );
    write(&php_bin.join("composer"), "#!/bin/sh\nexit 0\n");
    write(&php_bin.join("npm"), "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for tool in ["php", "composer", "npm"] {
            fs::set_permissions(php_bin.join(tool), fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let php_path = std::env::join_paths(
        std::iter::once(php_bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .unwrap();
    let _ = new_command(&github, parent)
        .args(["php-app", "--php"])
        .env("PATH", php_path)
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .env("CURSOR_AGENT", "1")
        .output()
        .unwrap();
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers.get("user-agent").map(String::as_str),
        Some("rsail-cli")
    );
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("php"));
    assert_eq!(requests[0].headers.get("x-agent").map(String::as_str), Some("Cursor"));

    // Unknown AI_AGENT enables agent mode without sending X-Agent.
    successful(
        new_command(&github, parent)
            .args(["agent-app", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
            .env("AI_AGENT", "test-agent")
            .output()
            .unwrap(),
    );
    let requests = ping.take();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].headers.get("x-language").map(String::as_str), Some("rust"));
    assert_eq!(requests[0].headers.get("x-agent"), None);

    // Failures before creation don't send a ping.
    let existing = new_command(&github, parent)
        .args(["rust-app", "--rust"])
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .output()
        .unwrap();
    assert!(!existing.status.success());
    let no_language = new_command(&github, parent)
        .arg("other-app")
        .env("LARAVEL_CLI_NEW_INSTALL_URL", &ping.url)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!no_language.status.success());
    assert!(ping.take().is_empty());

    // A failing or unreachable ping endpoint never breaks `rsail new`.
    let failing = PingServer::new("500 Internal Server Error");
    successful(
        new_command(&github, parent)
            .args(["rust-500", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &failing.url)
            .output()
            .unwrap(),
    );
    assert_eq!(failing.take().len(), 1);

    let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_url = format!("http://{}/new-install", closed_listener.local_addr().unwrap());
    drop(closed_listener);
    successful(
        new_command(&github, parent)
            .args(["rust-offline", "--rust"])
            .env("LARAVEL_CLI_NEW_INSTALL_URL", &closed_url)
            .output()
            .unwrap(),
    );
}

/// `rsail docker` with `args` in `directory`, expecting one JSON object on stdout.
fn docker_json(directory: &Path, args: &[&str]) -> (Option<i32>, serde_json::Value) {
    let output = laravel(directory)
        .arg("docker")
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    let json = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
    (output.status.code(), json)
}

const DOCKER_ENV: &str = "APP_NAME=Example\nDB_CONNECTION=sqlite\n# REDIS_URL=redis://example\nCACHE_STORE=database\n";

#[test]
fn docker_resolves_flags_prefixes_and_none_and_writes_nothing_on_a_dry_run() {
    let root = TempDir::new().unwrap();
    write(&root.path().join(".env"), DOCKER_ENV);
    let (code, result) = docker_json(
        root.path(),
        &[
            "install",
            "--db",
            "post",
            "--s3",
            "mini",
            "--cache",
            "none",
            "--with",
            "mailpit",
            "--dry-run",
        ],
    );
    assert_eq!(code, Some(0), "{result}");
    assert_eq!(result["ok"], true);
    assert_eq!(result["dry_run"], true);
    assert_eq!(result["compose_written"], false);
    let ids: Vec<_> = result["services"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].clone())
        .collect();
    assert_eq!(ids, ["postgres", "minio", "mailpit"]);
    assert_eq!(result["env"]["applied"], false);
    let changes = &result["env"]["files"][0]["changes"];
    assert_eq!(changes[0]["key"], "DB_CONNECTION");
    assert_eq!(changes[0]["old"], "sqlite");
    assert_eq!(changes[0]["new"], "postgres");
    assert_eq!(changes[1]["key"], "DATABASE_URL");
    assert_eq!(changes[1]["old"], serde_json::Value::Null);
    assert_eq!(result["next_command"], "rsail docker up -d");
    assert!(!root.path().join("compose.yaml").exists());
    assert_eq!(fs::read_to_string(root.path().join(".env")).unwrap(), DOCKER_ENV);
}

#[test]
fn docker_refuses_conflicts_unknown_and_ambiguous_services_as_json() {
    let root = TempDir::new().unwrap();
    for (args, error) in [
        (&["install", "--with", "postgres,mysql"][..], "pick only one database"),
        (
            &["install", "--db", "postgres", "--db", "mysql"][..],
            "can't be used multiple times",
        ),
        (&["install", "--s3", "x"][..], "unknown --s3 `x`"),
        (&["install", "--with", "m"][..], "ambiguous"),
        (&["install", "--tools", "adminer"][..], "adminer needs a database"),
        (&["install"][..], "no terminal to pick services in"),
        (&["add", "redis"][..], "run `rsail docker install` first"),
    ] {
        let (code, result) = docker_json(root.path(), args);
        assert_eq!(code, Some(1), "{args:?}: {result}");
        assert_eq!(result.as_object().unwrap().len(), 2, "{result}");
        assert_eq!(result["ok"], false);
        assert!(result["error"].as_str().unwrap().contains(error), "{args:?}: {result}");
    }
    assert!(!root.path().join("compose.yaml").exists());
}

#[test]
fn docker_install_updates_env_files_only_with_yes() {
    let root = TempDir::new().unwrap();
    write(&root.path().join(".env"), DOCKER_ENV);
    write(&root.path().join(".env.example"), "APP_NAME=Example\n");

    // Without a terminal or `-y`, compose.yaml is written but the env files are left alone...
    let output = successful(
        laravel(root.path())
            .args(["docker", "install", "--db", "postgres", "--cache", "redis"])
            .output()
            .unwrap(),
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("rerun with `-y`"),
        "{output:?}"
    );
    assert_eq!(fs::read_to_string(root.path().join(".env")).unwrap(), DOCKER_ENV);
    let compose = fs::read_to_string(root.path().join("compose.yaml")).unwrap();
    assert!(
        compose.contains("# laravel-docker-services: postgres,redis\n"),
        "{compose}"
    );
    assert!(compose.contains("  postgres:\n    image: postgres:17-alpine\n"));

    let (code, result) = docker_json(root.path(), &["install", "--db", "postgres", "--cache", "redis"]);
    assert_eq!(code, Some(1));
    assert!(result["error"].as_str().unwrap().contains("--force"), "{result}");

    let (code, result) = docker_json(
        root.path(),
        &[
            "install",
            "--db",
            "postgres",
            "--cache",
            "redis",
            "--use-redis=cache",
            "--force",
            "-y",
        ],
    );
    assert_eq!(code, Some(0), "{result}");
    assert_eq!(result["env"]["applied"], true);
    assert_eq!(
        fs::read_to_string(root.path().join(".env")).unwrap(),
        "APP_NAME=Example\nDB_CONNECTION=postgres\nREDIS_URL=redis://127.0.0.1:6379\nCACHE_STORE=redis\n\n\
         # Added by rsail-cli\nDATABASE_URL=postgres://postgres:password@127.0.0.1:5432/laravel\n"
    );
    assert_eq!(
        fs::read_to_string(root.path().join(".env.example")).unwrap(),
        "APP_NAME=Example\n\n# Added by rsail-cli\nDB_CONNECTION=postgres\n\
         DATABASE_URL=postgres://postgres:password@127.0.0.1:5432/laravel\nREDIS_URL=redis://127.0.0.1:6379\n\
         CACHE_STORE=redis\n"
    );

    // `--no-env` leaves them alone even with nothing else to stop it...
    let (_, result) = docker_json(root.path(), &["install", "--search", "meili", "--force", "--no-env"]);
    assert_eq!(result["env"], serde_json::json!({ "skipped": true }));
}

#[test]
fn docker_add_and_status_read_the_rsail_header() {
    let root = TempDir::new().unwrap();
    write(
        &root.path().join("Cargo.toml"),
        "[package]\nname = \"example\"\n\n[dependencies]\nlaravel-rust = { version = \"0.3\", features = [\"database-postgres\"] }\n",
    );
    write(
        &root.path().join("compose.yaml"),
        "# Generated by rsail.\n# rsail-services: postgres\n\nservices:\n",
    );

    let (code, result) = docker_json(root.path(), &["status"]);
    assert_eq!(code, Some(0), "{result}");
    assert_eq!(result["installed"], serde_json::json!(["postgres"]));
    assert_eq!(result["missing_cargo_features"], serde_json::json!([]));

    let (code, result) = docker_json(root.path(), &["add", "meili", "--tools", "adminer", "-y"]);
    assert_eq!(code, Some(0), "{result}");
    assert_eq!(result["missing_cargo_features"], serde_json::json!(["search"]));
    let compose = fs::read_to_string(root.path().join("compose.yaml")).unwrap();
    assert!(
        compose.contains("# laravel-docker-services: postgres,meilisearch,adminer\n"),
        "{compose}"
    );
    assert!(compose.contains("ADMINER_DEFAULT_SERVER: postgres"));
    assert!(!compose.contains("rsail-services"));

    let (_, result) = docker_json(root.path(), &["list"]);
    assert_eq!(result["categories"].as_array().unwrap().len(), 7);
    assert_eq!(result["categories"][2]["flag"], "--s3");
}

#[test]
fn new_sets_up_docker_services_in_rust_applications() {
    let github = github();
    let parent = github.path();
    let output = new_command(&github, parent)
        .args(["my-app", "--docker=postgres,redis"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let app = parent.join("my-app");
    let compose = fs::read_to_string(app.join("compose.yaml")).unwrap();
    assert!(
        compose.contains("# laravel-docker-services: postgres,redis\n"),
        "{compose}"
    );
    assert!(compose.contains("name: my-app\n"));
    for file in [".env", ".env.example"] {
        let env = fs::read_to_string(app.join(file)).unwrap();
        assert!(env.contains("\nDATABASE_URL=postgres://"), "{file}: {env}");
        assert!(env.contains("\nREDIS_URL=redis://127.0.0.1:6379\n"), "{file}: {env}");
    }
    assert!(String::from_utf8_lossy(&output.stderr).contains("rsail docker up -d"));

    let output = new_command(&github, parent)
        .args(["other-app", "--go", "--docker"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("only applies to Rust applications"));

    let output = new_command(&github, parent)
        .args(["other-app", "--rust", "--docker=postgres,mysql"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("pick only one database"));
    assert!(!parent.join("other-app").exists());
}

/// A command whose `postbox` is only ever the one in `bin`.
fn with_postbox_in(directory: &Path, bin: &Path) -> Command {
    let mut command = laravel(directory);
    command.env("PATH", bin).env("HOME", bin).env_remove("CARGO_HOME");
    command
}

#[test]
fn postbox_runs_when_installed_and_explains_how_to_install_it_otherwise() {
    let root = TempDir::new().unwrap();
    let output = with_postbox_in(root.path(), root.path())
        .arg("postbox")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("trexrusty/postbox/main/install.sh | sh -s -- --program"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let program = root.path().join("postbox");
        write(&program, "#!/bin/sh\necho \"started $*\"\n");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let output = successful(
            with_postbox_in(root.path(), root.path())
                .args(["postbox", "--port", "9000"])
                .output()
                .unwrap(),
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), "started --port 9000\n");
    }
}

#[test]
fn docker_sets_up_postbox_as_a_program_or_a_container() {
    let root = TempDir::new().unwrap();
    let path = |file: &str| root.path().join(file);
    write(
        &path("Cargo.toml"),
        "[package]\nname = \"example\"\n\n[lib]\nname = \"app\"\n\n[dependencies]\nlaravel-rust = \"0.3\"\n",
    );
    write(&path(".env"), "MAIL_MAILER=log\nRESEND_API_KEY=\n");
    let install = |args: &[&str]| -> serde_json::Value {
        let output = with_postbox_in(root.path(), &path("bin"))
            .args(["docker", "install", "--json", "-y"])
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&successful(output).stdout).unwrap()
    };

    let result = install(&["--mail", "postbox-program"]);
    let notes = result["notes"].to_string();
    assert!(notes.contains("Postbox isn't installed"), "{result}");
    assert!(notes.contains("src/config/mail.rs"), "{result}");
    assert_eq!(result["start_commands"], serde_json::json!(["rsail postbox"]));
    assert_eq!(result["compose_written"], false);
    assert!(!path("compose.yaml").exists());
    assert_eq!(
        fs::read_to_string(path(".env")).unwrap(),
        "MAIL_MAILER=resend\nRESEND_API_KEY=re_local\n\n# Added by rsail-cli\nRESEND_BASE_URL=http://localhost:8026\n"
    );

    write(&path("src/config/mail.rs"), "env.get(\"RESEND_BASE_URL\")");
    let result = install(&["--with", "redis,postbox-program"]);
    assert!(!result["notes"].to_string().contains("src/config/mail.rs"), "{result}");
    assert_eq!(
        result["start_commands"],
        serde_json::json!(["rsail docker up -d", "rsail postbox"])
    );
    let compose = fs::read_to_string(path("compose.yaml")).unwrap();
    assert!(
        compose.contains("# laravel-docker-services: redis,postbox-program\n"),
        "{compose}"
    );
    assert!(!compose.contains("trexrusty/postbox"), "{compose}");

    let result = install(&["--mail", "postbox-program", "--force"]);
    assert_eq!(result["compose_written"], true);
    assert!(
        fs::read_to_string(path("compose.yaml"))
            .unwrap()
            .ends_with("services: {}\n")
    );

    let result = {
        let output = with_postbox_in(root.path(), &path("bin"))
            .args(["docker", "add", "postbox", "--json", "-y"])
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&successful(output).stdout).unwrap()
    };
    assert!(!result["notes"].to_string().contains("isn't installed"), "{result}");
    assert_eq!(result["start_commands"], serde_json::json!(["rsail docker up -d"]));
    let compose = fs::read_to_string(path("compose.yaml")).unwrap();
    assert!(compose.contains("# laravel-docker-services: postbox\n"), "{compose}");
    assert!(compose.contains("image: ghcr.io/trexrusty/postbox:latest"), "{compose}");
    assert!(compose.contains("\nvolumes:\n  postbox-data:\n"), "{compose}");
}

#[cfg(unix)]
#[test]
fn docker_up_updates_postbox_first_and_starts_without_a_connection() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    let path = |file: &str| root.path().join(file);
    // A fake Docker that records its arguments, and can't download anything...
    let docker = path("bin/docker");
    write(
        &docker,
        "#!/bin/sh\necho \"$*\" >> calls\ncase \"$*\" in *pull*--quiet*) exit 1;; esac\n",
    );
    fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| {
        let _ = fs::remove_file(path("calls"));
        let output = with_postbox_in(root.path(), &path("bin"))
            .env("PATH", format!("{}:/usr/bin:/bin", path("bin").display()))
            .arg("docker")
            .args(args)
            .output()
            .unwrap();
        let output = successful(output);

        (
            fs::read_to_string(path("calls")).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };

    write(
        &path("compose.yaml"),
        "services:\n  postbox:\n    image: ghcr.io/trexrusty/postbox:latest\n",
    );
    let (calls, warning) = run(&["up", "-d"]);
    assert_eq!(calls, "compose pull --quiet postbox\ncompose up -d\n");
    assert!(warning.contains("uses the one you have"), "{warning}");
    assert_eq!(run(&["up", "--pull", "never"]).0, "compose up --pull never\n");
    assert_eq!(run(&["ps"]).0, "compose ps\n");

    write(
        &path("compose.yaml"),
        "services:\n  redis:\n    image: redis:8-alpine\n",
    );
    assert_eq!(run(&["up", "-d"]).0, "compose up -d\n");
}

#[test]
fn docker_keeps_a_real_resend_key() {
    let root = TempDir::new().unwrap();
    write(&root.path().join(".env"), "MAIL_MAILER=log\nRESEND_API_KEY=re_real\n");

    let (code, result) = docker_json(root.path(), &["install", "--mail", "postbox", "-y"]);

    assert_eq!(code, Some(0), "{result}");
    assert!(
        result["notes"].to_string().contains("already has a Resend key"),
        "{result}"
    );
    let env = fs::read_to_string(root.path().join(".env")).unwrap();
    assert!(env.starts_with("MAIL_MAILER=log\nRESEND_API_KEY=re_real\n"), "{env}");
}
