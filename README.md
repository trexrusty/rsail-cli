# rsail-cli

**rsail-cli is an unofficial fork of the [Laravel CLI](https://github.com/laravel/cli).** It keeps everything the upstream CLI does (creating PHP, Rust, and Go applications and running their commands) and adds [`rsail docker`](#docker-services): Sail-style local services for Laravel for Rust applications, and [`rsail postbox`](#catching-resend-email): a local inbox for email sent through Resend.

Install it with one command on macOS or Linux, then run `rsail`:

```shell
curl -fsSL https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh | sh
```

You need [Rust](https://rustup.rs) and a C compiler, since it's built on your machine. See [Installing](#installing) for updates and options.

> [!NOTE]
> rsail-cli is not affiliated with, endorsed by, or sponsored by Laravel Holdings Inc. "Laravel" is a trademark of Laravel Holdings Inc., used here only to say what this project is forked from and which applications it works with. For the official CLI, see [laravel/cli](https://github.com/laravel/cli) and the [Laravel documentation](https://laravel.com/docs).

The upstream code is MIT licensed by Laravel Holdings Inc., and so is this fork; see [LICENSE.md](LICENSE.md). The full upstream history is kept in this repository.

## Installing

On macOS and Linux:

```shell
curl -fsSL https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh | sh
```

That asks first, then builds rsail-cli on your machine, which takes a few minutes, and installs the `rsail` command into `~/.cargo/bin`. You need [Rust](https://rustup.rs) and a C compiler. Check it with `rsail --version`, which prints rsail-cli's own version and the Laravel CLI version it's based on.

Run the command again to update. In a script, end it with `sh -s -- --yes` to skip the question. To build your own changes, run `./install.sh` in a clone of this repository instead.

### Using it as `laravel`

If you'd rather keep typing `laravel`, install it in place of the Laravel CLI:

```shell
curl -fsSL https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh | sh -s -- --as-laravel
```

This moves the official binary in `~/.laravel/bin` to `laravel.official` and points `laravel` at `rsail`, so `laravel new`, `laravel docker up -d`, and your application commands all run rsail-cli. Messages and help still say `rsail`, which works too. To go back to the official CLI:

```shell
curl -fsSL https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh | sh -s -- --restore-laravel
```

rsail-cli offers to update itself when there's a new version, and never does without asking. When the upstream CLI publishes a release it tells you too, and once that's merged into this repository, running the install command again picks it up. Running Laravel's own installer (`curl -fsSL https://laravel.com/install.sh | sh`) replaces `laravel` with the official CLI again.

## The menu

Run `rsail` on its own to choose what to do from a menu. Inside an application it starts the development server, finds and runs the application's commands, and manages its Docker services; anywhere, it creates applications and starts Postbox. It shows the command behind each choice, so you can type it next time. Without a terminal, `rsail` prints its help.

## Creating an application

When you are ready to start a new project, run `rsail new` followed by the directory name you want to create:

```shell
rsail new example-app
```

The CLI asks whether you want to create a PHP, Rust, or Go application, and selects PHP by default. If you want to skip that prompt, such as in a script, you may pass `--php`, `--rust`, or `--go`:

```shell
rsail new example-app --php
rsail new example-app --rust
rsail new example-app --go
```

Once the installation finishes, the CLI prints the commands to start your local development environment along with a link to the documentation for the language you chose:

- [Laravel for PHP documentation](https://laravel.com/php/docs)
- [Laravel for Rust documentation](https://laravel.com/rust/docs)
- [Laravel for Go documentation](https://laravel.com/go/docs)

### PHP applications

Creating a PHP application requires PHP with its standard extensions, Composer, and Node.js (unless you pass `--no-node`).

When you choose PHP, the CLI asks the classic Laravel installer's questions about starter kits, your frontend stack (Blade, React, Svelte, Vue, or Livewire), authentication (Laravel's built-in authentication or WorkOS), and teams support. You may also pass options directly to skip the prompts, such as `--react`, `--livewire`, `--database`, `--phpunit`, `--workos`, `--teams`, or `--no-boost`. Passing any PHP-only option selects PHP automatically without asking which language you want. Run `rsail new --help` to see every available option.

### Rust and Go applications

Creating a Rust or Go application requires Node.js, along with [Rust](https://rustup.rs) for Laravel for Rust or [Go](https://go.dev/dl) for Laravel for Go.

If Rust or Go isn't installed, the CLI offers to install it for you. Rust is installed with [rustup](https://rustup.rs), and Go's latest stable release is installed in `~/.laravel/go`, checked against the checksum go.dev publishes. Both add themselves to your shell's `PATH`, and `rsail` finds them right away, so the next steps work in the same terminal. Rust also needs a C compiler: Xcode's command line tools on macOS (`xcode-select --install`), your distribution's `build-essential` or `gcc` on Linux, or the Visual Studio C++ build tools on Windows. Without a terminal, such as in agent mode, a missing toolchain fails with a message saying where to get it.

For either language, the CLI downloads the latest stable release of the starter application from GitHub, creates `.env` with a new application key, installs npm dependencies, and compiles the application. A new Go application also gets the newest release of the framework that's compatible with the starter's, such as `v0.1.3` for a starter that requires `v0.1.0`, so it includes framework fixes released after the starter.

### Coding agents and automatic updates

Both agent mode and upstream release notices work across PHP, Rust, and Go.

When a coding agent runs `rsail new`, the CLI detects the agent's environment, skips all interactive prompts, writes installation progress to a log file, and prints a single line of JSON reporting whether the installation succeeded and where the application was created. If the installation fails, that JSON includes the error message, the log file path, and the tail of the log. Because agent mode asks no questions, pass `--php`, `--rust`, or `--go` alongside the application name.

`rsail new` and the menu check GitHub once a day for a newer rsail and a newer Laravel CLI release, and tell you when there's one. For a newer rsail, the CLI offers to update itself, which rebuilds it on your machine, and then carries on with your command. It asks about each version once. To check again straight away, run `rsail update` or choose "Check for updates" in the menu. A copy built from a clone only checks for the Laravel CLI; see [Installing](#installing).

## Running application commands

After creating an application, you can run its console commands through `rsail` from the application's root directory or any directory inside it:

```shell
rsail route:list
rsail route:list --json
rsail help route:list
rsail list
```

The CLI locates the nearest PHP, Rust, or Go Laravel application and runs the command there:

- In a PHP application, `rsail <command>` runs `php artisan <command>`.
- In a Rust or Go application, the CLI builds the application quietly before running the command. Compiler output appears only when the build fails, and a spinner appears only when the build takes longer than a second.

Commands preserve their standard input, standard output, and exit status.

### Starting the development server

To start your application's local development processes, run `rsail dev` from inside the application:

```shell
cd example-app
rsail dev
```

In a PHP application, `rsail dev` runs `composer run dev`. In a Rust or Go application, it runs `npm run dev`.

Because the CLI reserves `new`, `dev`, `docker`, `postbox`, and `update`, along with `--help` and `--version`, prefix an application command with `--` if it shares one of those names:

```shell
rsail -- dev
rsail -- --help
```

## Docker services

`rsail docker` sets up Sail-style local services for a Laravel for Rust application. It writes `compose.yaml` and fills in `.env` and `.env.example` to match. Run it from anywhere inside the application:

```shell
rsail docker install                     # pick services one category at a time
rsail docker install --db postgres --cache redis --s3 rustfs --mail mailpit -y
rsail docker add --search meilisearch -y # add to an existing setup
rsail docker status                      # installed, found in .env, container state
rsail docker list                        # every service, by category
rsail docker up -d                       # anything else goes to `docker compose`
```

| Category | Flag | Services |
|---|---|---|
| Database (pick one) | `--db` | `postgres`, `mysql`, `mariadb` |
| Cache & queues (pick one) | `--cache` | `redis`, `valkey` |
| S3 storage (pick one) | `--s3` / `--storage` | `rustfs`, `minio` |
| Search (pick one) | `--search` | `meilisearch`, `typesense` |
| Mail | `--mail` | `mailpit`, [`postbox`](#catching-resend-email) (for Resend), `postbox-program` (the same, without Docker) |
| Observability | `--tracing` / `--observability` | `jaeger` |
| Dev tools | `--tools` | `adminer` (needs a database) |

Every flag also takes `none`, and a unique prefix works, so `--s3 mini` means `minio`. `--with postgres,redis,rustfs` picks from any category in one list. The picker starts from what `.env` already points at.

Before writing `.env` or `.env.example`, the CLI shows every change (old → new) and asks. A live line is replaced, a commented-out one is uncommented, and anything missing is appended under `# Added by rsail-cli`. When you pick Redis or Valkey, it asks which of `CACHE_STORE`, `QUEUE_CONNECTION`, and `SESSION_DRIVER` to switch to `redis`. Other flags: `-y` writes the env files without asking, `--no-env` leaves them alone, `--use-redis[=cache,queue,sessions]` switches drivers without asking, `--dry-run` writes nothing, and `--force` lets `install` replace an existing `compose.yaml`. `Cargo.toml` is never edited; the CLI tells you which `laravel-rust` features are missing.

Without a terminal, or with `--json`, the command never prompts: choose services with flags, and pass `-y` to write the env files. `--json` prints exactly one JSON object, and failures are `{"ok": false, "error": "..."}` with exit code 1.

The second line of `compose.yaml` (`# laravel-docker-services: ...`) records what's installed, and `rsail docker add` regenerates the file from it, so hand edits are lost on `add`. Files written by the standalone `rsail` tool (`# rsail-services: ...`) work too.

`rsail new` offers the same setup after creating a Rust application. Pass `--docker` for the suggested services, `--docker=postgres,redis,rustfs` for a list, or `--no-docker` to skip the question. Without a terminal it's skipped unless you pass `--docker`, and the env files are then updated without asking.

## Catching Resend email

[Postbox](https://github.com/trexrusty/postbox) is a local inbox for email sent through [Resend](https://resend.com)'s API. Nothing is delivered. Pick it as a mail catcher, and rsail asks whether to run it in a Docker container like the other services, or as a program on your computer:

```shell
rsail docker install                        # asks
rsail docker add postbox                    # in a container, started by `rsail docker up -d`
rsail docker add postbox-program            # as a program, started by `rsail postbox`
```

Either way, the inbox is at http://localhost:8026. `rsail docker up` downloads the newest Postbox first, or uses the one you have when you're offline. To update the program, run the install command below again. The program is installed separately, and rsail gives you the command when it's missing:

```shell
curl -fsSL https://raw.githubusercontent.com/trexrusty/postbox/main/install.sh | sh -s -- --program
```

Arguments after `rsail postbox` go to the program, such as `--port 9000`.

Choosing Postbox sets `RESEND_BASE_URL`, `MAIL_MAILER=resend`, and a made-up `RESEND_API_KEY`. If `.env` already has a Resend key, rsail leaves that key and `MAIL_MAILER` alone and tells you. Laravel for Rust doesn't read `RESEND_BASE_URL` itself, so you also need [a few lines in `src/config/mail.rs`](https://github.com/trexrusty/postbox#laravel-for-rust).

Postbox also sends your app [the webhooks Resend would](https://github.com/trexrusty/postbox#webhooks). From the container, an app on your computer is at `http://host.docker.internal:8000`, and on Linux it has to listen on more than `localhost` to be reached.

## Development

If you are working on rsail-cli itself, run the test suite and Clippy before pushing changes:

```shell
cargo test
cargo clippy --all-targets -- -D warnings
```

To keep up with the upstream CLI, add it as a remote (`git remote add upstream https://github.com/laravel/cli.git`), then `git fetch upstream`, merge its `main`, and set `UPSTREAM_VERSION` in `src/update.rs` to its version. `version` in `Cargo.toml` is rsail-cli's own. Unlike upstream, this fork removed the Laravel release pipeline, the Laravel-branded installers, the logo banner, and the install ping to laravel.com.

To learn more about the repository layout, module responsibilities, and test setup, read [AGENTS.md](AGENTS.md).
