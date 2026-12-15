//! The opening banner. The upstream CLI animates Laravel's logo here; rsail-cli is an unofficial
//! fork and doesn't use Laravel's branding, so `intro` always falls back to its plain title block.

/// Plays the banner, returning whether it did. Never, in this fork.
pub fn play() -> bool {
    false
}

/// Finishes a banner still on screen. Nothing to finish without one.
pub fn settle() {}

/// Restores the terminal's key handling after a banner. Nothing to restore without one.
pub fn restore_keys() {}
