use serde::{Deserialize, Serialize};
use sqlx::PgPool;

const KEY: &str = "general";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub default_interval_seconds: i32,
    pub stale_after_seconds: i64,
    pub retention_days: i32,
    pub cpu_load_warn: f64,
    pub cpu_load_crit: f64,
    pub memory_warn: f64,
    pub memory_crit: f64,
    pub disk_warn: f64,
    pub disk_crit: f64,
    pub io_pressure_warn: f64,
    pub io_pressure_crit: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_interval_seconds: 600,
            stale_after_seconds: 1800,
            retention_days: 30,
            cpu_load_warn: 1.0,
            cpu_load_crit: 2.0,
            memory_warn: 85.0,
            memory_crit: 95.0,
            disk_warn: 80.0,
            disk_crit: 90.0,
            io_pressure_warn: 10.0,
            io_pressure_crit: 25.0,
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
        let pairs = [
            ("cpu_load", self.cpu_load_warn, self.cpu_load_crit),
            ("memory", self.memory_warn, self.memory_crit),
            ("disk", self.disk_warn, self.disk_crit),
            ("io_pressure", self.io_pressure_warn, self.io_pressure_crit),
        ];
        for (name, warn, crit) in pairs {
            if warn < 0.0 || crit < 0.0 || warn > crit {
                return Err(format!("{name}: warn threshold must be >= 0 and <= crit threshold"));
            }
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
    }
}
