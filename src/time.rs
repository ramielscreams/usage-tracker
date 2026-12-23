//! Small time helpers on top of Win32, enough to avoid a date library.

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    TzSpecificLocalTimeToSystemTime,
};

const EPOCH_100NS: i64 = 116_444_736_000_000_000;

fn ft_to_ms(ft: FILETIME) -> i64 {
    let t = ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64;
    (t - EPOCH_100NS) / 10_000
}

fn ms_to_ft(ms: i64) -> FILETIME {
    let t = ms * 10_000 + EPOCH_100NS;
    FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    }
}

pub fn now_ms() -> i64 {
    ft_to_ms(unsafe { GetSystemTimeAsFileTime() })
}

/// Local wall-clock time for a Unix ms timestamp.
pub fn local(ms: i64) -> SYSTEMTIME {
    let (mut utc, mut loc) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&ms_to_ft(ms), &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc);
    }
    loc
}

/// Unix ms of the local midnight that starts the day containing `ms`.
pub fn day_start(ms: i64) -> i64 {
    let mut l = local(ms);
    (l.wHour, l.wMinute, l.wSecond, l.wMilliseconds) = (0, 0, 0, 0);
    let (mut utc, mut ft) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        let _ = TzSpecificLocalTimeToSystemTime(None, &l, &mut utc);
        let _ = SystemTimeToFileTime(&utc, &mut ft);
    }
    ft_to_ms(ft)
}

/// Parse an RFC 3339 timestamp (`2026-12-22T16:14:49.234Z`, `...+00:00`) to Unix ms.
pub fn parse_iso(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || !s.is_ascii() {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, mi, sec) = (n(11..13)?, n(14..16)?, n(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut rest = &s[19..];
    let mut ms = 0;
    if let Some(f) = rest.strip_prefix('.') {
        let end = f.find(|c: char| !c.is_ascii_digit()).unwrap_or(f.len());
        ms = format!("{:0<3}", &f[..end.min(3)]).parse().ok()?;
        rest = &f[end..];
    }
    let offset_min = match rest.as_bytes().first() {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let v =
                rest.get(1..3)?.parse::<i64>().ok()? * 60 + rest.get(4..6)?.parse::<i64>().ok()?;
            if *sign == b'+' { v } else { -v }
        }
        _ => return None,
    };
    // Days from civil date (Howard Hinnant's algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((((days * 24 + h) * 60 + mi - offset_min) * 60 + sec) * 1000 + ms)
}

/// Compact countdown, minute resolution: `3d 4h`, `2h 05m`, `12m`, `<1m`.
pub fn countdown(secs: i64) -> String {
    let m = secs / 60;
    match (m / 1440, m / 60 % 24, m % 60) {
        _ if secs < 60 => "<1m".into(),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m:02}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso() {
        assert_eq!(parse_iso("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso("2026-12-22T19:10:00+00:00"),
            Some(1_797_966_600_000)
        );
        assert_eq!(
            parse_iso("2026-12-22T19:10:00.5+05:30"),
            Some(1_797_966_600_500 - 19_800_000)
        );
        assert_eq!(parse_iso("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        for bad in [
            "",
            "yesterday",
            "2026-13-01T00:00:00Z",
            "2026-12-22T19:10:00é",
            "2026-12-22T19:10:00+0",
        ] {
            assert_eq!(parse_iso(bad), None, "{bad}");
        }
    }

    #[test]
    fn countdowns() {
        let t = |s| countdown(s);
        assert_eq!(
            (t(-5), t(59), t(60)),
            ("<1m".into(), "<1m".into(), "1m".into())
        );
        assert_eq!((t(7_500), t(90_000)), ("2h 05m".into(), "1d 1h".into()));
    }

    #[test]
    fn day_start_is_local_midnight() {
        let d = day_start(now_ms());
        let l = local(d);
        assert_eq!((l.wHour, l.wMinute, l.wSecond), (0, 0, 0));
        assert!(now_ms() - d < 25 * 3_600_000);
    }
}
