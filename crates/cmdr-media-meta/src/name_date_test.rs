//! The date a camera's or phone's file name carries: the common spellings, the
//! precision each one has, and the look-alikes that are no date.

use jiff::civil::date;

use crate::name_date::{NameDate, date_in_name};
use crate::test_fixtures::at;

fn moment(name: &str) -> Option<jiff::civil::DateTime> {
    match date_in_name(name)? {
        NameDate::Moment(moment) => Some(moment),
        NameDate::Day(day) => panic!("{name:?} read as the day {day}, not a moment"),
    }
}

fn day(name: &str) -> Option<jiff::civil::Date> {
    match date_in_name(name)? {
        NameDate::Day(day) => Some(day),
        NameDate::Moment(moment) => panic!("{name:?} read as the moment {moment}, not a day"),
    }
}

#[test]
fn camera_and_phone_names_with_a_time_are_moments() {
    let expected = Some(at(2026, 11, 28, 14, 30, 12));
    for name in [
        "IMG_20261128_143012.jpg",
        "PXL_20261128_143012345.jpg",
        "PXL_20261128_143012345.MP.jpg",
        "20261128_143012.jpg",
        "VID_20261128_143012.mp4",
        "Screenshot_20261128-143012.png",
        "20261128143012.jpg",
        "2026-11-28 14.30.12.jpg",
        "Screenshot 2026-11-28 at 14.30.12.png",
        "Photo 2026-11-28 14-30-12.heic",
        "2026-11-28T14:30:12.jpg",
        "2026-11-28_14-30-12.jpg",
    ] {
        assert_eq!(moment(name), expected, "{name}");
    }
}

#[test]
fn a_name_with_a_date_alone_is_a_day_never_a_midnight() {
    let expected = Some(date(2026, 11, 28));
    for name in [
        "IMG-20261128-WA0001.jpg",
        "VID-20261128-WA0003.mp4",
        "2026-11-28.jpg",
        "test_event 2026-11-28 (3).jpg",
        "20261128.jpg",
        "2026-11-28 1430.jpg",
    ] {
        assert_eq!(day(name), expected, "{name}");
    }
}

#[test]
fn names_without_a_date_say_none() {
    for name in [
        "IMG_1234.JPG",
        "DSC01234.ARW",
        "photo.jpg",
        "12345678.jpg",
        "1764340212000.jpg",
        "IMG_20261340_143012.jpg",
        "IMG_20260230_143012.jpg",
        "2026-13-01.jpg",
        "126-11-28.jpg",
        "",
        ".jpg",
    ] {
        assert_eq!(date_in_name(name), None, "{name}");
    }
}

#[test]
fn an_impossible_time_keeps_the_day() {
    assert_eq!(day("IMG_20261128_256012.jpg"), Some(date(2026, 11, 28)));
    assert_eq!(day("2026-11-28 25.30.12.jpg"), Some(date(2026, 11, 28)));
}

#[test]
fn the_first_date_in_a_name_wins() {
    assert_eq!(
        moment("IMG_20261128_143012 copy 2026-12-01.jpg"),
        Some(at(2026, 11, 28, 14, 30, 12))
    );
}

#[test]
fn a_digit_run_longer_than_a_date_is_no_date() {
    // A run is read whole: eight digits inside a longer number are an id, not a date.
    assert_eq!(date_in_name("IMG_920261128_143012.jpg"), None);
    assert_eq!(date_in_name("2026112814301299999.jpg"), None);
}

#[test]
fn years_outside_photography_are_no_date() {
    assert_eq!(date_in_name("18991231_120000.jpg"), None);
    assert_eq!(date_in_name("21011231_120000.jpg"), None);
}

#[test]
fn hostile_names_never_panic() {
    for name in [
        "2026-11-",
        "2026-11-2",
        "20261128_",
        "20261128_14",
        "２０２６-１１-２８.jpg",
        "2026-11-28 14.30.",
        "é2026-11-28é",
    ] {
        let _ = date_in_name(name);
    }
    assert_eq!(day("é2026-11-28é.jpg"), Some(date(2026, 11, 28)));
}
