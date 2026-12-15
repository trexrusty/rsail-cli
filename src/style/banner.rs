//! The animated banner that opens `rsail new`: a sailboat crosses the terminal and leaves the
//! name in its wake, then floats there while the command goes on, for as long as the banner stays on screen. The upstream CLI animates Laravel's logo here, which this fork doesn't use.

use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::update::{RSAIL_VERSION, UPSTREAM_VERSION};

use super::{Colors, GUTTER, Tone, begin_block, hide_cursor, rail, sgr, show_cursor, usable};

/// The name, with a row of sky above it and a blank one beside the hull.
const NAME: [&str; 6] = [
    "",
    r"              _ _ ",
    r" _ _ ___ __ _(_) |",
    r"| '_(_-</ _` | | |",
    r"|_| /__/\__,_|_|_|",
    "",
];

/// The sails and the hull, every row as wide as the last.
const BOAT: [&str; 5] = [
    r"     |\    ",
    r"    /| \   ",
    r"   / |  \  ",
    r"  /__|___\ ",
    r" \_______/ ",
];
const HULL: usize = BOAT.len() - 1;

/// The row of the scene with the water the boat sits in.
const SURFACE: usize = NAME.len() - 1;

/// One swell, repeated across the water.
const SWELL: &str = "~~^~~-~~--~-";

const WIDTH: usize = 44;
const BOAT_WIDTH: usize = BOAT[0].len();
/// Everything down to the surface, the water below, and the caption.
const HEIGHT: usize = NAME.len() + 2;

const FRAMES: usize = 42;
const DURATION: Duration = Duration::from_millis(1700);

/// Frames past [`FRAMES`] show the boat floating where it stopped: how long each lasts, and how
/// many the boat spends down in a trough, then up on a swell.
const FLOAT_FRAME: Duration = Duration::from_millis(140);
const SWELL_FRAMES: usize = 8;

/// Lines kept free under the banner for the first prompt, so drawing it doesn't scroll the banner
/// out from under its animation.
const PROMPT_ROOM: usize = 8;

/// The boat floating behind whatever comes after the banner, which [`settle`] stops.
static FLOATING: Mutex<Option<(Sender<()>, JoinHandle<()>)>> = Mutex::new(None);

/// Play the banner, which a keypress skips to the end of, and leave the boat floating until
/// [`settle`] if the terminal can say where its cursor is. Returns false, drawing nothing, when
/// the terminal is too small for it.
pub fn play(title: &str) -> bool {
    if !fits(title) {
        return false;
    }
    let colors = Colors::stderr();
    let mut stderr = std::io::stderr();
    let _ = write!(stderr, "{}", begin_block(HEIGHT));
    hide_cursor();
    let mut keys = Keys::watch();
    let _ = write!(stderr, "{}", render(0, title, colors));
    let start = Instant::now();
    for frame in 1..=FRAMES {
        let _ = stderr.flush();
        let due = start + DURATION.mul_f64(frame as f64 / FRAMES as f64);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        // Rows wrap or scroll away in a terminal that shrank, so moving up would draw over the
        // wrong lines.
        if !fits(title) {
            break;
        }
        let skip = keys.as_mut().is_some_and(Keys::pressed);
        let shown = if skip { FRAMES } else { frame };
        let _ = write!(stderr, "\x1b[{HEIGHT}A{}", render(shown, title, colors));
        if skip {
            break;
        }
    }
    let _ = stderr.flush();
    drop(keys);
    show_cursor();
    if fits(title)
        && let Some(top) = make_room()
    {
        let (stop, stopped) = std::sync::mpsc::channel();
        let title = title.to_owned();
        let floating = std::thread::spawn(move || float(top, &title, &stopped));
        *FLOATING.lock().unwrap_or_else(PoisonError::into_inner) = Some((stop, floating));
    }
    true
}

/// Bring a floating boat to rest if writing `lines` more would scroll the banner, which is drawn at
/// a fixed row. Call it before writing them.
pub fn make_way(lines: usize) {
    if FLOATING.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
        return;
    }
    let rows = console::Term::stderr().size_checked().map_or(0, |(rows, _)| rows);
    if cursor_row().is_none_or(|row| row + lines > usize::from(rows)) {
        settle();
    }
}

