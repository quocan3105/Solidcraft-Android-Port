//! Getting the window up on a device whose graphics don't start (port issue #4): launches that
//! never draw a frame leave a marker, and once [`STARTS`] in a row have not drawn, the next one
//! starts on OpenGL ES instead of the default (Vulkan where the device has one). One such launch
//! says little: closing the app before its first frame leaves the same marker. A fallback that
//! draws is kept, but not for good: every [`RETRY_AFTER`] launches the default is tried once more,
//! so a device whose Vulkan works does not stay on OpenGL ES. As the desktop app's `startup`
//! module, for one activity.
//!
//! Plain files in the app's own folder, read and written here, built and tested on every system.

use std::path::Path;

/// Written before the graphics start, removed once a frame is on screen: the backend tried and how
/// many launches in a row have tried it without drawing (`default 1`; earlier releases wrote no
/// number).
const MARKER: &str = "starting";
/// The backend a fallback found working and how many launches have drawn on it since the default
/// was last tried (`gles 3`). Earlier releases wrote no number and never tried the default again,
/// so without one the default is due.
const KEPT: &str = "graphics-backend";
/// What a launch that could not start says, where a computer reaches it over USB.
pub const ERROR_FILE: &str = "startup-error.txt";
/// Launches in a row that may end without a frame before the other backend is tried.
const STARTS: u32 = 2;
/// Launches drawn on a kept OpenGL ES before the default is tried once more.
const RETRY_AFTER: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// wgpu's choice: Vulkan where the device has it, GLES otherwise.
    Default,
    /// OpenGL ES only.
    Gles,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Backend::Default => "default",
            Backend::Gles => "gles",
        }
    }
}

/// The backend and the number a file holds; `None` when it is missing or says something else.
fn read(path: &Path) -> Option<(Backend, Option<u32>)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut words = text.split_whitespace();
    let backend = match words.next()? {
        "default" => Backend::Default,
        "gles" => Backend::Gles,
        _ => return None,
    };
    Some((backend, words.next().and_then(|n| n.parse().ok())))
}

fn write(path: &Path, backend: Backend, n: u32) {
    let _ = std::fs::write(path, format!("{} {n}", backend.name()));
}

/// The launches drawn on a kept GLES: `None` when GLES isn't kept.
fn kept(dir: &Path) -> Option<u32> {
    match read(&dir.join(KEPT)) {
        Some((Backend::Gles, n)) => Some(n.unwrap_or(RETRY_AFTER)),
        _ => None,
    }
}

/// The backend this launch starts on, from what the launches before left in `dir`; the marker
/// is written. The bool is whether this is a fallback from launches that never drew.
pub fn begin(dir: &Path) -> (Backend, bool) {
    let kept = kept(dir);
    let (backend, starts, fallback) = match read(&dir.join(MARKER)) {
        // The default has not drawn often enough: GLES, and a kept one counts from the start.
        Some((Backend::Default, n)) if n.unwrap_or(1) >= STARTS => {
            if kept.is_some() {
                write(&dir.join(KEPT), Backend::Gles, 0);
            }
            (Backend::Gles, 1, true)
        }
        // Once: the app may only have been closed early.
        Some((Backend::Default, _)) => (Backend::Default, STARTS, false),
        // The same on a GLES that has drawn before.
        Some((Backend::Gles, n)) if kept.is_some() && n.unwrap_or(1) < STARTS => (Backend::Gles, STARTS, false),
        // Nor on GLES: back to the default, and forget GLES.
        Some((Backend::Gles, _)) => {
            let _ = std::fs::remove_file(dir.join(KEPT));
            (Backend::Default, 1, false)
        }
        None => match kept {
            // The default once more: a launch that doesn't draw now goes straight back to GLES.
            Some(n) if n >= RETRY_AFTER => (Backend::Default, STARTS, false),
            Some(_) => (Backend::Gles, 1, false),
            None => (Backend::Default, 1, false),
        },
    };
    write(&dir.join(MARKER), backend, starts);
    (backend, fallback)
}

/// A frame is on screen: the marker goes; GLES is kept, with one more launch drawn on it, and a
/// default that draws needs nothing kept.
pub fn drew(dir: &Path, backend: Backend) {
    let _ = std::fs::remove_file(dir.join(MARKER));
    match backend {
        Backend::Default => {
            let _ = std::fs::remove_file(dir.join(KEPT));
        }
        Backend::Gles => write(&dir.join(KEPT), Backend::Gles, kept(dir).unwrap_or(0).saturating_add(1)),
    }
}

/// The graphics said they can't start on `backend` (not only a launch that ended early): the next
/// launch tries the other one at once, as [`error_text`] says.
pub fn failed(dir: &Path, backend: Backend) {
    write(&dir.join(MARKER), backend, STARTS);
}

