//! Time as Steam counts it: seconds since 1970.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> u64 {
    unix_secs(SystemTime::now()).unwrap_or(0)
}

/// None: before 1970.
pub fn unix_secs(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// The date as "2026-12-23". The year is counted from March, so that February 29 is its last day.
pub fn unix_to_ymd(secs: i64) -> String {
    const ERA: i64 = 146_097; // days in 400 years
    let days = secs.div_euclid(86_400) + 719_468; // since 1 March of year 0
    let (era, day) = (days.div_euclid(ERA), days.rem_euclid(ERA));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        for (secs, date) in [
            (0, "1970-01-01"),
            (-1, "1969-12-31"),
            (951_782_400, "2000-02-29"),
            (951_868_800, "2000-03-01"),
            (1_704_067_199, "2023-12-31"),
            (1_709_164_800, "2024-02-29"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(unix_to_ymd(secs), date);
        }
    }
}
