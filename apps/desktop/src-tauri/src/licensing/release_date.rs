//! When a version of Cmdr came out, for asking whether a license covers it.
//!
//! Two sources, the better one first:
//!
//! 1. **The manifest's `pub_date`**, remembered from every update check: the date the update was
//!    offered under, so the version means the same after the restart as it did when the person chose.
//! 2. **The changelog this build carries**, which dates every version, however it got here: installed
//!    by hand, rebuilt, or re-signed. ❌ Never the build date, which a rebuild moves.
//!
//! Neither known: the date is unknown, which takes nothing away.

use std::collections::BTreeMap;

use semver::Version;
use tauri::{AppHandle, Runtime};

use crate::licensing::key_storage::{self, save_license_file};
use crate::licensing::update_window::UtcDay;

/// Version → the day it was published, for the running version and the newer ones a check named.
const STORE_KEY: &str = "release_dates";

type Dates = BTreeMap<String, UtcDay>;

/// The version that runs.
pub(super) fn running() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Remembers when the manifest says `version` was published.
pub(super) fn learn<R: Runtime>(app: &AppHandle<R>, version: &Version, published_at: Option<i64>) {
    let Some(day) = published_at.and_then(UtcDay::of_unix) else {
        return;
    };
    let Ok(store) = key_storage::license_store(app) else {
        return;
    };
    let before = read(&store);
    let after = with(before.clone(), running(), version, day);
    if after != before {
        store.set(STORE_KEY, serde_json::json!(after));
        save_license_file(&store);
    }
}

/// `dates` with `version` published on `day`, and without the versions older than `running`. The
/// earliest day wins: publishing the same version again mustn't take it out of anyone's window.
fn with(mut dates: Dates, running: &str, version: &Version, day: UtcDay) -> Dates {
    let Ok(running) = Version::parse(running) else {
        return dates;
    };
    dates.retain(|known, _| Version::parse(known).is_ok_and(|known| known >= running));
    if *version >= running {
        dates
            .entry(version.to_string())
            .and_modify(|known| *known = day.min(*known))
            .or_insert(day);
    }
    dates
}

fn read<R: Runtime>(store: &tauri_plugin_store::Store<R>) -> Dates {
    store
        .get(STORE_KEY)
        .and_then(|stored| serde_json::from_value(stored).ok())
        .unwrap_or_default()
}

/// The day the running version came out, if anything says.
pub(super) fn of_running<R: Runtime>(app: &AppHandle<R>) -> Option<UtcDay> {
    key_storage::license_store(app)
        .ok()
        .and_then(|store| read(&store).get(running()).copied())
        .or_else(from_changelog)
}

/// The day the changelog in this build gives the running version, minus one: the release script
/// writes the day of whoever releases, which can be ahead of UTC. A version is published after its
/// changelog is written, so this never says "too late" about a release the manifest would call in time.
pub(super) fn from_changelog() -> Option<UtcDay> {
    crate::whats_new::release_date(running())
        .and_then(UtcDay::parse)
        .map(UtcDay::day_before)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(raw: &str) -> UtcDay {
        UtcDay::parse(raw).expect("a test day")
    }

    fn version(raw: &str) -> Version {
        Version::parse(raw).expect("a test version")
    }

    #[test]
    fn keeps_the_running_version_and_what_may_come_next() {
        let mut dates = Dates::new();
        for (name, on) in [
            ("0.69.0", "2027-10-01"),
            ("0.70.0", "2027-10-20"),
            ("0.71.0", "2027-10-30"),
        ] {
            dates = with(dates, "0.70.0", &version(name), day(on));
        }
        assert_eq!(dates.keys().collect::<Vec<_>>(), ["0.70.0", "0.71.0"]);

        dates = with(dates, "0.71.0", &version("0.71.0"), day("2027-10-30"));
        assert_eq!(dates.keys().collect::<Vec<_>>(), ["0.71.0"]);
    }

    #[test]
    fn publishing_a_version_again_never_makes_it_newer() {
        let first = with(Dates::new(), "0.70.0", &version("0.70.0"), day("2027-10-20"));
        let again = with(first.clone(), "0.70.0", &version("0.70.0"), day("2028-03-01"));
        assert_eq!(again, first);
        let earlier = with(first, "0.70.0", &version("0.70.0"), day("2027-10-19"));
        assert_eq!(earlier["0.70.0"], day("2027-10-19"));
    }

    /// Every build of a version, a rebuilt or re-signed one included, knows its release from the
    /// changelog it carries.
    #[test]
    fn this_build_knows_when_its_version_came_out() {
        assert!(from_changelog().is_some());
    }
}
