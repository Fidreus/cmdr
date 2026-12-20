//! The one clock value the crate speaks: wall-clock milliseconds the caller reads and passes in.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Milliseconds since the Unix epoch. The crate never reads a clock: every rule takes the `now` its caller read, so
/// a test sets the instant it wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnixMillis(pub u64);

impl UnixMillis {
    /// This instant plus `by`, saturating at the far end of time.
    pub fn plus(self, by: Duration) -> UnixMillis {
        UnixMillis(self.0.saturating_add(u64::try_from(by.as_millis()).unwrap_or(u64::MAX)))
    }

    /// How long ago `earlier` was; zero when it isn't earlier.
    pub fn since(self, earlier: UnixMillis) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plus_and_since_agree_and_saturate() {
        let t = UnixMillis(1_000);
        assert_eq!(t.plus(Duration::from_secs(2)), UnixMillis(3_000));
        assert_eq!(UnixMillis(3_000).since(t), Duration::from_secs(2));
        assert_eq!(t.since(UnixMillis(3_000)), Duration::ZERO);
        assert_eq!(UnixMillis(u64::MAX).plus(Duration::from_secs(1)), UnixMillis(u64::MAX));
    }
}
