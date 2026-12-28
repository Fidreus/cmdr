//! Until when a license's updates run, what the person chose for afterwards, and the two questions
//! that hang on it: may this update be installed, and does the license cover the version that runs?
//! Pure, so every hostile case is a test.
//!
//! ❗ Every comparison is between a release's date and the window, ❌ never "now": a wrong clock must
//! not end a window early. And whatever isn't known takes nothing away.

use jiff::civil::Date;
use jiff::tz::Offset;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A calendar day in UTC, `YYYY-MM-DD` on disk and over IPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct UtcDay(Date);

impl UtcDay {
    /// `None` for anything but a day that exists, as `YYYY-MM-DD`.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let bytes = raw.as_bytes();
        let has_the_shape = bytes.len() == 10
            && bytes.iter().enumerate().all(|(at, byte)| match at {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            });
        if !has_the_shape {
            return None;
        }
        raw.parse().ok().map(Self)
    }

    /// The day of an instant in Unix seconds. `None` when it's outside every calendar.
    pub(crate) fn of_unix(seconds: i64) -> Option<Self> {
        let instant = jiff::Timestamp::from_second(seconds).ok()?;
        Some(Self(Offset::UTC.to_datetime(instant).date()))
    }

    /// The day before, or the same one at the very start of the calendar.
    pub(super) fn day_before(self) -> Self {
        Self(self.0.yesterday().unwrap_or(self.0))
    }
}

impl std::fmt::Display for UtcDay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<UtcDay> for String {
    fn from(day: UtcDay) -> Self {
        day.to_string()
    }
}

impl TryFrom<String> for UtcDay {
    type Error = String;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(&raw).ok_or_else(|| format!("{raw:?} isn't a day"))
    }
}

/// Until when a license includes updates. ❗ Three answers, and `Unknown` is ❌ never `Forever`: it
/// takes nothing away, and it promises nothing either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum UpdateWindow {
    /// Every release up to and including this UTC day.
    Until {
        #[specta(type = String)]
        last_day: UtcDay,
    },
    Forever,
    /// No server said so yet, or not readably.
    #[default]
    Unknown,
}

impl UpdateWindow {
    /// What `updatesUntil` in a signed answer says: a day, `null` for forever. A missing field (an
    /// older server, or one that doesn't know) and one that doesn't read are both unknown.
    pub(super) fn from_answer(field: Option<&Value>) -> Self {
        match field {
            None => Self::Unknown,
            Some(Value::Null) => Self::Forever,
            Some(value) => match value.as_str().and_then(UtcDay::parse) {
                Some(last_day) => Self::Until { last_day },
                None => {
                    log::warn!("The license server's end of updates doesn't read, so it's unknown");
                    Self::Unknown
                }
            },
        }
    }
}

/// What the person wants with updates their license doesn't include.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChoice {
    /// Install them. Those versions run as Personal.
    PersonalUse,
    /// Don't. The commercial license stays valid for the version they have.
    StayOnVersion,
}

/// The newest update held back so far, and whether the question about it was shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HeldUpdate {
    pub version: String,
    pub asked: bool,
}

/// What Cmdr remembers about one license's updates. ❗ Always stored under the license it's about,
/// so another key never inherits it (`update_slot.rs`, `managed_slot.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct UpdateRecord {
    pub window: UpdateWindow,
    pub choice: Option<UpdateChoice>,
    pub held: Option<HeldUpdate>,
    /// The last version Cmdr installed by itself without knowing whether the license includes it.
    /// Nobody was asked, so it keeps the commercial license whatever turns out later.
    pub installed_unasked: Option<String>,
}

/// Why an update waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum HoldReason {
    /// The license doesn't include it, and the person hasn't said what to do.
    AwaitingChoice,
    /// They chose to stay on their version.
    StayingOnVersion,
}

/// Whether an update may be installed, as far as the license goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateGate {
    /// The license includes it, or there's no window to ask about.
    Included,
    /// Nobody can say, so it's allowed.
    Unknown,
    /// Not included, and it goes on for personal use: chosen, or what this version already is.
    PersonalUse,
    Held {
        reason: HoldReason,
        last_day: UtcDay,
    },
}

impl UpdateRecord {
    /// Takes in what a verified answer says, and returns whether anything changed. An answer that
    /// doesn't say leaves what's known. A choice is about the window it was made for, so another
    /// window (a renewal) starts without one.
    pub fn learn(&mut self, window: UpdateWindow) -> bool {
        if window == UpdateWindow::Unknown || window == self.window {
            return false;
        }
        self.window = window;
        self.choice = None;
        self.held = None;
        true
    }

    /// Whether the license covers `version`, which came out on `released`.
    pub fn covers(&self, version: &str, released: Option<UtcDay>) -> bool {
        let is_past = matches!(
            (self.window, released),
            (UpdateWindow::Until { last_day }, Some(released)) if released > last_day
        );
        !is_past || self.installed_unasked.as_deref() == Some(version)
    }

    /// Whether the update `version`, released on `released`, may be installed. `covers_running`: whether
    /// the license covers the version that runs; when not, a newer one changes nothing about it.
    pub fn gate(&self, version: &str, released: Option<UtcDay>, covers_running: bool) -> UpdateGate {
        let last_day = match self.window {
            UpdateWindow::Forever => return UpdateGate::Included,
            UpdateWindow::Unknown => return UpdateGate::Unknown,
            UpdateWindow::Until { last_day } => last_day,
        };
        if released.is_some_and(|released| released <= last_day) {
            return UpdateGate::Included;
        }
        let held = |reason| UpdateGate::Held { reason, last_day };
        match self.choice {
            // ❗ Before asking whether the date is known: they said no updates, so one nobody can date
            // waits too.
            Some(UpdateChoice::StayOnVersion) => held(HoldReason::StayingOnVersion),
            // Already installed, and the license covers it, so there's nothing left to ask.
            _ if self.installed_unasked.as_deref() == Some(version) => UpdateGate::Included,
            Some(UpdateChoice::PersonalUse) => UpdateGate::PersonalUse,
            None if !covers_running => UpdateGate::PersonalUse,
            None if released.is_none() => UpdateGate::Unknown,
            None => held(HoldReason::AwaitingChoice),
        }
    }

    /// Notes that `version` is held back, and returns whether to ask about it: once per version.
    pub fn hold(&mut self, version: &str) -> bool {
        let asked = self
            .held
            .as_ref()
            .is_some_and(|held| held.version == version && held.asked);
        self.held = Some(HeldUpdate {
            version: version.to_string(),
            asked,
        });
        !asked
    }
}

#[cfg(test)]
#[path = "update_window_test.rs"]
mod tests;