/// Bring a floating boat to rest.
pub fn settle() {
    let floating = FLOATING.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some((stop, floating)) = floating {
        drop(stop);
        let _ = floating.join();
    }
}

/// Keep [`PROMPT_ROOM`] lines free below the banner, scrolling now if the screen is short of them,
/// and return the screen row the banner starts on.
fn make_room() -> Option<usize> {
    let rows = console::Term::stderr().size_checked().map_or(0, |(rows, _)| rows);
    if usize::from(rows) <= HEIGHT + PROMPT_ROOM {
        return None;
    }
    let mut stderr = std::io::stderr();
    let _ = write!(stderr, "{}\x1b[{PROMPT_ROOM}A", "\n".repeat(PROMPT_ROOM));
    let _ = stderr.flush();
    cursor_row()?.checked_sub(HEIGHT).filter(|&top| top > 0)
}

/// Draw the boat floating at screen row `top`, from another thread, until `stopped` disconnects.
fn float(top: usize, title: &str, stopped: &Receiver<()>) {
    let colors = Colors::stderr();
    let size = console::Term::stderr().size();
    for frame in FRAMES + 1.. {
        let stop = matches!(stopped.recv_timeout(FLOAT_FRAME), Err(RecvTimeoutError::Disconnected));
        // A resized terminal rewraps or moves the lines, so the banner's row no longer holds it.
        if console::Term::stderr().size() != size {
            return;
        }
        let shown = if stop { FRAMES } else { frame };
        let rows: String = rows(shown, title, colors)
            .iter()
            .enumerate()
            .map(|(offset, row)| format!("\x1b[{};1H{row}", top + offset))
            .collect();
        // Written at once, with the cursor put back, so it can land between a prompt's writes.
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(format!("\x1b7{rows}\x1b8").as_bytes());
        let _ = stderr.flush();
        if stop {
            return;
        }
    }
}

fn fits(title: &str) -> bool {
    let rows = console::Term::stderr().size_checked().map_or(24, |(rows, _)| rows);
    usable() >= GUTTER + WIDTH.max(caption(title).len()) && usize::from(rows) > HEIGHT + 1
}

fn caption(title: &str) -> String {
    format!("{title}  rsail {RSAIL_VERSION}, Laravel CLI {UPSTREAM_VERSION}")
}

/// A frame drawn down from the cursor, leaving it on the line below.
fn render(frame: usize, title: &str, colors: Colors) -> String {
    rows(frame, title, colors)
        .iter()
        .map(|row| format!("{row}\n"))
        .collect()
}

/// A frame's rows, each hung off the rail and clearing the rest of its line.
fn rows(frame: usize, title: &str, colors: Colors) -> Vec<String> {
    let rail = rail();
    scene(frame, title, colors)
        .iter()
        .map(|row| format!("{rail}  {row}\x1b[K"))
        .collect()
}

