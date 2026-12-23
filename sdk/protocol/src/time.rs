//! Times as BetterStudio writes them in outputs: RFC 3339, UTC, with milliseconds; and whether a
//! text read back is written as one.

use std::time::SystemTime;

/// `at` as an RFC 3339 UTC time with milliseconds, such as `2026-12-16T09:30:00.250Z`.
pub fn rfc3339(at: SystemTime) -> String {
    let since = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = since.as_secs();
    let millis = since.subsec_millis();
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// Whether `text` is written as an RFC 3339 time: digits and punctuation in their places, the
/// fraction at most 9 digits, `Z` or an offset. Whether the date exists isn't checked.
pub fn has_rfc3339_shape(text: &str) -> bool {
    /// What follows `pattern` in `text`, a `0` in it standing for any ASCII digit.
    fn after<'a>(text: &'a [u8], pattern: &[u8]) -> Option<&'a [u8]> {
        let (head, rest) = text.split_at_checked(pattern.len())?;
        let fits = head.iter().zip(pattern).all(|(c, p)| match p {
            b'0' => c.is_ascii_digit(),
            _ => c == p,
        });
        fits.then_some(rest)
    }
    let Some(mut rest) = after(text.as_bytes(), b"0000-00-00T00:00:00") else {
        return false;
    };
    if let Some(fraction) = rest.strip_prefix(b".") {
        let digits = fraction.iter().take_while(|c| c.is_ascii_digit()).count();
        if !(1..=9).contains(&digits) {
            return false;
        }
        rest = &fraction[digits..];
    }
    rest == b"Z"
        || [b"+00:00", b"-00:00"]
            .iter()
            .any(|offset| after(rest, *offset).is_some_and(<[u8]>::is_empty))
}

/// The proleptic Gregorian date of a count of days since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_has_the_rfc3339_shape_and_other_text_doesnt() {
        for good in [
            rfc3339(SystemTime::now()).as_str(),
            "2026-12-20T09:00:00Z",
            "2026-12-20T09:00:00.123456789Z",
            "2026-12-20T09:00:00.5+01:00",
            "2026-12-20T09:00:00-08:00",
        ] {
            assert!(has_rfc3339_shape(good), "{good}");
        }
        for bad in [
            "",
            "yesterday",
            "2026-12-20",
            "2026-12-20T09:00:00",
            "2026-12-20 09:00:00Z",
            "2026-12-20T09:00:00.Z",
            "2026-12-20T09:00:00.1234567890Z",
            "2026-12-20T09:00:00Z\u{1b}[2K",
            "2026-12-20T09:00:00Z\n",
            "2026-12-20T09:00:00+01",
            "2026-12-20T09:00:00+01:00Z",
            "\u{661}026-12-20T09:00:00Z",
        ] {
            assert!(!has_rfc3339_shape(bad), "{bad:?}");
        }
    }
}
