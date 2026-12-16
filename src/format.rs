//! Duration/share formatting. Durations reuse the CLI's tested formatters.

pub use waytime::cli::{format_compact_duration, format_duration};

pub fn share_percent(part: i64, total: i64) -> f64 {
    if total <= 0 || part <= 0 {
        0.0
    } else {
        part as f64 / total as f64 * 100.0
    }
}

pub fn format_share(part: i64, total: i64) -> String {
    format!("{:.1}%", share_percent(part, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_is_percentage_of_total() {
        assert_eq!(format_share(3600, 7200), "50.0%");
        assert_eq!(format_share(0, 7200), "0.0%");
        assert_eq!(format_share(100, 0), "0.0%");
        assert_eq!(format_share(-5, 100), "0.0%");
    }

    #[test]
    fn durations_match_cli_formatters() {
        assert_eq!(format_duration(3661), "1h 01m 01s");
        assert_eq!(format_compact_duration(3661), "1h 01m");
    }
}
