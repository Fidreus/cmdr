//! Whether this launch wants no window: started at login (David's call on #1991: the login item
//! starts Cmdr in the menu bar, with no window), or started with `--background` (the Windows
//! and Linux login entries pass it, and `cmdr` can wake Cmdr this way). Only honored while
//! background mode is on (`super::init`): with it off, a windowless Cmdr would have no way back.

/// The argument that asks for a launch with no window.
pub(crate) const BACKGROUND_ARG: &str = "--background";

/// Whether this launch asked for no window.
pub(super) fn wants_no_window() -> bool {
    asked_by_args(std::env::args()) || super::platform::launched_as_login_item()
}

fn asked_by_args(args: impl Iterator<Item = String>) -> bool {
    args.skip(1).any(|arg| arg == BACKGROUND_ARG)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> impl Iterator<Item = String> {
        list.iter()
            .map(|arg| (*arg).to_string())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn the_background_argument_asks_for_no_window() {
        assert!(asked_by_args(args(&[
            "/Applications/Cmdr.app/Contents/MacOS/Cmdr",
            "--background"
        ])));
    }

    #[test]
    fn a_plain_launch_wants_a_window() {
        assert!(!asked_by_args(args(&["/Applications/Cmdr.app/Contents/MacOS/Cmdr"])));
    }

    /// The program's own path is never an argument, whatever it's called.
    #[test]
    fn the_program_path_is_not_an_argument() {
        assert!(!asked_by_args(args(&["--background"])));
    }
}
