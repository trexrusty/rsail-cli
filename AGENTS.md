# rsail-cli

This repository builds `rsail`, an unofficial fork of the Laravel CLI (laravel/cli) that adds `rsail docker`. Like upstream, it's a single compiled binary that creates Laravel applications (PHP, Rust, and Go) and runs their console commands. Users build it from source with `./install.sh`, which installs `rsail` into `~/.cargo/bin`; `./install.sh --as-laravel` also links `~/.laravel/bin/laravel` to it (keeping the official binary as `laravel.official`), and `--restore-laravel` undoes that.

The crate is `rsail-cli`, the binary is `rsail`, and it's written in Rust. It isn't published to crates.io.

**Branding:** this fork must not present itself as Laravel's. Don't use "Laravel CLI" as the product name, Laravel's logo or artwork, or anything that reports to laravel.com as the official CLI. Referring to Laravel to say what this is forked from or which apps it works with is fine. Keep the upstream copyright in LICENSE.md.

## What it does

- **`rsail new <name>`** asks which language to use (PHP, Rust, then Go), unless the user passes `--php`, `--rust`, or `--go`. Passing any PHP-only option, such as `--react` or `--database`, picks PHP.
    - **PHP** ([src/new/php.rs](src/new/php.rs)) is a port of laravel/installer's `NewCommand`. It asks the same questions, in the same order and under the same conditions, and runs the same installation steps through Composer, npm, Herd, and Valet. The Git and GitHub options, `--branch`, `--dev`, and pnpm/Bun/Yarn were left out on purpose; don't add them back. Only PHP asks about a database. When you change it, check the classic installer's source rather than writing from memory.
    - **Rust and Go** ([src/new/starter.rs](src/new/starter.rs)) download the latest stable release of the starter app (`laravel/rust` or `laravel/go`) over HTTPS, without Git credentials or a GitHub token. GitHub's `releases/latest` redirect names the tag, skipping drafts and prereleases, and the CLI extracts `archive/refs/tags/<tag>.tar.gz` with `curl` and `tar`. The starter's manifest already depends on the published framework (`laravel-rust` on crates.io, `go.laravel.com` on the Go module proxy), so the CLI only renames the Rust package. It then writes `.env` with a new key, runs `npm install`, and compiles the app. When Rust or Go is missing, [src/toolchain.rs](src/toolchain.rs) offers in a terminal to install it (rustup for Rust, go.dev's checksummed archive into `~/.laravel/go` for Go), and every `cargo`, `go`, and `npm` the CLI runs also searches `~/.cargo/bin` and `~/.laravel/go/bin`, so a toolchain installed moments ago works before a new terminal. It never initializes a Git repository, for any language. A starter without a stable release fails with an error saying so.
    - Every language finishes with a boxed "Application ready" callout listing the next steps and a docs link (`https://laravel.com/{php,rust,go}/docs`). The box is a deliberate exception to the console style used everywhere else.
- **`rsail <command>`** inside an application ([src/project.rs](src/project.rs), [src/run.rs](src/run.rs)) finds the nearest application at or above the working directory and runs the command there:
    - In a Rust app (lib named `app` that depends on `laravel-rust`), it runs `cargo build` with Cargo's output captured, then execs the built binary. Compiler output appears only when the build fails, and a spinner appears only when the build takes longer than a second.
    - In a Go app (`go.mod` requires `go.laravel.com`), it does the same with `go build -o app`.
    - In a PHP app (`artisan` file plus `composer.json` requiring `laravel/framework`), it execs `php artisan <command>`.
    - `rsail dev` runs `npm run dev`, or `composer run dev` for PHP. The CLI reserves `new`, `dev`, `docker`, `postbox`, and `update`, and `rsail -- <command>` reaches an application command with one of those names.
- **`rsail docker`** ([src/docker/](src/docker/mod.rs)), a port of the standalone rsail tool, writes a Sail-style `compose.yaml` for a Laravel for Rust app and fills in `.env`/`.env.example`: `install`, `add`, `list`, `status`, and anything else passed to `docker compose`. Copy service definitions in `src/docker/services.rs` as tested; don't change images or health checks from memory. It never prompts without a terminal or with `--json`, and still reads rsail's `# rsail-services:` header. `rsail new` offers it for Rust apps (`--docker[=list]`, `--no-docker`).
- **`rsail` alone** ([src/menu.rs](src/menu.rs)) opens a menu in a terminal, and prints the help otherwise. A choice becomes arguments for `dispatch` in `src/main.rs`, so the menu never does anything the command line can't. The application's commands come from parsing its `list` output.
- **`rsail postbox`** ([src/postbox.rs](src/postbox.rs)) starts [Postbox](https://github.com/trexrusty/postbox), a local inbox for email sent through Resend, or says how to install it. It's a separate program in its own repository. `rsail docker` offers it as a mail catcher and asks how to run it: `postbox` is a container, from the image that repository publishes to `ghcr.io` for each tag, and `postbox-program` runs outside Docker. The program's service has an empty `compose`, so it's recorded in the header but never written as a container, and `compose.yaml` isn't created when nothing else was chosen. The container follows the `latest` image: `rsail docker up` pulls it first, and carries on if that fails. Never replace a real `RESEND_API_KEY`, and don't select the `resend` mailer alongside one: an application that ignores `RESEND_BASE_URL` would send real email.
- **Agent mode** ([src/agent.rs](src/agent.rs)): when laravel/agent-detector's environment variables say a coding agent is running `rsail new`, the CLI asks no questions, logs progress to a file, and prints one JSON line with the result.
- **Install ping** ([src/new/mod.rs](src/new/mod.rs)): off in this fork (`NEW_INSTALL_URL` is empty), so nothing is reported to laravel.com. Setting `LARAVEL_CLI_NEW_INSTALL_URL` sends a best-effort `GET` there with `User-Agent: rsail-cli`, `X-Language`, and `X-Agent` when a known coding agent is detected.
- **Star prompt** ([src/new/star.rs](src/new/star.rs)): in a terminal, after the application is created and before the "Application ready" callout, `rsail new` offers to star the starter app's GitHub repository (`laravel/rust`, `laravel/go`, `laravel/laravel`, the chosen Laravel starter kit, or a community kit given as a GitHub URL) through `gh`. It skips the question when `gh` is missing or signed out, the repository is already starred, or the developer declined that repository before (recorded in `~/.laravel/declined-stars`). Every `gh` call has a five-second limit, and failures never fail the installation.
- **Update notices** ([src/update.rs](src/update.rs)): `rsail new` and the menu report a newer rsail or upstream release, checked once a day. For a newer rsail it asks once per version whether to update, which runs `install.sh --yes` in the terminal and starts the command again; `RSAIL_UPDATED` stops that one from asking. `rsail update` checks again at once, and asks even about a version that was declined. rsail has no releases, so `install.sh` sets `RSAIL_COMMIT` to the commit it downloads and the notice compares that with `main` (cached in `~/.laravel/rsail-latest-commit`); builds of a checkout have none and skip it. The upstream check follows the `releases/latest` redirect for laravel/cli-releases (cached in `~/.laravel/latest-version`); `CUSTOM_BUILD` stops it offering Laravel's installer, which would replace this fork.

The other modules are [src/main.rs](src/main.rs) (argument dispatch, help, and clap error rewording), [src/prompt.rs](src/prompt.rs) (cliclack prompts and cancellation), and [src/style.rs](src/style.rs) (output that matches Laravel Rust's console palette, since the CLI doesn't depend on the framework).

Upstream opens `laravel new` with an animated Laravel logo banner. This fork removed the artwork and draws its own in [src/style/banner.rs](src/style/banner.rs): a sailboat that leaves the name `rsail` in its wake. It sails in before the first prompt (a key skips that), then floats from another thread through the prompts and steps that follow. Call `banner::make_way` before writing anything below it: it stops the boat once the banner would scroll, since it's drawn at a fixed row. Without interaction or in a small terminal `style::intro` prints its plain title block instead. `style::intro` clears the screen first when stdin is a terminal, scrolling what was there into the scrollback.

[install.sh](install.sh) is both the one-line installer, which downloads `main`, and the way to build a checkout. It's POSIX `sh`, and its animation only shows in a terminal; otherwise cargo's output does.

## Output style

Match the framework's console conventions. Messages are sentence-case status lines, errors have no `error:` prefix and put names in backticks, parser errors drop clap's tips, and colors follow `NO_COLOR`. Use the helpers in `style.rs` (`info`, `success`, `warn`, `error`, `task`) rather than printing directly.

## Developing

```shell
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

`rust-toolchain.toml` pins the toolchain that release builds use. `rustfmt.toml` sets `max_width = 120`.

The tests in [tests/commands.rs](tests/commands.rs) run the real binary. Tests that create applications serve starter releases and tag archives from a local HTTP server and point `LARAVEL_CLI_REPOSITORIES` at it instead of `https://github.com`. They also put a fake `npm` on `PATH` and use a temporary `HOME`. Go and PHP tests need `go` and `php` installed.

If you run the tests or the CLI from inside a coding agent, unset the agent's environment variables first (such as `env -u AI_AGENT -u CLAUDECODE cargo test`). Otherwise the CLI switches to agent mode and the tests that expect prompts or normal output fail.

## Upstream

There is no release pipeline: upstream's dist config, release workflow, and Laravel-branded installers were removed. To pick up upstream changes, fetch https://github.com/laravel/cli and merge its `main`, keep rsail-cli's own `version` in `Cargo.toml`, set `UPSTREAM_VERSION` in `src/update.rs` to the release merged, then rerun `./install.sh`.
