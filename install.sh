#!/bin/sh
# Build rsail-cli from this checkout and install it.
#
#   ./install.sh                    Install `rsail` into ~/.cargo/bin
#   ./install.sh --as-laravel       Also run it as `laravel`, replacing the Laravel CLI in ~/.laravel/bin
#                                   (the official binary is kept as laravel.official)
#   ./install.sh --restore-laravel  Put the official `laravel` back
set -eu

cd "$(dirname "$0")"
laravel_dir="$HOME/.laravel/bin"
laravel="$laravel_dir/laravel"
official="$laravel_dir/laravel.official"

restore() {
    if [ ! -e "$official" ]; then
        echo "No official Laravel CLI backup at $official; nothing to restore." >&2
        exit 1
    fi
    rm -f "$laravel"
    mv "$official" "$laravel"
    echo "Restored the official Laravel CLI: $laravel"
}

case "${1:-}" in
    --restore-laravel) restore; exit 0 ;;
    --as-laravel | "") ;;
    *) echo "usage: ./install.sh [--as-laravel | --restore-laravel]" >&2; exit 2 ;;
esac

cargo install --path . --locked --force
rsail="$(command -v rsail || echo "$HOME/.cargo/bin/rsail")"
echo "Installed rsail: $rsail"

if [ "${1:-}" = "--as-laravel" ]; then
    mkdir -p "$laravel_dir"
    # Keep the official CLI the first time; later runs just repoint the link.
    if [ -e "$laravel" ] && [ ! -L "$laravel" ] && [ ! -e "$official" ]; then
        mv "$laravel" "$official"
        echo "Kept the official Laravel CLI as $official"
    fi
    ln -sfn "$rsail" "$laravel"
    echo "\`laravel\` now runs rsail-cli: $laravel -> $rsail"
    echo "Undo with: ./install.sh --restore-laravel"
    case ":$PATH:" in
        *":$laravel_dir:"*) ;;
        *) echo "Note: $laravel_dir isn't on your PATH." ;;
    esac
fi
