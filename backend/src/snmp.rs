//! SNMP access of a device (SPECIFICATION § 12.4): per-device credentials
//! (v1 / v2c community or a v3 user), a global default community, the
//! net-snmp client configuration written for a run, and the enrichment of
//! the `snmp` task's output (vendor, model, OS version from sysObjectID /
//! sysDescr).
//!
//! Secrets never go on a command line: `ansible.rs` writes them into a 0600
//! `snmp.conf` in the run's private directory and the playbook points
//! net-snmp at it with `SNMPCONFPATH`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SnmpVersion {
    #[serde(rename = "1")]
    V1,
    #[default]
    #[serde(rename = "2c")]
    V2c,
    #[serde(rename = "3")]
    V3,
}

impl SnmpVersion {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V1 => "1",
            Self::V2c => "2c",
            Self::V3 => "3",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SecurityLevel {
    #[serde(rename = "noAuthNoPriv")]
    NoAuthNoPriv,
    #[serde(rename = "authNoPriv")]
    AuthNoPriv,
    #[default]
    #[serde(rename = "authPriv")]
    AuthPriv,
}

impl SecurityLevel {
    fn as_str(self) -> &'static str {
        match self {
            Self::NoAuthNoPriv => "noAuthNoPriv",
            Self::AuthNoPriv => "authNoPriv",
            Self::AuthPriv => "authPriv",
        }
    }
}

pub const AUTH_PROTOCOLS: [&str; 6] = ["MD5", "SHA", "SHA-224", "SHA-256", "SHA-384", "SHA-512"];
pub const PRIV_PROTOCOLS: [&str; 4] = ["DES", "AES", "AES-192", "AES-256"];

/// Stored SNMP access of a device (column `servers.snmp`; NULL = off).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SnmpConfig {
    pub version: SnmpVersion,
    pub port: u16,
    /// v1 / v2c; None = the global default community
    pub community: Option<String>,
    /// v3
    pub user: String,
    pub level: SecurityLevel,
    pub auth_protocol: String,
    pub auth_password: Option<String>,
    pub priv_protocol: String,
    pub priv_password: Option<String>,
}

/// What the API shows: everything except the secrets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnmpView {
    pub version: SnmpVersion,
    pub port: u16,
    pub community_set: bool,
    pub user: String,
    pub level: SecurityLevel,
    pub auth_protocol: String,
    pub auth_password_set: bool,
    pub priv_protocol: String,
    pub priv_password_set: bool,
}

impl SnmpConfig {
    pub fn view(&self) -> SnmpView {
        let set = |s: &Option<String>| s.as_deref().is_some_and(|v| !v.is_empty());
        SnmpView {
            version: self.version,
            port: self.port,
            community_set: set(&self.community),
            user: self.user.clone(),
            level: self.level,
            auth_protocol: self.auth_protocol.clone(),
            auth_password_set: set(&self.auth_password),
            priv_protocol: self.priv_protocol.clone(),
            priv_password_set: set(&self.priv_password),
        }
    }
}

/// SNMP part of a device create / update. Secrets: omitted = keep the
/// stored value, "" = remove it (community: fall back to the global default).
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct SnmpInput {
    pub enabled: bool,
    pub version: Option<SnmpVersion>,
    pub port: Option<u16>,
    pub community: Option<String>,
    pub user: Option<String>,
    pub level: Option<SecurityLevel>,
    pub auth_protocol: Option<String>,
    pub auth_password: Option<String>,
    pub priv_protocol: Option<String>,
    pub priv_password: Option<String>,
}

/// Characters allowed in communities, user names and passphrases: printable
/// ASCII without blanks, quotes and backslashes (they end up in snmp.conf).
fn token_ok(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
}

pub const TOKEN_HELP: &str = "printable ASCII characters without spaces, quotes or backslashes";

pub fn validate_community(c: &str) -> Result<(), String> {
    if token_ok(c, 1, 64) {
        Ok(())
    } else {
        Err(format!("the community string must be 1–64 {TOKEN_HELP}"))
    }
}

