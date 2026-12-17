//! Compact local-time age labels for list rows and the footer.

use std::time::SystemTime;

use chrono::{DateTime, Local, TimeDelta};

/// Format `modified` as an age label compared with now.
pub fn label(modified: SystemTime) -> String {
    label_at(modified, Local::now())
}

/// Format `modified` against an explicit local `now`.
pub fn label_at(modified: SystemTime, now: DateTime<Local>) -> String {
    let elapsed = now.signed_duration_since(DateTime::<Local>::from(modified));
    if elapsed < TimeDelta::zero() {
        return "now".to_owned();
    }

    let seconds = elapsed.num_seconds();
    if seconds < 60 {
        return "now".to_owned();
    }
    if seconds < 3_600 {
        return format!("{}m", seconds / 60);
    }
    if seconds < 86_400 {
        return format!("{}h", seconds / 3_600);
    }

    let days = seconds / 86_400;
    if days < 7 {
        format!("{days}d")
    } else if days < 30 {
        format!("{}w", days / 7)
    } else if days < 365 {
        format!("{}mo", (days / 30).clamp(1, 11))
    } else {
        format!("{}y", days / 365)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ago(seconds: i64) -> String {
        let now = Local::now();
        let modified: SystemTime = (now - TimeDelta::seconds(seconds)).into();
        label_at(modified, now)
    }

    #[test]
    fn elapsed_labels_follow_the_agreed_scheme() {
        assert_eq!(ago(0), "now");
        assert_eq!(ago(59), "now");
        assert_eq!(ago(60), "1m");
        assert_eq!(ago(59 * 60 + 59), "59m");
        assert_eq!(ago(60 * 60), "1h");
        assert_eq!(ago(60 * 60 + 59 * 60), "1h");
        assert_eq!(ago(23 * 3_600 + 59 * 60), "23h");
        assert_eq!(ago(24 * 3_600), "1d");
        assert_eq!(ago(6 * 86_400 + 23 * 3_600), "6d");
        assert_eq!(ago(7 * 86_400), "1w");
        assert_eq!(ago(13 * 86_400), "1w");
        assert_eq!(ago(14 * 86_400), "2w");
        assert_eq!(ago(27 * 86_400), "3w");
        assert_eq!(ago(28 * 86_400), "4w");
        assert_eq!(ago(29 * 86_400 + 23 * 3_600), "4w");
    }

    #[test]
    fn month_labels_are_capped_and_year_labels_start_at_365_days() {
        assert_eq!(ago(30 * 86_400), "1mo");
        assert_eq!(ago(59 * 86_400), "1mo");
        assert_eq!(ago(60 * 86_400), "2mo");
        assert_eq!(ago(150 * 86_400), "5mo");
        assert_eq!(ago(329 * 86_400), "10mo");
        assert_eq!(ago(330 * 86_400), "11mo");
        assert_eq!(ago(359 * 86_400), "11mo");
        assert_eq!(ago(360 * 86_400), "11mo");
        assert_eq!(ago(364 * 86_400), "11mo");
        assert_eq!(ago(365 * 86_400), "1y");
        assert_eq!(ago(729 * 86_400), "1y");
        assert_eq!(ago(730 * 86_400), "2y");
    }

    #[test]
    fn future_timestamps_clamp_to_now() {
        let now = Local::now();
        let future: SystemTime = (now + TimeDelta::hours(1)).into();
        assert_eq!(label_at(future, now), "now");
    }
}