/// The rows of a frame. The boat starts beyond the left edge and slows to a stop at the right,
/// where it rises and falls with the swell.
fn scene(frame: usize, title: &str, colors: Colors) -> Vec<String> {
    let progress = frame.min(FRAMES) as f64 / FRAMES as f64;
    let eased = 1.0 - (1.0 - progress).powi(2);
    // Counted from a boat's width left of the scene, so it's never negative.
    let boat = (eased * WIDTH as f64).round() as usize;

    let floated = frame.saturating_sub(FRAMES);
    let drift = frame.min(FRAMES) / 2 + floated;
    let lift = usize::from(floated / SWELL_FRAMES % 2 == 1);
    let water = |from: usize, length: usize, drift: usize| -> String {
        let swell = SWELL.chars().cycle().skip((from + drift) % SWELL.len());
        Tone::Accent.paint(swell.take(length).collect::<String>(), colors)
    };

    let mut rows: Vec<String> = NAME
        .iter()
        .enumerate()
        .map(|(row, name)| {
            let part = (row + lift + HULL).checked_sub(SURFACE).filter(|&part| part <= HULL);
            let (left, boat_row) = part.map_or((WIDTH, ""), |part| place(BOAT[part], boat));
            let tone = if part == Some(HULL) { Tone::Warning.sgr() } else { "1" };
            let boat_row = sgr(tone, boat_row, colors);
            if row == SURFACE {
                let right = part.map_or(WIDTH, |_| left + BOAT_WIDTH.min(boat));
                return format!(
                    "{}{boat_row}{}",
                    water(0, left, drift),
                    water(right, WIDTH - right, drift)
                );
            }
            // The name shows up to the boat's stern.
            let wake = take(name, boat.saturating_sub(BOAT_WIDTH));
            let gap = " ".repeat(left.saturating_sub(wake.len()));
            format!("{}{gap}{boat_row}", Tone::Accent.paint(&wake, colors))
        })
        .collect();

    // The water below drifts slower, as if further down.
    rows.push(water(5, WIDTH, drift / 2));
    let version = caption(title).split_off(title.len());
    rows.push(format!(
        "{}{}",
        sgr("1", title, colors),
        Tone::Muted.paint(version, colors)
    ));
    rows
}

/// The column a row of the boat starts at, and the part of it inside the scene, when its bow has
/// travelled `boat` columns.
fn place(row: &str, boat: usize) -> (usize, &str) {
    let hidden = BOAT_WIDTH.saturating_sub(boat);
    (boat.saturating_sub(BOAT_WIDTH), &row[hidden..])
}

fn take(text: &str, columns: usize) -> String {
    text.chars().take(columns).collect()
}

/// The terminal set to hand over keypresses as they come, without echoing them, so one can skip
/// the banner. Dropping it discards whatever was typed and restores the terminal.
#[cfg(unix)]
struct Keys {
    tty: std::fs::File,
}

/// The terminal's settings before [`Keys`] changed them, for the signal handler to restore.
#[cfg(unix)]
static ORIGINAL: std::sync::Mutex<Option<(i32, libc::termios)>> = std::sync::Mutex::new(None);

#[cfg(unix)]
impl Keys {
    fn watch() -> Option<Self> {
        use std::os::fd::AsRawFd;

        let tty = std::fs::OpenOptions::new().read(true).open("/dev/tty").ok()?;
        let fd = tty.as_raw_fd();
        // SAFETY: tcgetattr fills the termios it points to.
        let original = unsafe {
            let mut original: libc::termios = std::mem::zeroed();
            (libc::tcgetattr(fd, &mut original) == 0).then_some(original)?
        };
        let mut watching = original;
        // Ctrl+C still signals, since ISIG stays on.
        watching.c_lflag &= !(libc::ICANON | libc::ECHO);
        watching.c_cc[libc::VMIN] = 0;
        watching.c_cc[libc::VTIME] = 0;
        *ORIGINAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((fd, original));
        // SAFETY: fd is open and watching is a valid termios.
        if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &watching) } != 0 {
            restore_keys();
            return None;
        }
        Some(Self { tty })
    }

    fn pressed(&mut self) -> bool {
        use std::io::Read;
        self.tty.read(&mut [0; 16]).is_ok_and(|read| read > 0)
    }
}

#[cfg(unix)]
impl Drop for Keys {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // SAFETY: the descriptor is open until self drops. Flushing drops the rest of an escape
        // sequence, which would otherwise reach the first prompt.
        unsafe { libc::tcflush(self.tty.as_raw_fd(), libc::TCIFLUSH) };
        restore_keys();
    }
}

/// Put back the terminal settings [`Keys`] changed, if it's watching.
#[cfg(unix)]
pub fn restore_keys() {
    let original = ORIGINAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some((fd, original)) = original {
        // SAFETY: the descriptor stays open while Keys holds it, and original came from tcgetattr.
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &original) };
    }
}

/// Windows plays the banner through.
#[cfg(not(unix))]
struct Keys;

#[cfg(not(unix))]
impl Keys {
    fn watch() -> Option<Self> {
        None
    }

    fn pressed(&mut self) -> bool {
        false
    }
}