/// The text [`ERROR_FILE`] holds for a launch that could not start.
pub fn error_text(version: &str, backend: Backend, error: &str) -> String {
    let next = match backend {
        Backend::Default => "The next launch tries OpenGL ES instead.",
        Backend::Gles => "OpenGL ES did not start either; the next launch tries the default again.",
    };
    format!(
        "SolidCraft {version} for Android could not start.\n\nGraphics: {}\nError: {error}\n\n{next}\n\
         Please attach this file to an issue: https://github.com/deveshrai/Solidcraft-Android-Port/issues\n",
        backend.name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("sc-android-startup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::create_dir_all(&d);
        d
    }

    /// Launches on `dir` that end before a frame is drawn, until one falls back to GLES.
    fn fall_back(d: &Path) {
        assert_eq!(begin(d), (Backend::Default, false), "a first launch starts on the default");
        assert_eq!(begin(d), (Backend::Default, false), "one launch closed early says little");
        assert_eq!(begin(d), (Backend::Gles, true), "two in a row: fall back");
    }

    #[test]
    fn launches_that_never_draw_make_the_next_one_try_gles_and_a_working_fallback_is_kept() {
        let d = dir("fallback");
        fall_back(&d);
        drew(&d, Backend::Gles);
        for _ in 1..RETRY_AFTER {
            assert_eq!(begin(&d), (Backend::Gles, false), "GLES worked, so it stays");
            drew(&d, Backend::Gles);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_kept_gles_gives_the_default_another_try_now_and_then() {
        let d = dir("retry");
        write(&d.join(KEPT), Backend::Gles, RETRY_AFTER);
        assert_eq!(begin(&d), (Backend::Default, false), "due: the default once more");
        assert_eq!(begin(&d), (Backend::Gles, true), "it never drew: straight back to GLES");
        drew(&d, Backend::Gles);
        assert_eq!(begin(&d), (Backend::Gles, false), "and not due again at once");
        write(&d.join(KEPT), Backend::Gles, RETRY_AFTER);
        let _ = std::fs::remove_file(d.join(MARKER));
        assert_eq!(begin(&d), (Backend::Default, false));
        drew(&d, Backend::Default);
        assert!(!d.join(KEPT).exists(), "the default draws: GLES is forgotten");
        assert_eq!(begin(&d), (Backend::Default, false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_earlier_releases_left_is_read() {
        let d = dir("earlier");
        let _ = std::fs::write(d.join(KEPT), "gles");
        assert_eq!(begin(&d), (Backend::Default, false), "kept for good by an earlier release: try the default");
        let _ = std::fs::remove_file(d.join(KEPT));
        let _ = std::fs::write(d.join(MARKER), "default");
        assert_eq!(begin(&d), (Backend::Default, false), "one launch without a frame");
        let _ = std::fs::write(d.join(MARKER), "gles");
        assert_eq!(begin(&d), (Backend::Default, false));
        for broken in ["", "vulkan 3", "gles -1", "default 99999999999"] {
            let _ = std::fs::write(d.join(MARKER), broken);
            let _ = std::fs::write(d.join(KEPT), broken);
            let _ = begin(&d);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn when_gles_never_draws_either_the_default_comes_back() {
        let d = dir("both");
        fall_back(&d);
        assert_eq!(begin(&d), (Backend::Default, false), "GLES failed too: back to the default");
        let _ = begin(&d);
        assert_eq!(begin(&d), (Backend::Gles, true), "and then GLES once more");
        drew(&d, Backend::Gles);
        assert_eq!(begin(&d), (Backend::Gles, false));
        assert_eq!(begin(&d), (Backend::Gles, false), "a GLES that has drawn gets a second launch");
        assert_eq!(begin(&d), (Backend::Default, false));
        assert!(!d.join(KEPT).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn graphics_that_say_they_cannot_start_move_the_next_launch_at_once() {
        let d = dir("failed");
        let (b, _) = begin(&d);
        failed(&d, b);
        let (b, fallback) = begin(&d);
        assert_eq!((b, fallback), (Backend::Gles, true));
        drew(&d, b);
        let (b, _) = begin(&d);
        failed(&d, b);
        assert_eq!(begin(&d), (Backend::Default, false), "as the error file says");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_launch_that_draws_leaves_nothing_behind() {
        let d = dir("ok");
        let (b, _) = begin(&d);
        drew(&d, b);
        assert!(!d.join(MARKER).exists());
        assert!(!d.join(KEPT).exists(), "the default needs nothing kept");
        assert_eq!(begin(&d), (Backend::Default, false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_error_file_says_what_failed_and_what_happens_next() {
        let t = error_text("0.30.1a", Backend::Default, "no suitable adapter");
        assert!(t.contains("0.30.1a") && t.contains("Graphics: default") && t.contains("no suitable adapter"));
        assert!(t.contains("tries OpenGL ES"));
        assert!(error_text("0.30.1a", Backend::Gles, "x").contains("tries the default again"));
    }
}
