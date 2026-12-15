---
name: rsail
description: Set up local Docker services (Postgres/MySQL/MariaDB, Redis/Valkey, S3 via RustFS/MinIO, Meilisearch/Typesense, Mailpit, Jaeger, Adminer) for a Laravel for Rust app with `rsail docker` (rsail-cli, an unofficial fork of the Laravel CLI), which writes compose.yaml and fills in .env. Use when the user wants a docker compose, local database, Redis, S3 storage, mail catcher or search engine for a laravel-rust project, or asks to add, check or start those services.
---

# rsail

`rsail` (rsail-cli) is installed on PATH, and may also be linked as `laravel`. Run it from the app's root folder (where `Cargo.toml` and `.env` live). Run `rsail docker --help` for the full reference.

## Always non-interactive

Never run `rsail docker install` or `rsail docker add` without choosing services by flag: with no terminal it errors instead of prompting. Add `--json` to get one parseable object on stdout.

## Workflow

1. See what's there: `rsail docker status --json` (installed services, what `.env` points at, container state, missing Cargo features).
2. Preview: `rsail docker install --db postgres --cache redis --s3 rustfs --mail mailpit --dry-run --json`
3. Show the user the `env.files[].changes` (key, old → new) if it rewrites values they set, then apply by rerunning with `-y` instead of `--dry-run`.
4. If `missing_cargo_features` is non-empty, add them to the `laravel-rust` features in `Cargo.toml` (rsail never edits it).
5. Start: `rsail docker up -d`, then `rsail docker status --json` to confirm containers are running/healthy.

## Choosing services

| Flag | Values (or `none`) |
|---|---|
| `--db` | postgres, mysql, mariadb |
| `--cache` | redis, valkey |
| `--s3` | rustfs (default), minio |
| `--search` | meilisearch, typesense |
| `--mail` | mailpit, postbox, postbox-program |
| `--tracing` | jaeger |
| `--tools` | adminer (needs a --db) |

`--with a,b,c` is the same as a list. Database, cache, S3 and search take only one each.

## Other flags

- `-y` writes `.env`/`.env.example` changes; without it they're only reported (`env.applied: false`).
- `--use-redis` also switches CACHE_STORE, QUEUE_CONNECTION and SESSION_DRIVER to `redis`; `--use-redis=cache,queue` for only some. Ask the user before switching drivers they didn't mention.
- `--no-env` leaves env files alone. `--force` overwrites an existing compose.yaml on `install`.
- To add to an existing setup use `rsail docker add --search meilisearch -y --json` (keeps what's installed). If compose.yaml wasn't made by rsail, `add` fails: confirm with the user before `install --force` replaces it.

## Gotchas

- Mailpit receives nothing until the app has an SMTP mail transport; Laravel for Rust has none built in.
- mysql/mariadb: `src/config/database.rs` may only register a `postgres` connection.
- `rsail docker up`, `down`, `logs`, `ps`, `exec` pass straight to `docker compose`.
- For apps that send through Resend, choose `postbox` instead of Mailpit (`--mail postbox`): a local inbox at http://localhost:8026 that needs no SMTP transport. `postbox` is a container, built on the first `rsail docker up -d` (a few minutes). `postbox-program` runs without Docker: start it with `rsail postbox`, which stays in the foreground. If the JSON `notes` say it isn't installed, tell the user the install command they give and ask before running it. Follow the other notes too: until `src/config/mail.rs` uses `RESEND_BASE_URL`, the app sends to the real Resend.
