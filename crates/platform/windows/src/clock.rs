//! The Windows clock and calendar behind the neutral [`UtcTicks`]: the system
//! time, local calendar input for an AlwaysOn expiry and local date text.
//! `UtcTicks` and `FILETIME` share an epoch and unit, so the conversion is exact.
use powerkit_core::always_on::LocalExpiry;
use powerkit_core::media_renamer::time::WallClock;
use powerkit_core::primitives::UtcTicks;
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::{
        SystemInformation::GetSystemTimeAsFileTime,
        Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
            GetTimeZoneInformationForYear, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
            SystemTimeToTzSpecificLocalTimeEx, TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
            TzSpecificLocalTimeToSystemTime,
        },
    },
};

const TICKS_PER_SECOND: i64 = 10_000_000;
/// FILETIME ticks at 1970-01-01 UTC.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_MINUTE: i64 = 600_000_000;
const TICKS_PER_DAY: i64 = 24 * 60 * TICKS_PER_MINUTE;

pub fn now_utc() -> UtcTicks {
    let mut time = FILETIME::default();
    // SAFETY: writes one FILETIME into a live local.
    unsafe { GetSystemTimeAsFileTime(&mut time) };
    UtcTicks(ticks(time))
}
/// A file time as `std::os::windows::fs::MetadataExt` reports it.
pub fn file_time(raw: u64) -> UtcTicks {
    UtcTicks(raw as i64)
}
fn ticks(time: FILETIME) -> i64 {
    ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) as i64
}
fn filetime(ticks: i64) -> FILETIME {
    FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks as u64 >> 32) as u32,
    }
}
/// Calendar fields of a tick count, without any time zone conversion.
fn fields(ticks: i64) -> Option<SYSTEMTIME> {
    let mut fields = SYSTEMTIME::default();
    // SAFETY: both pointers reference live locals for the duration of the call.
    (unsafe { FileTimeToSystemTime(&filetime(ticks), &mut fields) } != 0).then_some(fields)
}
fn from_fields(fields: &SYSTEMTIME) -> Option<i64> {
    let mut time = FILETIME::default();
    // SAFETY: both pointers reference live locals for the duration of the call.
    (unsafe { SystemTimeToFileTime(fields, &mut time) } != 0).then(|| ticks(time))
}
fn to_local(utc: i64) -> Option<SYSTEMTIME> {
    let mut local = SYSTEMTIME::default();
    // SAFETY: a null zone selects the current one; pointers reference live locals.
    (unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &fields(utc)?, &mut local) } != 0)
        .then_some(local)
}
fn to_utc(local: &SYSTEMTIME) -> Option<i64> {
    let mut utc = SYSTEMTIME::default();
    // SAFETY: a null zone selects the current one; pointers reference live locals.
    if unsafe { TzSpecificLocalTimeToSystemTime(std::ptr::null(), local, &mut utc) } == 0 {
        return None;
    }
    from_fields(&utc)
}
/// The calendar fields used to preserve a chosen end time across time-zone changes.
pub fn local_expiry(target: UtcTicks) -> Option<LocalExpiry> {
    let mut local = SYSTEMTIME::default();
    // SAFETY: null selects the system's dynamic zone. The input and output
    // live for this synchronous calendar conversion, which has no thread affinity.
    (unsafe { SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &fields(target.0)?, &mut local) }
        != 0)
        .then(|| local_minute_fields(&local))
}

fn local_minute_fields(local: &SYSTEMTIME) -> LocalExpiry {
    LocalExpiry {
        year: local.wYear,
        month: local.wMonth,
        day: local.wDay,
        minute_of_day: local.wHour * 60 + local.wMinute,
    }
}

/// A calendar value with no UTC offset. Adding a day to this number advances
/// the local date by one even when the corresponding real day is 23 or 25 hours.
fn calendar_ticks(local: LocalExpiry) -> Option<i64> {
    from_fields(&SYSTEMTIME {
        wYear: local.year,
        wMonth: local.month,
        wDay: local.day,
        wHour: local.minute_of_day / 60,
        wMinute: local.minute_of_day % 60,
        ..Default::default()
    })
}

fn zone_for_year(year: u16) -> Option<TIME_ZONE_INFORMATION> {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: null selects the current zone for the requested local year.
    // Windows only fills the live stack value during this thread-neutral query.
    (unsafe { GetTimeZoneInformationForYear(year, std::ptr::null(), &mut zone) } != 0)
        .then_some(zone)
}

