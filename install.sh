#!/bin/sh
# Install rsail-cli, or update it.
#
#   curl -fsSL https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh | sh
#
# It's built on your machine, into ~/.cargo/bin. Run from a checkout, ./install.sh builds that
# checkout instead. Both take these options, after `sh -s --` when piped:
#
#   --as-laravel       Also run it as `laravel`, replacing the Laravel CLI in ~/.laravel/bin
#                      (the official binary is kept as laravel.official)
#   --restore-laravel  Put the official `laravel` back
#   --yes              Build without asking first, such as in a script
set -eu

repository=https://github.com/trexrusty/rsail-cli
script=https://raw.githubusercontent.com/trexrusty/rsail-cli/main/install.sh
laravel_dir="$HOME/.laravel/bin"
laravel="$laravel_dir/laravel"
official="$laravel_dir/laravel.official"
action=install
yes=
work=
sailor=

fail() {
    echo "$1" >&2
    exit 1
}

# In yellow where colors show.
warn() {
    if [ -t 1 ] && [ "${TERM:-dumb}" != dumb ] && [ -z "${NO_COLOR:-}" ]; then
        printf '\033[33m%s\033[0m\n' "$1"
    else
        echo "$1"
    fi
}

has() {
    command -v "$1" >/dev/null 2>&1
}

# The script itself may be on stdin, so the question goes to the terminal.
confirm() {
    if ! (: </dev/tty) 2>/dev/null; then
        fail "There's no terminal to ask in. Pass --yes to build it."
    fi
    printf "Build and install rsail? [y/N] " >/dev/tty
    read -r answer </dev/tty || answer=
    case "$answer" in
        [Yy] | [Yy][Ee][Ss]) ;;
        *) fail "Nothing was installed." ;;
    esac
}

# The checkout this script is in, or nothing when it was piped to sh.
checkout() {
    case "$0" in
        install.sh | */install.sh) ;;
        *) return 0 ;;
    esac
    directory=$(cd "$(dirname "$0")" && pwd)
    if grep -qs '^name = "rsail-cli"$' "$directory/Cargo.toml"; then
        echo "$directory"
    fi
}

# Whether the terminal can show the animation: one that moves its cursor, with room for a row.
animated() {
    [ -t 1 ] && [ "${TERM:-dumb}" != dumb ] || return 1
    columns=$(stty size 2>/dev/null </dev/tty | cut -d ' ' -f 2) || return 1
    [ "${columns:-0}" -ge 50 ]
}

# A boat sailing across the terminal until $work/done exists, over what cargo is doing. Each frame
# is three rows, drawn over the one before.
sail() {
    if [ -n "${NO_COLOR:-}" ]; then
        cyan='' yellow='' bold='' dim='' reset=''
    else
        escape=$(printf '\033')
        cyan="$escape[36m" yellow="$escape[33m" bold="$escape[1m" dim="$escape[2m" reset="$escape[0m"
    fi
    swell='~~~-~~--~-'
    waves="$swell$swell$swell$swell$swell$swell"
    width=48
    position=0
    frame=0
    started=$(date +%s)

    printf '\033[?25l\n\n\n'
    while [ ! -e "$work/done" ]; do
        # Cargo's last line is like `   Compiling serde v1.0.0`.
        step=$(tail -n 1 "$work/log" 2>/dev/null | tr -cd '[:alnum:] ._-' | awk '{ print tolower($1), $2 }') || step=
        case "$step" in
            compiling\ * | downloaded\ * | downloading\ *) ;;
            *) step='getting ready' ;;
        esac
        seconds=$(($(date +%s) - started))
        status=$(printf '%.30s  %dm %02ds' "$step" $((seconds / 60)) $((seconds % 60)))

        printf '\033[3A'
        printf '%*s%s__/|_%s\033[K\n' "$position" '' "$bold" "$reset"
        printf '%s%.*s%s\\____/%s%.*s%s\033[K\n' "$cyan" "$position" "$waves" "$yellow" \
            "$cyan" $((width - position - 6)) "$waves" "$reset"
        printf 'Building rsail  %s%s%s\033[K\n' "$dim" "$status" "$reset"

        # Roll the waves every other frame, and start again from the left at the end.
        frame=$((frame + 1))
        if [ $((frame % 2)) -eq 0 ]; then
            first=${waves%"${waves#?}"}
            waves="${waves#?}$first"
        fi
        position=$((position + 1))
        [ "$position" -le $((width - 6)) ] || position=0
        sleep 0.12 2>/dev/null || sleep 1
    done
    # Clear it away, so what's printed next takes its place.
    printf '\033[3A\033[J\033[?25h'
}

