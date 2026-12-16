//! The date a file's NAME carries, the way cameras, phones, and messaging apps
//! write it: `IMG_20261128_143012`, `PXL_20261128_143012345`,
//! `20261128_143012`, `IMG-20261128-WA0001` (WhatsApp: a day only),
//! `2026-11-28 14.30.12`, `Screenshot 2026-11-28 at 14.30.12`.
//!
//! Pure text, no I/O: a name is free to read where the file's bytes may not be
//! (inside an archive, on a slow share). A name with a day and no time is a
//! [`NameDate::Day`], never a midnight [`NameDate::Moment`]: precision is what the
//! name says, not what a timestamp type would invent.

use jiff::civil::{Date, DateTime, Time};

/// A date a name carries, as precise as the name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameDate {
    /// The name says the day and no time (`IMG-20261128-WA0001`).
    Day(Date),
    /// The name says the day and the time to the second, the camera's wall clock.
    Moment(DateTime),
}

impl NameDate {
    /// The day, whatever the precision.
    pub fn day(self) -> Date {
        match self {
            Self::Day(day) => day,
            Self::Moment(moment) => moment.date(),
        }
    }
}

/// The years a photo's name may claim. A digit run outside them is an id or a
/// counter, not a date (`12345678`, `18991231`).
const YEARS: std::ops::RangeInclusive<i16> = 1970..=2100;

/// The first date in `file_name`, its extension included in the scan (it holds
/// no digits that matter). `None` when no digit run reads as a valid date.
///
/// A digit run is read whole: eight digits are `YYYYMMDD`, fourteen are
/// `YYYYMMDDHHMMSS`, and any other length is no compact date (a run of nine is
/// an id with a date-shaped tail, not a date). A compact day may be followed by
/// one `_` or `-` and a run of six to nine digits, `HHMMSS` plus a phone's
/// milliseconds. A dashed day is `YYYY-MM-DD`, then optionally a space, `_`,
/// `-`, `T`, or ` at `, and `HH.MM.SS` with `.`, `:`, or `-` between. A day
/// whose time doesn't read is still that day.
pub fn date_in_name(file_name: &str) -> Option<NameDate> {
    let bytes = file_name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let run_end = digit_run_end(bytes, i);
        if let Some(found) = compact_at(bytes, i, run_end).or_else(|| dashed_at(bytes, i, run_end)) {
            return Some(found);
        }
        i = run_end;
    }
    None
}

/// Where the digit run starting at `start` ends.
fn digit_run_end(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|b| !b.is_ascii_digit())
        .map_or(bytes.len(), |n| start + n)
}

/// `bytes[range]` as a number; the caller passed digits only.
fn number(bytes: &[u8], from: usize, to: usize) -> Option<i32> {
    std::str::from_utf8(bytes.get(from..to)?).ok()?.parse().ok()
}

fn day_of(year: i32, month: i32, day: i32) -> Option<Date> {
    let year = i16::try_from(year).ok().filter(|y| YEARS.contains(y))?;
    Date::new(year, i8::try_from(month).ok()?, i8::try_from(day).ok()?).ok()
}

fn time_of(hour: i32, minute: i32, second: i32) -> Option<Time> {
    Time::new(
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second).ok()?,
        0,
    )
    .ok()
}

/// A compact date: `YYYYMMDD` (then maybe `_HHMMSS…` or `-HHMMSS…`), or
/// `YYYYMMDDHHMMSS`, as the whole digit run `[start, run_end)`.
fn compact_at(bytes: &[u8], start: usize, run_end: usize) -> Option<NameDate> {
    let n = |from: usize, to: usize| number(bytes, start + from, start + to);
    match run_end - start {
        14 => {
            let day = day_of(n(0, 4)?, n(4, 6)?, n(6, 8)?)?;
            Some(match time_of(n(8, 10)?, n(10, 12)?, n(12, 14)?) {
                Some(time) => NameDate::Moment(day.to_datetime(time)),
                None => NameDate::Day(day),
            })
        }
        8 => {
            let day = day_of(n(0, 4)?, n(4, 6)?, n(6, 8)?)?;
            let time = match bytes.get(run_end) {
                Some(b'_' | b'-') if bytes.get(run_end + 1).is_some_and(u8::is_ascii_digit) => {
                    let time_start = run_end + 1;
                    let time_end = digit_run_end(bytes, time_start);
                    (6..=9).contains(&(time_end - time_start)).then(|| {
                        let t = |from: usize| number(bytes, time_start + from, time_start + from + 2);
                        time_of(t(0)?, t(2)?, t(4)?)
                    })
                }
                _ => None,
            }
            .flatten();
            Some(match time {
                Some(time) => NameDate::Moment(day.to_datetime(time)),
                None => NameDate::Day(day),
            })
        }
        _ => None,
    }
}

/// A dashed date `YYYY-MM-DD` starting at `start` (whose digit run ends at
/// `run_end`), then maybe its time.
fn dashed_at(bytes: &[u8], start: usize, run_end: usize) -> Option<NameDate> {
    if run_end - start != 4 {
        return None;
    }
    let field = |at: usize, len: usize| -> Option<i32> {
        let end = at + len;
        let digits = bytes.get(at..end)?.iter().all(u8::is_ascii_digit);
        // The field is the whole run: `2026-11-280` is no date.
        let whole = !bytes.get(end).is_some_and(u8::is_ascii_digit);
        (digits && whole).then(|| number(bytes, at, end)).flatten()
    };
    let dash = |at: usize| bytes.get(at) == Some(&b'-');
    if !(dash(start + 4) && dash(start + 7)) {
        return None;
    }
    let day = day_of(field(start, 4)?, field(start + 5, 2)?, field(start + 8, 2)?)?;
    let after_day = start + 10;
    let time = time_start(bytes, after_day).and_then(|at| {
        let sep = |pos: usize| matches!(bytes.get(pos), Some(b'.' | b':' | b'-'));
        if !(sep(at + 2) && sep(at + 5)) {
            return None;
        }
        time_of(field(at, 2)?, field(at + 3, 2)?, field(at + 6, 2)?)
    });
    Some(match time {
        Some(time) => NameDate::Moment(day.to_datetime(time)),
        None => NameDate::Day(day),
    })
}

/// Where a time after a dashed day starts: past one ` `, `_`, `-`, or `T`, or
/// past ` at ` (macOS's screenshot names).
fn time_start(bytes: &[u8], after_day: usize) -> Option<usize> {
    let rest = bytes.get(after_day..)?;
    if rest.starts_with(b" at ") {
        return Some(after_day + 4);
    }
    matches!(rest.first(), Some(b' ' | b'_' | b'-' | b'T')).then_some(after_day + 1)
}