/// Try both possible offsets and require an exact round trip. Missing minutes
/// have no match. Repeated minutes use the earliest match after `after`.
fn resolve_minute(
    local: LocalExpiry,
    zone: &TIME_ZONE_INFORMATION,
    after: UtcTicks,
) -> Option<UtcTicks> {
    let calendar = calendar_ticks(local)?;
    let biases = [zone.StandardBias, zone.DaylightBias];
    let offsets: &[i32] = if zone.StandardDate.wMonth == 0 {
        &[0]
    } else {
        &biases
    };
    offsets
        .iter()
        .filter_map(|extra| {
            let offset = i64::from(zone.Bias.checked_add(*extra)?);
            let utc = UtcTicks(calendar.checked_add(offset * TICKS_PER_MINUTE)?);
            if utc <= after {
                return None;
            }
            let mut checked = SYSTEMTIME::default();
            // SAFETY: zone, UTC input and local output are live for the synchronous
            // conversion. These calendar functions can run on any thread.
            let ok =
                unsafe { SystemTimeToTzSpecificLocalTime(zone, &fields(utc.0)?, &mut checked) };
            (ok != 0 && local_minute_fields(&checked) == local).then_some(utc)
        })
        .min()
}

fn next_time(
    today: LocalExpiry,
    minute_of_day: u16,
    now: UtcTicks,
    zone: impl Fn(u16) -> Option<TIME_ZONE_INFORMATION>,
) -> Option<UtcTicks> {
    let local = LocalExpiry {
        minute_of_day,
        ..today
    };
    let target = resolve_minute(local, &zone(local.year)?, now);
    if target.is_some() || minute_of_day > today.minute_of_day {
        // A future minute skipped by daylight saving must not silently roll forward.
        return target;
    }
    let tomorrow = fields(calendar_ticks(local)?.checked_add(TICKS_PER_DAY)?)?;
    resolve_minute(local_minute_fields(&tomorrow), &zone(tomorrow.wYear)?, now)
}