finish() {
    if [ -n "$sailor" ]; then
        : >"$work/done"
        wait "$sailor" || true
        sailor=
    fi
}

cleanup() {
    finish
    [ -z "$work" ] || rm -rf "$work"
}

# Run a command, showing the boat instead of its output unless it fails.
build() {
    if ! animated; then
        "$@"
        return
    fi
    : >"$work/log"
    # It's in the background, so Ctrl+C reaches the command and `finish` ends the animation.
    sail &
    sailor=$!
    if "$@" >"$work/log" 2>&1; then
        finish
    else
        finish
        cat "$work/log" >&2
        fail "rsail couldn't be built."
    fi
}

download() {
    has curl || fail "curl is needed to download rsail."
    has tar || fail "tar is needed to unpack rsail."
    mkdir "$work/source"
    # rsail compares the commit it was built from with the latest, to say when there's a new one.
    RSAIL_COMMIT=$(curl -fsSL "$repository.git/info/refs?service=git-upload-pack" | tr -d '\000' |
        sed -n 's/^....\([0-9a-f]\{40\}\) refs\/heads\/main$/\1/p')
    [ -n "$RSAIL_COMMIT" ] || fail "Couldn't find the latest rsail at $repository"
    export RSAIL_COMMIT
    curl -fsSL "$repository/archive/$RSAIL_COMMIT.tar.gz" -o "$work/source.tar.gz" ||
        fail "Couldn't download rsail from $repository"
    tar -xzf "$work/source.tar.gz" -C "$work/source" --strip-components 1
}

install_rsail() {
    if ! has cargo && [ -x "$HOME/.cargo/bin/cargo" ]; then
        PATH="$PATH:$HOME/.cargo/bin"
    fi
    has cargo || fail "Rust isn't installed. Get it from https://rustup.rs"
    has cc || has gcc || has clang || fail "A C compiler is needed, such as Debian's \`build-essential\`."

    warn "This builds rsail from source on your computer. It can take a few minutes."
    [ -n "$yes" ] || confirm

    work=$(mktemp -d)
    trap cleanup EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM

    source=$(checkout)
    if [ -z "$source" ]; then
        echo "Downloading rsail..."
        download
        source="$work/source"
    fi
    # rustup reads the toolchain to build with from this folder.
    cd "$source"
    echo "Building rsail..."
    build cargo install --path . --locked --force

    rsail="$(command -v rsail || echo "$HOME/.cargo/bin/rsail")"
    echo "Installed rsail: $rsail"
}

link_laravel() {
    mkdir -p "$laravel_dir"
    # Keep the official CLI the first time; later runs just repoint the link.
    if [ -e "$laravel" ] && [ ! -L "$laravel" ] && [ ! -e "$official" ]; then
        mv "$laravel" "$official"
        echo "Kept the official Laravel CLI as $official"
    fi
    ln -sfn "$rsail" "$laravel"
    echo "\`laravel\` now runs rsail-cli: $laravel -> $rsail"
    echo "Undo with: curl -fsSL $script | sh -s -- --restore-laravel"
    case ":$PATH:" in
        *":$laravel_dir:"*) ;;
        *) echo "Note: $laravel_dir isn't on your PATH." ;;
    esac
}

restore_laravel() {
    [ -e "$official" ] || fail "No official Laravel CLI backup at $official; nothing to restore."
    rm -f "$laravel"
    mv "$official" "$laravel"
    echo "Restored the official Laravel CLI: $laravel"
}

# Runs last, so a download that stops halfway does nothing.
main() {
    for option in "$@"; do
        case "$option" in
            --as-laravel) action=link ;;
            --restore-laravel) action=restore ;;
            --yes | -y) yes=1 ;;
            *)
                echo "usage: install.sh [--as-laravel | --restore-laravel] [--yes]" >&2
                exit 2
                ;;
        esac
    done

    case "$action" in
        restore) restore_laravel ;;
        link)
            install_rsail
            link_laravel
            ;;
        install)
            install_rsail
            echo "Start with: rsail new example-app"
            ;;
    esac
}

main "$@"
