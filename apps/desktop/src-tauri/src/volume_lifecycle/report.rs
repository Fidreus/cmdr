//! An error the app should hear of: it goes through the app's own error log, which can raise an error
//! report, where a plain `log::error!` can't.

/// Where a [`report_error!`] was written.
#[derive(Debug, Clone, Copy)]
pub struct ErrorSite {
    /// The log target.
    pub target: &'static str,
    /// The module the line is in.
    pub module: &'static str,
    /// The line itself.
    pub line: u32,
}

/// Raises an error the way the app's own `log_error!` does.
pub type ReportError = fn(ErrorSite, &str);

/// Logs an error that can raise an error report, from the line it's written on, through the
/// [`ReportError`] in hand.
macro_rules! report_error {
    ($report:expr, target: $target:expr, $($arg:tt)+) => {
        ($report)(
            $crate::volume_lifecycle::report::ErrorSite {
                target: $target,
                module: module_path!(),
                line: line!(),
            },
            &format!($($arg)+),
        )
    };
}
pub(crate) use report_error;