#[cfg(not(unix))]
pub fn restore_keys() {}

/// The screen row the cursor is on, counted from 1 (`CSI 6 n`).
#[cfg(unix)]
fn cursor_row() -> Option<usize> {
    parse_cursor_row(&ask(b"\x1b[6n", b'R')?)
}

#[cfg(not(unix))]
fn cursor_row() -> Option<usize> {
    None
}

/// Send the terminal `request` and read its reply, up to `end`. One that doesn't answer within 0.3
/// seconds gets none.
#[cfg(unix)]
fn ask(request: &[u8], end: u8) -> Option<String> {
    use std::io::Read;
    use std::os::fd::AsRawFd;

    let mut tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    let fd = tty.as_raw_fd();
    // SAFETY: tcgetattr fills the termios it points to, and the original settings are restored
    // before returning.
    let original = unsafe {
        let mut original: libc::termios = std::mem::zeroed();
        (libc::tcgetattr(fd, &mut original) == 0).then_some(original)?
    };
    let mut raw = original;
    // SAFETY: raw is a valid termios.
    unsafe { libc::cfmakeraw(&mut raw) };
    raw.c_cc[libc::VMIN] = 0;
    raw.c_cc[libc::VTIME] = 3;
    // SAFETY: fd is open and raw is a valid termios.
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } != 0 {
        return None;
    }
    let mut reply = Vec::new();
    if tty.write_all(request).and_then(|()| tty.flush()).is_ok() {
        let mut buffer = [0; 32];
        while reply.len() < 64 && reply.last() != Some(&end) {
            match tty.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => reply.extend_from_slice(&buffer[..read]),
            }
        }
    }
    // SAFETY: fd is still open and original came from tcgetattr.
    unsafe { libc::tcsetattr(fd, libc::TCSANOW, &original) };
    Some(String::from_utf8_lossy(&reply).into_owned())
}

/// The row in a `CSI row ; column R` reply.
#[cfg(any(unix, test))]
fn parse_cursor_row(reply: &str) -> Option<usize> {
    let fields = &reply[reply.rfind("\x1b[")? + 2..];
    fields[..fields.find('R')?].split_once(';')?.0.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_keeps_the_scenes_size() {
        for frame in 0..=FRAMES + 4 * SWELL_FRAMES {
            let rows = scene(frame, "New Laravel Application", Colors::Plain);
            assert_eq!(rows.len(), HEIGHT);
            // The caption may be wider.
            assert!(rows[..HEIGHT - 1].iter().all(|row| row.len() <= WIDTH), "{rows:#?}");
            assert!(
                rows[SURFACE..=SURFACE + 1].iter().all(|row| row.len() == WIDTH),
                "{rows:#?}"
            );
        }
    }

    #[test]
    fn the_boat_leaves_the_name_behind() {
        let first = scene(0, "Title", Colors::Plain);
        assert!(first[..SURFACE].iter().all(|row| row.trim().is_empty()), "{first:#?}");

        let last = scene(FRAMES, "Title", Colors::Plain);
        assert!(
            last.iter()
                .zip(NAME)
                .take(SURFACE)
                .all(|(row, name)| row.starts_with(name))
        );
        assert!(
            last[1..]
                .iter()
                .zip(BOAT)
                .take(HULL)
                .all(|(row, part)| row.ends_with(part))
        );
        assert!(last[SURFACE].ends_with(BOAT[HULL]), "{last:#?}");
    }

    #[test]
    fn the_boat_rises_and_falls_once_it_stops() {
        let up = scene(FRAMES + SWELL_FRAMES, "Title", Colors::Plain);
        assert!(up.iter().zip(BOAT).all(|(row, part)| row.ends_with(part)), "{up:#?}");

        let down = scene(FRAMES + 2 * SWELL_FRAMES, "Title", Colors::Plain);
        assert!(down[SURFACE].ends_with(BOAT[HULL]), "{down:#?}");
    }

    #[test]
    fn reads_the_cursor_row() {
        assert_eq!(parse_cursor_row("\x1b[12;1R"), Some(12));
        assert_eq!(parse_cursor_row(""), None);
    }
}
