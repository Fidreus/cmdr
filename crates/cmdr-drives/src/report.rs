//! An error the app should hear of: it goes through the app's own error log, which can raise an error
//! report, where a plain `log::error!` can't.

/// Where a `report_error!` was written.
#[derive(Debug, Clone, Copy)]
pub struct ErrorSite {
    /// The log target.
    pub target: &'static str,
    /// The module the line is in.
    pub module: &'static str,
    /// The line itself.
    pub line: u32,
    /// The message as it stands in the source, before anything is filled in: what the app tells kinds of
    /// error apart by.
    pub template: &'static str,
}

/// Raises an error the way the app's own `log_error!` does.
pub type ReportError = fn(ErrorSite, &str);

/// Logs an error that can raise an error report, from the line it's written on, through the
/// [`ReportError`] in hand.
macro_rules! report_error {
    ($report:expr, target: $target:expr, $template:literal $($arg:tt)*) => {
        ($report)(
            $crate::report::ErrorSite {
                target: $target,
                module: module_path!(),
                line: line!(),
                template: $template,
            },
            &format!($template $($arg)*),
        )
    };
}
pub(crate) use report_error;

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::ErrorSite;

    static HEARD: Mutex<Option<(&str, String)>> = Mutex::new(None);

    /// ❗ The template names the kind of error in a report, so it must never hold what the line is about.
    #[test]
    fn a_line_hands_its_literal_over_beside_the_message() {
        fn hear(site: ErrorSite, message: &str) {
            *HEARD.lock().expect("no poison in a test") = Some((site.template, message.to_string()));
        }
        let volume = "test_volume_1";
        report_error!(hear as fn(ErrorSite, &str), target: "drive_release", "couldn't stop {volume}: {}", 5);
        assert_eq!(
            HEARD.lock().expect("no poison in a test").take(),
            Some((
                "couldn't stop {volume}: {}",
                "couldn't stop test_volume_1: 5".to_string()
            ))
        );
    }
}
