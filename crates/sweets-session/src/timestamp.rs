use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) struct Timestamp {
    pub(crate) filename: String,
    pub(crate) readable: String,
}

impl Timestamp {
    pub(crate) fn now() -> Result<Self, String> {
        let duration = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| String::from("system clock is before the Unix epoch"))?;
        let seconds = i64::try_from(duration.as_secs())
            .map_err(|_| String::from("system clock is outside the supported range"))?;
        let components = UtcComponents::from_unix_seconds(seconds)?;
        let nanos = duration.subsec_nanos();
        Ok(Self {
            filename: format!(
                "{:04}{:02}{:02}T{:02}{:02}{:02}.{nanos:09}Z",
                components.year,
                components.month,
                components.day,
                components.hour,
                components.minute,
                components.second
            ),
            readable: format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                components.year,
                components.month,
                components.day,
                components.hour,
                components.minute,
                components.second
            ),
        })
    }
}

struct UtcComponents {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

impl UtcComponents {
    fn from_unix_seconds(seconds: i64) -> Result<Self, String> {
        let days = seconds.div_euclid(86_400);
        let seconds_of_day = seconds.rem_euclid(86_400);
        let (year, month, day) = civil_date(days);
        if !(0..=9999).contains(&year) {
            return Err(String::from("system clock is outside the supported range"));
        }
        Ok(Self {
            year,
            month,
            day,
            hour: seconds_of_day / 3_600,
            minute: seconds_of_day % 3_600 / 60,
            second: seconds_of_day % 60,
        })
    }
}

fn civil_date(days_since_epoch: i64) -> (i64, i64, i64) {
    // adapted from Howard Hinnant's public-domain civil calendar algorithm:
    // https://howardhinnant.github.io/date_algorithms.html#civil_from_days
    let shifted = days_since_epoch + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::UtcComponents;

    #[test]
    fn converts_unix_seconds_to_utc_components() {
        let epoch = UtcComponents::from_unix_seconds(0);
        assert!(epoch.is_ok_and(|value| {
            (value.year, value.month, value.day, value.hour) == (1970, 1, 1, 0)
        }));
        let leap_day = UtcComponents::from_unix_seconds(951_782_400);
        assert!(
            leap_day.is_ok_and(|value| { (value.year, value.month, value.day) == (2000, 2, 29) })
        );
    }
}
