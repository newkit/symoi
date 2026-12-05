use serde::{Deserialize, Serialize};
use sqlx::PgPool;

const KEY: &str = "general";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub default_interval_seconds: i32,
    pub stale_after_seconds: i64,
    pub retention_days: i32,
    /// MAC history (mac_sightings / mac_ips): entries not seen for this long are deleted
    pub mac_retention_days: i32,
    pub cpu_load_warn: f64,
    pub cpu_load_crit: f64,
    pub memory_warn: f64,
    pub memory_crit: f64,
    pub disk_warn: f64,
    pub disk_crit: f64,
    pub io_pressure_warn: f64,
    pub io_pressure_crit: f64,
    /// disk busy time (utilization) in percent
    pub disk_io_warn: f64,
    pub disk_io_crit: f64,
    /// network link utilization in percent (interfaces reporting a speed)
    pub net_util_warn: f64,
    pub net_util_crit: f64,
    /// Time zone for displayed timestamps: "" = the time zone of the
    /// viewing browser; otherwise an IANA name like "UTC" or "Europe/Berlin".
    pub timezone: String,
    /// Durations offered when muting an alarm; 0 = indefinitely.
    pub mute_durations_seconds: Vec<i64>,
    /// Vulnerability filter (list and issues): critical | high | medium | low | all
    pub vuln_min_severity: String,
    /// only vulnerabilities with an available fix
    pub vuln_only_fixable: bool,
}

/// Longest finite mute duration (10 years).
pub const MAX_MUTE_SECONDS: i64 = 10 * 365 * 86_400;

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_interval_seconds: 600,
            stale_after_seconds: 1800,
            retention_days: 30,
            mac_retention_days: 90,
            cpu_load_warn: 1.0,
            cpu_load_crit: 2.0,
            memory_warn: 85.0,
            memory_crit: 95.0,
            disk_warn: 80.0,
            disk_crit: 90.0,
            io_pressure_warn: 10.0,
            io_pressure_crit: 25.0,
            disk_io_warn: 80.0,
            disk_io_crit: 95.0,
            net_util_warn: 80.0,
            net_util_crit: 95.0,
            timezone: String::new(),
            mute_durations_seconds: vec![300, 86_400, 604_800, 0],
            vuln_min_severity: "high".into(),
            vuln_only_fixable: true,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.default_interval_seconds < 30 {
            return Err("default_interval_seconds must be at least 30".into());
        }
        if self.stale_after_seconds < 60 {
            return Err("stale_after_seconds must be at least 60".into());
        }
        if self.retention_days < 1 {
            return Err("retention_days must be at least 1".into());
        }
        if !(1..=3650).contains(&self.mac_retention_days) {
            return Err("mac_retention_days must be between 1 and 3650".into());
        }
        let pairs = [
            ("cpu_load", self.cpu_load_warn, self.cpu_load_crit),
            ("memory", self.memory_warn, self.memory_crit),
            ("disk", self.disk_warn, self.disk_crit),
            ("io_pressure", self.io_pressure_warn, self.io_pressure_crit),
            ("disk_io", self.disk_io_warn, self.disk_io_crit),
            ("net_util", self.net_util_warn, self.net_util_crit),
        ];
        for (name, warn, crit) in pairs {
            if warn < 0.0 || crit < 0.0 || warn > crit {
                return Err(format!("{name}: warn threshold must be >= 0 and <= crit threshold"));
            }
        }
        // plausibility only – the browser validates the zone against its
        // IANA database when rendering (invalid zones fall back to local time)
        if !self.timezone.is_empty()
            && (self.timezone.len() > 64
                || !self
                    .timezone
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+')))
        {
            return Err("timezone must be empty or an IANA time zone name like \"UTC\" or \"Europe/Berlin\"".into());
        }
        if crate::vulns::MinSeverity::parse(&self.vuln_min_severity).is_none() {
            return Err("vuln_min_severity must be critical, high, medium, low or all".into());
        }
        let d = &self.mute_durations_seconds;
        if d.is_empty() || d.len() > 10 {
            return Err("mute_durations_seconds must contain between 1 and 10 entries".into());
        }
        if d.iter().any(|&s| s != 0 && !(60..=MAX_MUTE_SECONDS).contains(&s)) {
            return Err("mute durations must be 0 (indefinitely) or between 60 seconds and 10 years".into());
        }
        let mut sorted = d.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != d.len() {
            return Err("mute durations must be unique".into());
        }
        Ok(())
    }
}

pub async fn load(pool: &PgPool) -> sqlx::Result<Settings> {
    let row: Option<(serde_json::Value,)> = sqlx::query_as("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    Ok(row.and_then(|(v,)| serde_json::from_value(v).ok()).unwrap_or_default())
}

pub async fn save(pool: &PgPool, s: &Settings) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
    )
    .bind(KEY)
    .bind(serde_json::to_value(s).expect("settings serialize"))
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_partial_json_uses_defaults() {
        assert!(Settings::default().validate().is_ok());
        let s: Settings = serde_json::from_value(serde_json::json!({"default_interval_seconds": 120})).unwrap();
        assert_eq!(s.default_interval_seconds, 120);
        assert_eq!(s.disk_crit, 90.0);
    }

    #[test]
    fn validate_rejects_bad_values() {
        let s = Settings { disk_warn: 95.0, disk_crit: 90.0, ..Default::default() };
        assert!(s.validate().is_err());
        let s = Settings { default_interval_seconds: 5, ..Default::default() };
        assert!(s.validate().is_err());
        for bad in [vec![], vec![300, 300], vec![10], vec![-5], vec![MAX_MUTE_SECONDS + 1]] {
            let s = Settings { mute_durations_seconds: bad.clone(), ..Default::default() };
            assert!(s.validate().is_err(), "{bad:?}");
        }
        let s = Settings { mute_durations_seconds: vec![0, 3600], ..Default::default() };
        assert!(s.validate().is_ok());
        for bad in [0, 3651] {
            assert!(Settings { mac_retention_days: bad, ..Default::default() }.validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn old_settings_without_mute_durations_get_defaults() {
        let s: Settings = serde_json::from_value(serde_json::json!({"disk_warn": 70.0})).unwrap();
        assert_eq!(s.mute_durations_seconds, vec![300, 86_400, 604_800, 0]);
        assert_eq!(s.mac_retention_days, 90, "independent of the result retention");
    }

    #[test]
    fn timezone_validation() {
        assert!(Settings::default().validate().is_ok(), "empty = browser default");
        let s = Settings { timezone: "Europe/Berlin".into(), ..Default::default() };
        assert!(s.validate().is_ok());
        let s = Settings { timezone: "UTC".into(), ..Default::default() };
        assert!(s.validate().is_ok());
        let s = Settings { timezone: "America/Argentina/Buenos_Aires".into(), ..Default::default() };
        assert!(s.validate().is_ok());
        for bad in ["Europe/Berlin ", "berlin\n", "x".repeat(65).as_str()] {
            let s = Settings { timezone: bad.into(), ..Default::default() };
            assert!(s.validate().is_err(), "{bad:?}");
        }
    }
}
