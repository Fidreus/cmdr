//! A soft hook that slows a listing's whole-folder tag read, so "Loading metadata…" stays on screen long
//! enough to look at, QA, and press Escape in. Re-exported from `test_mode` (the one place every test hook is
//! listed); split out only to keep that file under its length limit.
//!
//! Honored by dev builds (`pnpm dev`) and `playwright-e2e` builds. A shipped release build answers `None` at
//! compile time ([`HONORED`]), so it never reads the variable. **Strictly additive**: a delay, nothing else.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering};

/// Runtime override, settable via the `set_test_tag_read_delay` IPC command (feature-gated to
/// `playwright-e2e`). `-1` means unset, `0` pins no delay, any other value is milliseconds.
static OVERRIDE: AtomicI64 = AtomicI64::new(-1);

/// Whether this build honors the delay at all.
const HONORED: bool = cfg!(any(debug_assertions, feature = "playwright-e2e"));

/// How long every chunk of a listing's whole-folder tag read (the sweep and a Tags sort's hold) waits before
/// it reads: the `set_test_tag_read_delay` IPC override wins, then `CMDR_E2E_TAG_READ_DELAY_MS` (read once per
/// process), then nothing. The visible-range read and the watcher's re-reads are never slowed, so the rows on
/// screen keep their tags while the hold runs.
///
/// E2E and QA folders are small, so a Tags sort settles before anyone can look at "Loading metadata…" or press
/// Escape in it. At 500 rows per chunk, `CMDR_E2E_TAG_READ_DELAY_MS=1000` on a 5,000-row folder holds it for
/// about 10 s.
pub fn e2e_tag_read_delay_ms() -> Option<u64> {
    delay_from(HONORED, OVERRIDE.load(Ordering::Relaxed), || {
        static ENV: OnceLock<Option<u64>> = OnceLock::new();
        *ENV.get_or_init(|| {
            std::env::var("CMDR_E2E_TAG_READ_DELAY_MS")
                .ok()
                .and_then(|s| s.parse().ok())
        })
    })
}

/// Pure core of [`e2e_tag_read_delay_ms`], so a test can read the release arm and the override's order.
fn delay_from(honored: bool, override_val: i64, env: impl FnOnce() -> Option<u64>) -> Option<u64> {
    if !honored {
        return None;
    }
    if override_val > 0 {
        return Some(override_val as u64);
    }
    if override_val == 0 {
        return None;
    }
    env().filter(|ms| *ms > 0)
}

/// Sets the IPC-driven override. `None` clears it and falls back to the env var; `Some(0)` pins "no delay"
/// whatever the env var says.
#[cfg(feature = "playwright-e2e")]
pub fn set_tag_read_delay_override(ms: Option<u64>) {
    let v = match ms {
        Some(n) => n.min(i64::MAX as u64) as i64,
        None => -1,
    };
    OVERRIDE.store(v, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delay_is_off_in_a_release_build_and_the_override_wins_elsewhere() {
        let env = || Some(250);
        assert_eq!(delay_from(false, 900, env), None, "a release build never delays");
        assert_eq!(delay_from(true, -1, env), Some(250), "the env var is the fallback");
        assert_eq!(delay_from(true, 900, env), Some(900), "the override wins");
        assert_eq!(delay_from(true, 0, env), None, "zero pins no delay");
        assert_eq!(delay_from(true, -1, || Some(0)), None);
        assert_eq!(delay_from(true, -1, || None), None);
    }
}
