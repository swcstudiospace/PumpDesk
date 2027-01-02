//! Minimal ISO-8601 UTC timestamp parsing (`YYYY-MM-DDTHH:MM:SS[.fff]Z`)
//! to epoch seconds, with no external dependencies. The old desk's
//! `replay/clock.py::parse_ts_utc` accepts the same shape.

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("invalid ts_utc: {0}")]
pub struct TsError(pub String);

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    // Howard Hinnant's days-from-civil algorithm.
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parse an ISO-8601 UTC timestamp to epoch seconds (fraction truncated).
pub fn parse_ts_utc(ts: &str) -> Result<i64, TsError> {
    let err = || TsError(ts.to_string());
    let bytes = ts.as_bytes();
    if bytes.len() < 20 || !ts.ends_with('Z') {
        return Err(err());
    }
    let parse = |a: usize, b: usize| -> Result<i64, TsError> {
        ts.get(a..b)
            .and_then(|s| s.parse::<i64>().ok())
            .ok_or_else(err)
    };
    let year = parse(0, 4)?;
    let month = parse(5, 7)?;
    let day = parse(8, 10)?;
    let hour = parse(11, 13)?;
    let min = parse(14, 16)?;
    let sec = parse(17, 19)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return Err(err());
    }
    Ok(days_from_civil(year, month, day) * 86_400 + hour * 3_600 + min * 60 + sec)
}

/// Format epoch seconds back to `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_ts_utc(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let secs = epoch.rem_euclid(86_400);
    // Civil-from-days (Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_epochs() {
        assert_eq!(parse_ts_utc("1970-01-01T00:00:00Z").unwrap(), 0);
        assert_eq!(
            parse_ts_utc("2026-12-05T14:45:41.155740Z").unwrap(),
            1_796_481_941
        );
        assert_eq!(format_ts_utc(1_796_481_941), "2026-12-05T14:45:41Z");
        assert!(parse_ts_utc("2026-13-01T00:00:00Z").is_err());
        assert!(parse_ts_utc("not-a-date").is_err());
    }
}