/// Applies `input` to the stored configuration (None = SNMP was off) and
/// validates the result. Ok(None) = SNMP off.
pub fn merge(stored: Option<&SnmpConfig>, input: &SnmpInput) -> Result<Option<SnmpConfig>, String> {
    if !input.enabled {
        return Ok(None);
    }
    let mut c = stored.cloned().unwrap_or(SnmpConfig { port: 161, auth_protocol: "SHA".into(), priv_protocol: "AES".into(), ..Default::default() });
    let secret = |new: &Option<String>, old: Option<String>| match new.as_deref() {
        None => old,
        Some("") => None,
        Some(v) => Some(v.to_string()),
    };
    if let Some(v) = input.version {
        c.version = v;
    }
    if let Some(p) = input.port {
        c.port = p;
    }
    c.community = secret(&input.community, c.community.take());
    if let Some(u) = &input.user {
        c.user = u.trim().to_string();
    }
    if let Some(l) = input.level {
        c.level = l;
    }
    if let Some(a) = &input.auth_protocol {
        c.auth_protocol = a.clone();
    }
    c.auth_password = secret(&input.auth_password, c.auth_password.take());
    if let Some(p) = &input.priv_protocol {
        c.priv_protocol = p.clone();
    }
    c.priv_password = secret(&input.priv_password, c.priv_password.take());
    validate(&c)?;
    Ok(Some(c))
}