/// Launch, picker and time-zone changes all choose the first future match.
/// Only an undated time may roll to tomorrow, even across a new year.
pub fn expiry_utc(local: LocalExpiry, now: UtcTicks) -> Option<UtcTicks> {
    if (local.year, local.month, local.day) == (0, 0, 0) {
        next_time(local_expiry(now)?, local.minute_of_day, now, zone_for_year)
    } else {
        resolve_minute(local, &zone_for_year(local.year)?, now)
    }
}
/// The next wall-clock instant for a local date and time of day.
///
/// `date` is any instant on the chosen local day (DatePicker output). Without a
/// date, a time that already passed today means tomorrow. Returns `None` for a
/// target that is not in the future.
pub fn expiry_target(
    date: Option<UtcTicks>,
    minute_of_day: u32,
    now: UtcTicks,
) -> Option<UtcTicks> {
    let minute_of_day = u16::try_from(minute_of_day).ok()?;
    match date {
        Some(date) => expiry_utc(
            LocalExpiry {
                minute_of_day,
                ..local_expiry(date)?
            },
            now,
        ),
        None => next_time(local_expiry(now)?, minute_of_day, now, zone_for_year),
    }
}
/// "18:30" for today, otherwise "2026-11-16 18:30" in local time.
pub fn label(target: UtcTicks, now: UtcTicks) -> String {
    let (Some(at), Some(today)) = (local_expiry(target), local_expiry(now)) else {
        return String::new();
    };
    let time = format!("{:02}:{:02}", at.minute_of_day / 60, at.minute_of_day % 60);
    if (at.year, at.month, at.day) == (today.year, today.month, today.day) {
        time
    } else {
        format!("{:04}-{:02}-{:02} {time}", at.year, at.month, at.day)
    }
}
/// "2026-11-16" in local time, for package install and update dates.
pub fn local_date(utc: UtcTicks) -> Option<String> {
    (utc.0 > 0).then_some(())?;
    let at = to_local(utc.0)?;
    (at.wYear >= 1980).then(|| format!("{:04}-{:02}-{:02}", at.wYear, at.wMonth, at.wDay))
}
pub fn filetime_local_date(time: FILETIME) -> Option<String> {
    local_date(UtcTicks(ticks(time)))
}
/// "2026-11-16 18:30" in local time, for history rows and check times.
pub fn local_stamp(utc: UtcTicks) -> String {
    to_local(utc.0)
        .map(|at| {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                at.wYear, at.wMonth, at.wDay, at.wHour, at.wMinute
            )
        })
        .unwrap_or_default()
}
/// Inverse of `local_stamp` for installed caches that only contain a local
/// minute. The round trip rejects normalized dates and missing spring hours.
pub fn local_stamp_utc(stamp: &str) -> Option<UtcTicks> {
    if stamp.len() != 16 || !stamp.is_ascii() {
        return None;
    }
    let local = SYSTEMTIME {
        wYear: stamp[0..4].parse().ok()?,
        wMonth: stamp[5..7].parse().ok()?,
        wDay: stamp[8..10].parse().ok()?,
        wHour: stamp[11..13].parse().ok()?,
        wMinute: stamp[14..16].parse().ok()?,
        ..Default::default()
    };
    let instant = UtcTicks(to_utc(&local)?);
    (local_stamp(instant) == stamp).then_some(instant)
}
/// ISO 8601 UTC text in the shape `winget export` writes for `CreationDate`.
pub fn iso_utc(utc: UtcTicks) -> String {
    fields(utc.0)
        .map(|at| {
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}-00:00",
                at.wYear, at.wMonth, at.wDay, at.wHour, at.wMinute, at.wSecond, at.wMilliseconds
            )
        })
        .unwrap_or_default()
}
pub fn unix_to_ticks(seconds: i64) -> Option<UtcTicks> {
    seconds
        .checked_mul(TICKS_PER_SECOND)?
        .checked_add(UNIX_EPOCH_TICKS)
        .map(UtcTicks)
}
/// Local wall-clock time of a UTC instant, using the time-zone rules for that date
/// (dynamic DST), not today's offset.
pub fn local_wall_clock(utc: UtcTicks) -> Option<WallClock> {
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: writes one structure into a live local.
    if unsafe { GetDynamicTimeZoneInformation(&mut zone) } == TIME_ZONE_ID_INVALID {
        return None;
    }
    let mut local = SYSTEMTIME::default();
    // SAFETY: all three pointers reference live locals for the duration of the call.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(&zone, &fields(utc.0)?, &mut local) } == 0 {
        return None;
    }
    WallClock::new(
        local.wYear,
        local.wMonth as u8,
        local.wDay as u8,
        local.wHour as u8,
        local.wMinute as u8,
        local.wSecond as u8,
    )
}
/// Minutes since local midnight from a TimePicker value (100 ns ticks).
pub fn minute_of_day(time_of_day: i64) -> Option<u32> {
    let minutes = time_of_day.div_euclid(TICKS_PER_MINUTE);
    (0..24 * 60).contains(&minutes).then_some(minutes as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn local_minute(utc: UtcTicks) -> u32 {
        u32::from(local_expiry(utc).unwrap().minute_of_day)
    }

    fn dst_zone() -> TIME_ZONE_INFORMATION {
        // The second Sunday of March skips 02:00 and the first Sunday of
        // November repeats 01:00. No change to the machine's real time zone.
        TIME_ZONE_INFORMATION {
            Bias: 300,
            DaylightBias: -60,
            StandardDate: SYSTEMTIME {
                wMonth: 11,
                wDay: 1,
                wHour: 2,
                ..Default::default()
            },
            DaylightDate: SYSTEMTIME {
                wMonth: 3,
                wDay: 2,
                wHour: 2,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    fn local(month: u16, day: u16, hour: u16, minute: u16) -> LocalExpiry {
        LocalExpiry {
            year: 2026,
            month,
            day,
            minute_of_day: hour * 60 + minute,
        }
    }
    fn utc(month: u16, day: u16, hour: u16, minute: u16) -> UtcTicks {
        UtcTicks(calendar_ticks(local(month, day, hour, minute)).unwrap())
    }
    #[test]
    fn tomorrow_is_the_next_calendar_day_across_both_dst_changes() {
        let zone = |_| Some(dst_zone());
        // Mar 7 at 23:45 local. A fixed 24 hours past 23:30 lands on Mar 9.
        assert_eq!(
            next_time(local(3, 7, 23, 45), 23 * 60 + 30, utc(3, 8, 4, 45), zone),
            Some(utc(3, 9, 3, 30))
        );
        // Nov 1 at noon local. A fixed 24 hours past 00:15 is still Nov 1.
        assert_eq!(
            next_time(local(11, 1, 12, 0), 15, utc(11, 1, 17, 0), zone),
            Some(utc(11, 2, 5, 15))
        );
    }
    #[test]
    fn skipped_time_is_rejected_and_repeated_time_uses_first_future_occurrence() {
        let zone = |_| Some(dst_zone());
        assert_eq!(
            next_time(local(3, 8, 0, 15), 150, utc(3, 8, 5, 15), zone),
            None
        );
        assert_eq!(
            next_time(local(3, 7, 12, 0), 150, utc(3, 7, 17, 0), zone),
            None
        );
        assert_eq!(
            next_time(local(11, 1, 0, 30), 90, utc(11, 1, 4, 30), zone),
            Some(utc(11, 1, 5, 30))
        );
        assert_eq!(
            next_time(local(11, 1, 1, 45), 90, utc(11, 1, 5, 45), zone),
            Some(utc(11, 1, 6, 30))
        );
    }
    #[test]
    fn date_rollover_uses_the_rules_of_the_new_local_year() {
        let zone = |year| {
            (year == 2027 || year == 2026).then_some(TIME_ZONE_INFORMATION {
                Bias: if year == 2026 { 0 } else { -60 },
                ..Default::default()
            })
        };
        let target = next_time(local(12, 31, 21, 0), 30, utc(12, 31, 21, 0), zone);
        assert_eq!(target, Some(utc(12, 31, 23, 30)));
    }
    #[test]
    fn local_expiry_round_trips_and_cli_and_picker_share_the_same_clock() {
        let target = local(6, 15, 12, 30);
        let future = expiry_utc(target, UtcTicks(0)).unwrap();
        let now = UtcTicks(future.0 - TICKS_PER_MINUTE);
        assert_eq!(local_expiry(future), Some(target));
        assert_eq!(expiry_utc(target, now), Some(future));
        assert_eq!(expiry_utc(target, future), None);
        assert_eq!(expiry_target(Some(future), 750, now), Some(future));
        let time_only = LocalExpiry {
            year: 0,
            month: 0,
            day: 0,
            minute_of_day: 750,
        };
        assert_eq!(expiry_utc(time_only, now), expiry_target(None, 750, now));
        assert_eq!(expiry_target(None, 1440, now), None);
        assert_eq!(expiry_utc(local(2, 29, 18, 15), UtcTicks(0)), None);
    }
    #[test]
    fn time_without_date_rolls_to_the_next_occurrence() {
        // Native integration with the machine's current time zone.
        let now = expiry_utc(local(6, 15, 12, 0), UtcTicks(0)).unwrap();
        let current = local_minute(now);
        let earlier = (current + 24 * 60 - 1) % (24 * 60);
        let target = expiry_target(None, earlier, now).unwrap();
        assert!(target > now);
        assert!(target.0 - now.0 <= TICKS_PER_DAY + 60 * TICKS_PER_MINUTE);
        assert_eq!(local_minute(target), earlier);
        let later = (current + 2) % (24 * 60);
        let soon = expiry_target(None, later, now).unwrap();
        assert!(soon > now && soon.0 - now.0 <= 3 * TICKS_PER_MINUTE + TICKS_PER_DAY);
        assert_eq!(local_minute(soon), later);
    }
    #[test]
    fn explicit_past_date_is_rejected_and_future_date_is_kept() {
        let now = expiry_utc(local(6, 15, 12, 0), UtcTicks(0)).unwrap();
        let days = |days: i64| UtcTicks(now.0 + days * TICKS_PER_DAY);
        assert_eq!(expiry_target(Some(days(-2)), 0, now), None);
        let future = expiry_target(Some(days(2)), 9 * 60, now).unwrap();
        assert!(future > days(1));
        assert_eq!(local_minute(future), 9 * 60);
    }
    #[test]
    fn label_omits_today_and_shows_other_dates() {
        let now = now_utc();
        let today = label(now, now);
        assert_eq!(today.len(), 5);
        assert_eq!(&today[2..3], ":");
        let other = label(UtcTicks(now.0 + 3 * TICKS_PER_DAY), now);
        assert_eq!(other.len(), 16);
    }
    #[test]
    fn local_cache_stamps_round_trip_and_reject_invalid_input() {
        let leap_day = "2024-02-29 12:00";
        assert_eq!(local_stamp(local_stamp_utc(leap_day).unwrap()), leap_day);
        for invalid in [
            "",
            "2026-02-29 10:29",
            "2026-11-23T10:00",
            "2026-11-23 25:99",
            "🌍2026-11-23",
        ] {
            assert_eq!(local_stamp_utc(invalid), None);
        }
    }
    #[test]
    fn stamps_have_fixed_shapes() {
        let now = now_utc();
        assert_eq!(local_stamp(now).len(), 16);
        let iso = iso_utc(now);
        assert_eq!(iso.len(), 29);
        assert!(iso.ends_with("-00:00") && &iso[10..11] == "T");
    }
    #[test]
    fn utc_instants_convert_with_that_dates_rules() {
        let summer = local_wall_clock(unix_to_ticks(1_782_910_800).unwrap()).unwrap();
        let winter = local_wall_clock(unix_to_ticks(1_798_848_000).unwrap()).unwrap();
        assert_eq!((summer.year, summer.month), (2026, 7));
        assert_eq!(winter.year, 2027);
        assert_eq!(local_wall_clock(UtcTicks(-1)), None);
        // The adapter and the neutral type agree on the Unix epoch.
        assert_eq!(
            unix_to_ticks(1_782_910_800),
            Some(UtcTicks::from_unix_ms(1_782_910_800_000))
        );
    }
    #[test]
    fn time_picker_values_map_to_minutes() {
        assert_eq!(minute_of_day(0), Some(0));
        assert_eq!(
            minute_of_day(18 * 60 * TICKS_PER_MINUTE + 30 * TICKS_PER_MINUTE),
            Some(1110)
        );
        assert_eq!(minute_of_day(24 * 60 * TICKS_PER_MINUTE), None);
        assert_eq!(minute_of_day(-1), None);
    }
}