pub fn validate(c: &SnmpConfig) -> Result<(), String> {
    if c.port == 0 {
        return Err("the SNMP port must be between 1 and 65535".into());
    }
    match c.version {
        SnmpVersion::V1 | SnmpVersion::V2c => {
            if let Some(com) = &c.community {
                validate_community(com)?;
            }
        }
        SnmpVersion::V3 => {
            if !token_ok(&c.user, 1, 32) {
                return Err(format!("the SNMPv3 user name must be 1–32 {TOKEN_HELP}"));
            }
            let pass = |p: &Option<String>, what: &str| match p.as_deref() {
                Some(p) if token_ok(p, 8, 64) => Ok(()),
                Some(_) => Err(format!("the SNMPv3 {what} passphrase must be 8–64 {TOKEN_HELP}")),
                None => Err(format!("the SNMPv3 {what} passphrase is required for security level {}", c.level.as_str())),
            };
            if c.level != SecurityLevel::NoAuthNoPriv {
                if !AUTH_PROTOCOLS.contains(&c.auth_protocol.as_str()) {
                    return Err(format!("authentication protocol must be one of {}", AUTH_PROTOCOLS.join(", ")));
                }
                pass(&c.auth_password, "authentication")?;
            }
            if c.level == SecurityLevel::AuthPriv {
                if !PRIV_PROTOCOLS.contains(&c.priv_protocol.as_str()) {
                    return Err(format!("privacy protocol must be one of {}", PRIV_PROTOCOLS.join(", ")));
                }
                pass(&c.priv_password, "privacy")?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Global default (settings key `snmp_default`, admins only)
// ---------------------------------------------------------------------------

const DEFAULT_KEY: &str = "snmp_default";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SnmpDefaults {
    /// community for v1 / v2c devices without their own
    pub community: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SnmpDefaultsView {
    pub community_set: bool,
}

#[derive(Debug, Deserialize)]
pub struct SnmpDefaultsInput {
    /// omitted = keep, "" = remove
    pub community: Option<String>,
}

impl SnmpDefaults {
    pub fn view(&self) -> SnmpDefaultsView {
        SnmpDefaultsView { community_set: self.community.as_deref().is_some_and(|c| !c.is_empty()) }
    }

    pub fn merged(&self, input: &SnmpDefaultsInput) -> Result<Self, String> {
        let community = match input.community.as_deref() {
            None => self.community.clone(),
            Some("") => None,
            Some(c) => {
                validate_community(c)?;
                Some(c.to_string())
            }
        };
        Ok(Self { community })
    }
}

pub async fn load_defaults(pool: &PgPool) -> sqlx::Result<SnmpDefaults> {
    let row: Option<(Value,)> = sqlx::query_as("SELECT value FROM settings WHERE key = $1").bind(DEFAULT_KEY).fetch_optional(pool).await?;
    Ok(row.and_then(|(v,)| serde_json::from_value(v).ok()).unwrap_or_default())
}

pub async fn save_defaults(pool: &PgPool, d: &SnmpDefaults) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value")
        .bind(DEFAULT_KEY)
        .bind(serde_json::to_value(d).expect("serialize"))
        .execute(pool)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Run configuration
// ---------------------------------------------------------------------------

/// SNMP access resolved for one run (device config + global default).
#[derive(Debug, Clone, PartialEq)]
pub struct SnmpTarget {
    pub version: SnmpVersion,
    /// net-snmp peer, e.g. `udp:10.0.0.5:161`, `udp6:[2001:db8::5]:161`
    pub peer: String,
    /// content of snmp.conf (with secrets); None = `problem` says why not
    pub conf: Option<String>,
    pub problem: Option<String>,
}

pub fn peer(host: &str, port: u16) -> String {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    if h.contains(':') {
        format!("udp6:[{h}]:{port}")
    } else {
        format!("udp:{h}:{port}")
    }
}

pub fn resolve(c: &SnmpConfig, host: &str, defaults: &SnmpDefaults) -> SnmpTarget {
    let peer = peer(host, c.port);
    let mut conf = format!("defVersion {}\n", c.version.as_str());
    let missing = |what: &str| SnmpTarget { version: c.version, peer: peer.clone(), conf: None, problem: Some(what.to_string()) };
    match c.version {
        SnmpVersion::V1 | SnmpVersion::V2c => {
            let Some(com) = c.community.clone().filter(|x| !x.is_empty()).or_else(|| defaults.community.clone().filter(|x| !x.is_empty())) else {
                return missing("no community string: set one on the device or a global default in the settings");
            };
            conf.push_str(&format!("defCommunity \"{com}\"\n"));
        }
        SnmpVersion::V3 => {
            conf.push_str(&format!("defSecurityName \"{}\"\ndefSecurityLevel {}\n", c.user, c.level.as_str()));
            if c.level != SecurityLevel::NoAuthNoPriv {
                conf.push_str(&format!("defAuthType {}\ndefAuthPassphrase \"{}\"\n", c.auth_protocol, c.auth_password.as_deref().unwrap_or_default()));
            }
            if c.level == SecurityLevel::AuthPriv {
                conf.push_str(&format!("defPrivType {}\ndefPrivPassphrase \"{}\"\n", c.priv_protocol, c.priv_password.as_deref().unwrap_or_default()));
            }
        }
    }
    if validate(c).is_err() {
        return missing("the stored SNMP settings are invalid – edit the device");
    }
    SnmpTarget { version: c.version, peer, conf: Some(conf), problem: None }
}

// ---------------------------------------------------------------------------
// Output enrichment
// ---------------------------------------------------------------------------

/// Vendor from the enterprise number in sysObjectID (`.1.3.6.1.4.1.<n>…`).
pub fn vendor(object_id: &str) -> Option<&'static str> {
    let rest = object_id.trim_start_matches('.').strip_prefix("1.3.6.1.4.1.")?;
    let n: u32 = rest.split('.').next()?.parse().ok()?;
    Some(match n {
        52642 => "FS",
        19046 => "Lenovo",
        26543 => "Lenovo (IBM / BNT)",
        9 => "Cisco",
        2636 => "Juniper",
        11 | 25506 => "HPE",
        47196 => "HPE Aruba",
        14988 => "MikroTik",
        41112 => "Ubiquiti",
        4526 => "Netgear",
        171 => "D-Link",
        890 => "Zyxel",
        6527 => "Nokia",
        674 => "Dell",
        6876 => "VMware",
        8072 => "Net-SNMP",
        _ => return None,
    })
}

/// (model, OS version, platform) recognized in sysDescr; best effort until
/// recorded outputs of the real switches are available.
pub fn describe(vendor: Option<&str>, descr: &str) -> (Option<String>, Option<String>, Option<&'static str>) {
    let re = |p: &str| regex::Regex::new(p).expect("regex");
    let model_re = match vendor {
        Some("FS") => re(r"\b((?:S|N)\d{4}[A-Z]?-[0-9A-Z+]+(?:-[0-9A-Z+]+)*)\b"),
        Some(v) if v.starts_with("Lenovo") => re(r"\b((?:NE|G|CE)\d{4}[A-Z]*)\b"),
        _ => re(r"\b((?:S|N|NE|G|CE)\d{4}[A-Z]?(?:-[0-9A-Z+]+)*)\b"),
    };
    let model = model_re.captures(descr).map(|c| c[1].to_string());
    let version = re(r"(?i)\bversion[:\s]+v?([0-9][\w.()-]*)").captures(descr).map(|c| c[1].trim_end_matches([',', '.']).to_string());
    let lower = descr.to_ascii_lowercase();
    let platform = match vendor {
        Some("FS") => Some("fs_fsos"),
        Some(v) if v.starts_with("Lenovo") => {
            if lower.contains("cnos") || lower.contains("cloud network") {
                Some("lenovo_cnos")
            } else if lower.contains("enos") || lower.contains("networking os") || v.contains("BNT") {
                Some("lenovo_enos")
            } else {
                None
            }
        }
        _ => None,
    };
    (model, version, platform)
}

/// Friendlier text for net-snmp's error output.
pub fn explain_error(stderr: &str) -> String {
    let s = stderr.trim();
    if s.contains("Timeout") || s.contains("No Response") {
        "no SNMP response – check the address, port, version and community / credentials, and that SNMP is enabled and allowed from this host".into()
    } else if s.contains("Unknown user name") {
        "the device does not know this SNMPv3 user".into()
    } else if s.contains("Authentication failure") || s.contains("wrong digest") {
        "SNMPv3 authentication failed – check the authentication protocol and passphrase".into()
    } else if s.contains("Decryption error") {
        "SNMPv3 decryption failed – check the privacy protocol and passphrase".into()
    } else if s.contains("No such file") || s.contains("not found") {
        "the SNMP tools are not installed on the Symoi host (package net-snmp-utils / snmp)".into()
    } else if s.is_empty() {
        "SNMP query failed".into()
    } else {
        s.lines().find(|l| !l.trim().is_empty() && !l.starts_with("Created directory")).unwrap_or(s).chars().take(300).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(v: serde_json::Value) -> SnmpInput {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn merge_keeps_and_removes_secrets() {
        let c = merge(None, &input(serde_json::json!({"enabled": true, "version": "2c", "community": "s3cret"}))).unwrap().unwrap();
        assert_eq!((c.port, c.community.as_deref()), (161, Some("s3cret")));
        let kept = merge(Some(&c), &input(serde_json::json!({"enabled": true, "port": 1161}))).unwrap().unwrap();
        assert_eq!((kept.port, kept.community.as_deref()), (1161, Some("s3cret")), "omitted = keep");
        let removed = merge(Some(&c), &input(serde_json::json!({"enabled": true, "community": ""}))).unwrap().unwrap();
        assert_eq!(removed.community, None, "\"\" = global default");
        assert_eq!(merge(Some(&c), &input(serde_json::json!({"enabled": false}))).unwrap(), None);
        let v = c.view();
        assert!(v.community_set);
        assert!(!serde_json::to_string(&v).unwrap().contains("s3cret"));
    }

    #[test]
    fn validation() {
        let bad = |v: serde_json::Value| merge(None, &input(v)).unwrap_err();
        assert!(bad(serde_json::json!({"enabled": true, "community": "with space"})).contains("community"));
        assert!(bad(serde_json::json!({"enabled": true, "community": "q\"uote"})).contains("community"));
        assert!(bad(serde_json::json!({"enabled": true, "port": 0})).contains("port"));
        assert!(bad(serde_json::json!({"enabled": true, "version": "3", "user": ""})).contains("user"));
        assert!(bad(serde_json::json!({"enabled": true, "version": "3", "user": "mon"})).contains("authentication passphrase is required"));
        assert!(bad(serde_json::json!({"enabled": true, "version": "3", "user": "mon", "auth_password": "short"})).contains("8–64"));
        assert!(bad(serde_json::json!({"enabled": true, "version": "3", "user": "mon", "auth_protocol": "SHA1", "auth_password": "12345678"})).contains("authentication protocol"));
        assert!(bad(serde_json::json!({"enabled": true, "version": "3", "user": "mon", "auth_password": "12345678"})).contains("privacy passphrase"));
        let ok = merge(None, &input(serde_json::json!({"enabled": true, "version": "3", "user": "mon", "level": "authNoPriv", "auth_protocol": "SHA-256", "auth_password": "12345678"})));
        assert!(ok.is_ok(), "{ok:?}");
        assert!(serde_json::from_value::<SnmpInput>(serde_json::json!({"enabled": true, "version": "4"})).is_err());
        assert!(merge(None, &input(serde_json::json!({"enabled": true}))).unwrap().is_some(), "community may come from the default");
    }

    #[test]
    fn resolve_writes_the_client_config() {
        let d = SnmpDefaults { community: Some("global-ro".into()) };
        let c = SnmpConfig { version: SnmpVersion::V2c, port: 161, ..Default::default() };
        let t = resolve(&c, "10.0.0.5", &d);
        assert_eq!(t.peer, "udp:10.0.0.5:161");
        assert_eq!(t.conf.as_deref(), Some("defVersion 2c\ndefCommunity \"global-ro\"\n"), "global default");
        let own = SnmpConfig { community: Some("own".into()), ..c.clone() };
        assert!(resolve(&own, "sw1", &d).conf.unwrap().contains("\"own\""), "the device's own wins");
        let none = resolve(&c, "sw1", &SnmpDefaults::default());
        assert!(none.conf.is_none() && none.problem.unwrap().contains("community"));
        let v3 = SnmpConfig {
            version: SnmpVersion::V3, port: 1161, user: "mon".into(), level: SecurityLevel::AuthPriv,
            auth_protocol: "SHA".into(), auth_password: Some("auth-pass".into()), priv_protocol: "AES".into(), priv_password: Some("priv-pass".into()), community: None,
        };
        let t = resolve(&v3, "2001:db8::5", &d);
        assert_eq!(t.peer, "udp6:[2001:db8::5]:1161");
        assert_eq!(t.conf.unwrap(), "defVersion 3\ndefSecurityName \"mon\"\ndefSecurityLevel authPriv\ndefAuthType SHA\ndefAuthPassphrase \"auth-pass\"\ndefPrivType AES\ndefPrivPassphrase \"priv-pass\"\n");
    }

    #[test]
    fn defaults_merge() {
        let d = SnmpDefaults::default().merged(&SnmpDefaultsInput { community: Some("public2".into()) }).unwrap();
        assert!(d.view().community_set);
        assert_eq!(d.merged(&SnmpDefaultsInput { community: None }).unwrap(), d);
        assert!(!d.merged(&SnmpDefaultsInput { community: Some(String::new()) }).unwrap().view().community_set);
        assert!(d.merged(&SnmpDefaultsInput { community: Some("a b".into()) }).is_err());
    }

    #[test]
    fn vendors_and_models() {
        assert_eq!(vendor(".1.3.6.1.4.1.52642.2.1.45.101"), Some("FS"));
        assert_eq!(vendor("1.3.6.1.4.1.19046.1.7.24"), Some("Lenovo"));
        assert_eq!(vendor(".1.3.6.1.4.1.8072.3.2.10"), Some("Net-SNMP"));
        assert_eq!(vendor(".1.3.6.1.4.1.99999.1"), None);
        assert_eq!(vendor("garbage"), None);
        let (m, v, p) = describe(Some("FS"), "S5850-48S6Q, FSOS Software, Version 7.4.1.r3 Build 2023");
        assert_eq!((m.as_deref(), v.as_deref(), p), (Some("S5850-48S6Q"), Some("7.4.1.r3"), Some("fs_fsos")));
        let (m, _, _) = describe(Some("FS"), "FS S3900-24T4S Switch, Version 2.2.0D");
        assert_eq!(m.as_deref(), Some("S3900-24T4S"));
        let (m, v, p) = describe(Some("Lenovo"), "Lenovo ThinkSystem NE2572 RackSwitch, Lenovo CNOS Version 10.10.8.0");
        assert_eq!((m.as_deref(), v.as_deref(), p), (Some("NE2572"), Some("10.10.8.0"), Some("lenovo_cnos")));
        let (m, v, p) = describe(Some("Lenovo"), "Lenovo ThinkSystem NE0152T RackSwitch, Lenovo CNOS Version 10.10.8.0");
        assert_eq!((m.as_deref(), v.as_deref(), p), (Some("NE0152T"), Some("10.10.8.0"), Some("lenovo_cnos")));
        let (m, _, p) = describe(Some("Lenovo (IBM / BNT)"), "Lenovo RackSwitch G8272, Networking OS 8.4");
        assert_eq!((m.as_deref(), p), (Some("G8272"), Some("lenovo_enos")));
        assert_eq!(describe(Some("Net-SNMP"), "Linux host 6.1.0").2, None);
    }

    #[test]
    fn error_texts() {
        assert!(explain_error("Timeout: No Response from udp:10.0.0.5:161.").starts_with("no SNMP response"));
        assert!(explain_error("snmpget: Unknown user name").contains("v3 user"));
        assert!(explain_error("[Errno 2] No such file or directory: b'snmpget'").contains("not installed"));
        assert_eq!(explain_error("Created directory: /x\nsomething odd"), "something odd");
    }
}
