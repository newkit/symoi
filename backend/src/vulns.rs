//! Vulnerabilities (task kind `vulnerabilities`): normalizes the playbook
//! output (one severity scale, CVSS v3 base score, de-duplication) and the
//! saved filter (Settings → vulnerability filter, overridable per task).

use crate::{
    kinds::{VulnerabilitiesData, Vulnerability},
    settings::Settings,
};
use std::collections::HashMap;

/// critical > high > medium > low > unknown
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Unknown,
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "critical" => Self::Critical,
            "high" => Self::High,
            "medium" => Self::Medium,
            "low" => Self::Low,
            _ => Self::Unknown,
        }
    }

    /// CVSS (v3) qualitative rating of a base score.
    pub fn from_score(score: f64) -> Self {
        if score >= 9.0 {
            Self::Critical
        } else if score >= 7.0 {
            Self::High
        } else if score >= 4.0 {
            Self::Medium
        } else if score > 0.0 {
            Self::Low
        } else {
            Self::Unknown
        }
    }

    /// The distribution's own rating: Debian urgency, Ubuntu priority, Red
    /// Hat / Fedora severity. None = not a rating (→ use CVSS).
    pub fn from_rating(r: &str) -> Option<Self> {
        let r = r.trim().trim_end_matches('*').trim().to_ascii_lowercase();
        // Debian: "low**" / "medium*" style markers are stripped above
        Some(match r.as_str() {
            "critical" | "urgent" => Self::Critical,
            "high" | "important" | "emergency" => Self::High,
            "medium" | "moderate" => Self::Medium,
            "low" | "negligible" | "unimportant" => Self::Low,
            _ => return None,
        })
    }
}

/// Minimum severity of the filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MinSeverity {
    At(Severity),
    /// everything, including unknown
    All,
}

impl MinSeverity {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "critical" => Self::At(Severity::Critical),
            "high" => Self::At(Severity::High),
            "medium" => Self::At(Severity::Medium),
            "low" => Self::At(Severity::Low),
            "all" => Self::All,
            _ => return None,
        })
    }

    pub fn admits(self, s: Severity) -> bool {
        match self {
            Self::All => true,
            Self::At(min) => s >= min,
        }
    }
}

fn round_up1(x: f64) -> f64 {
    // CVSS v3.1 "Roundup": smallest number with one decimal >= x, robust
    // against floating point noise
    let i = (x * 100_000.0).round() as i64;
    if i % 10_000 == 0 {
        i as f64 / 100_000.0
    } else {
        ((i / 10_000) + 1) as f64 / 10.0
    }
}

/// CVSS v3.0 / v3.1 base score of a vector like
/// `CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H` (9.8). None for other
/// versions or incomplete vectors.
pub fn cvss3_base_score(vector: &str) -> Option<f64> {
    let mut parts = vector.trim().split('/');
    if !matches!(parts.next()?, "CVSS:3.0" | "CVSS:3.1") {
        return None;
    }
    let m: HashMap<&str, &str> = parts.filter_map(|p| p.split_once(':')).collect();
    let changed = match *m.get("S")? {
        "U" => false,
        "C" => true,
        _ => return None,
    };
    let av = match *m.get("AV")? {
        "N" => 0.85,
        "A" => 0.62,
        "L" => 0.55,
        "P" => 0.2,
        _ => return None,
    };
    let ac = match *m.get("AC")? {
        "L" => 0.77,
        "H" => 0.44,
        _ => return None,
    };
    let pr = match (*m.get("PR")?, changed) {
        ("N", _) => 0.85,
        ("L", false) => 0.62,
        ("L", true) => 0.68,
        ("H", false) => 0.27,
        ("H", true) => 0.5,
        _ => return None,
    };
    let ui = match *m.get("UI")? {
        "N" => 0.85,
        "R" => 0.62,
        _ => return None,
    };
    let cia = |k: &str| -> Option<f64> {
        Some(match *m.get(k)? {
            "H" => 0.56,
            "L" => 0.22,
            "N" => 0.0,
            _ => return None,
        })
    };
    let (c, i, a) = (cia("C")?, cia("I")?, cia("A")?);
    let iss = 1.0 - (1.0 - c) * (1.0 - i) * (1.0 - a);
    let impact = if changed { 7.52 * (iss - 0.029) - 3.25 * (iss - 0.02).powi(15) } else { 6.42 * iss };
    let exploitability = 8.22 * av * ac * pr * ui;
    if impact <= 0.0 {
        return Some(0.0);
    }
    Some(if changed { round_up1((1.08 * (impact + exploitability)).min(10.0)) } else { round_up1((impact + exploitability).min(10.0)) })
}

/// Severity of one entry: the distribution's rating wins, otherwise the
/// highest CVSS v3 base score.
pub fn classify(v: &mut Vulnerability) {
    v.cvss_score = v.cvss.iter().filter_map(|c| cvss3_base_score(c)).fold(None, |m: Option<f64>, s| Some(m.map_or(s, |m| m.max(s))));
    let sev = v
        .rating
        .as_deref()
        .and_then(Severity::from_rating)
        .or_else(|| v.cvss_score.map(Severity::from_score))
        .unwrap_or(Severity::Unknown);
    v.severity = sev.as_str().to_string();
}

/// Identity for de-duplication: Debian lists a CVE as DSA-… and as
/// DEBIAN-CVE-… – one entry per (package, first CVE or id).
fn dedup_key(v: &Vulnerability) -> (String, String) {
    (v.package.clone(), v.aliases.first().cloned().unwrap_or_else(|| v.id.clone()))
}

/// Merges two entries of the same vulnerability: a fix, a rating, CVSS
/// vectors and texts from either side; the advisory (DSA-, DLA-) id wins
/// over DEBIAN-CVE-.
fn merge(a: &mut Vulnerability, b: Vulnerability) {
    if a.fixed.is_none() {
        a.fixed = b.fixed;
    }
    if a.rating.is_none() {
        a.rating = b.rating;
    }
    if a.summary.as_deref().is_none_or(str::is_empty) {
        a.summary = b.summary;
    }
    for c in b.cvss {
        if !a.cvss.contains(&c) {
            a.cvss.push(c);
        }
    }
    for c in b.aliases {
        if !a.aliases.contains(&c) {
            a.aliases.push(c);
        }
    }
    for c in b.binaries {
        if !a.binaries.contains(&c) {
            a.binaries.push(c);
        }
    }
    if a.id.starts_with("DEBIAN-CVE-") && !b.id.starts_with("DEBIAN-CVE-") {
        a.id = b.id;
        a.url = b.url;
    }
}

/// rpm's `rpmvercmp` for one version or release string: alternating
/// numeric / alphabetic segments, `~` sorts before everything (pre-release),
/// `^` after the base version.
pub fn rpmvercmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    if a == b {
        return Equal;
    }
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    let sep = |c: u8| !c.is_ascii_alphanumeric() && c != b'~' && c != b'^';
    loop {
        while !a.is_empty() && sep(a[0]) {
            a = &a[1..];
        }
        while !b.is_empty() && sep(b[0]) {
            b = &b[1..];
        }
        // tilde: lower than anything, even the end
        match (a.first() == Some(&b'~'), b.first() == Some(&b'~')) {
            (true, true) => {
                a = &a[1..];
                b = &b[1..];
                continue;
            }
            (true, false) => return Less,
            (false, true) => return Greater,
            _ => {}
        }
        // caret: higher than the end, lower than anything else
        match (a.first() == Some(&b'^'), b.first() == Some(&b'^')) {
            (true, true) => {
                a = &a[1..];
                b = &b[1..];
                continue;
            }
            (true, false) => return if b.is_empty() { Greater } else { Less },
            (false, true) => return if a.is_empty() { Less } else { Greater },
            _ => {}
        }
        if a.is_empty() || b.is_empty() {
            break;
        }
        let numeric = a[0].is_ascii_digit();
        let take = |s: &[u8]| s.iter().take_while(|c| if numeric { c.is_ascii_digit() } else { c.is_ascii_alphabetic() }).count();
        let (la, lb) = (take(a), take(b));
        if lb == 0 {
            // different segment types: numeric is newer
            return if numeric { Greater } else { Less };
        }
        let (sa, sb) = (&a[..la], &b[..lb]);
        let ord = if numeric {
            let ta = sa.iter().skip_while(|&&c| c == b'0').copied().collect::<Vec<u8>>();
            let tb = sb.iter().skip_while(|&&c| c == b'0').copied().collect::<Vec<u8>>();
            ta.len().cmp(&tb.len()).then_with(|| ta.cmp(&tb))
        } else {
            sa.cmp(sb)
        };
        if ord != Equal {
            return ord;
        }
        a = &a[la..];
        b = &b[lb..];
    }
    a.len().cmp(&b.len())
}

/// Compares `[epoch:]version[-release]` like rpm (missing epoch = 0).
pub fn rpm_evr_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(s: &str) -> (u64, &str, &str) {
        let (e, rest) = match s.split_once(':') {
            Some((e, r)) if e.chars().all(|c| c.is_ascii_digit()) => (e.parse().unwrap_or(0), r),
            _ => (0, s),
        };
        let (v, r) = rest.rsplit_once('-').unwrap_or((rest, ""));
        (e, v, r)
    }
    let (ea, va, ra) = split(a.trim());
    let (eb, vb, rb) = split(b.trim());
    ea.cmp(&eb).then_with(|| rpmvercmp(va, vb)).then_with(|| if ra.is_empty() || rb.is_empty() { std::cmp::Ordering::Equal } else { rpmvercmp(ra, rb) })
}

/// dnf can report advisories that an installed newer version already fixes
/// (install-only packages: several kernels). `installed` lists every
/// installed version ("a, b"); the entry is dropped when the newest one is
/// at or past the fixed version.
fn fixed_by_newest_installed(v: &Vulnerability) -> bool {
    let (Some(inst), Some(fixed)) = (v.installed.as_deref(), v.fixed.as_deref()) else { return false };
    inst.split(", ").filter(|s| !s.is_empty()).max_by(|a, b| rpm_evr_cmp(a, b)).is_some_and(|newest| rpm_evr_cmp(newest, fixed) != std::cmp::Ordering::Less)
}

/// `normalize_output` of the kind.
pub fn normalize(v: serde_json::Value) -> Result<serde_json::Value, String> {
    let mut d: VulnerabilitiesData = serde_json::from_value(v).map_err(|e| format!("unexpected playbook output: {e}"))?;
    if d.source.as_deref() == Some("dnf") {
        d.vulns.retain(|v| !fixed_by_newest_installed(v));
    }
    let mut order: Vec<(String, String)> = Vec::new();
    let mut by_key: HashMap<(String, String), Vulnerability> = HashMap::new();
    for mut v in std::mem::take(&mut d.vulns) {
        v.aliases.sort();
        v.aliases.dedup();
        let k = dedup_key(&v);
        match by_key.get_mut(&k) {
            Some(a) => merge(a, v),
            None => {
                order.push(k.clone());
                by_key.insert(k, v);
            }
        }
    }
    d.vulns = order.into_iter().filter_map(|k| by_key.remove(&k)).collect();
    for v in &mut d.vulns {
        classify(v);
    }
    // most severe first, then package
    d.vulns.sort_by(|a, b| {
        Severity::parse(&b.severity).cmp(&Severity::parse(&a.severity)).then_with(|| a.package.cmp(&b.package)).then_with(|| a.id.cmp(&b.id))
    });
    serde_json::to_value(d).map_err(|e| e.to_string())
}

/// The filter in effect: the task's override, else the global setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filter {
    pub min: MinSeverity,
    pub only_fixable: bool,
}

impl Filter {
    pub fn effective(s: &Settings, d: &VulnerabilitiesData) -> Self {
        let min = d
            .filter
            .min_severity
            .as_deref()
            .and_then(MinSeverity::parse)
            .or_else(|| MinSeverity::parse(&s.vuln_min_severity))
            .unwrap_or(MinSeverity::At(Severity::High));
        Self { min, only_fixable: d.filter.only_fixable.unwrap_or(s.vuln_only_fixable) }
    }

    pub fn admits(&self, v: &Vulnerability) -> bool {
        self.min.admits(Severity::parse(&v.severity)) && (!self.only_fixable || v.fixed.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cvss3_scores() {
        let s = |v: &str| cvss3_base_score(v);
        assert_eq!(s("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H"), Some(9.8));
        assert_eq!(s("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:C/C:H/I:H/A:H"), Some(10.0));
        assert_eq!(s("CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:U/C:L/I:L/A:N"), Some(5.4));
        assert_eq!(s("CVSS:3.0/AV:L/AC:L/PR:L/UI:N/S:U/C:H/I:H/A:H"), Some(7.8));
        assert_eq!(s("CVSS:3.1/AV:N/AC:H/PR:N/UI:N/S:U/C:H/I:N/A:N"), Some(5.9));
        assert_eq!(s("CVSS:3.1/AV:N/AC:L/PR:L/UI:N/S:C/C:L/I:L/A:N"), Some(6.4));
        assert_eq!(s("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:N"), Some(0.0));
        // temporal metrics are ignored, order does not matter
        assert_eq!(s("CVSS:3.1/C:H/I:H/A:H/AV:N/AC:L/PR:N/UI:N/S:U/E:P"), Some(9.8));
        assert_eq!(s("CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:H/VI:H/VA:H/SC:N/SI:N/SA:N"), None);
        assert_eq!(s("AV:N/AC:L/Au:N/C:P/I:P/A:P"), None, "v2");
        assert_eq!(s("CVSS:3.1/AV:N/AC:L"), None, "incomplete");
        assert_eq!(s("CVSS:3.1/AV:X/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H"), None);
    }

    #[test]
    fn severity_scale() {
        assert_eq!(Severity::from_score(9.8), Severity::Critical);
        assert_eq!(Severity::from_score(7.0), Severity::High);
        assert_eq!(Severity::from_score(6.9), Severity::Medium);
        assert_eq!(Severity::from_score(0.1), Severity::Low);
        assert_eq!(Severity::from_score(0.0), Severity::Unknown);
        for (r, s) in [("Important", Severity::High), ("Moderate", Severity::Medium), ("unimportant", Severity::Low),
                       ("negligible", Severity::Low), ("CRITICAL", Severity::Critical), ("medium*", Severity::Medium)] {
            assert_eq!(Severity::from_rating(r), Some(s), "{r}");
        }
        assert_eq!(Severity::from_rating("not yet assigned"), None);
        assert_eq!(Severity::from_rating("end-of-life"), None);
        assert!(Severity::Critical > Severity::High && Severity::Low > Severity::Unknown);
    }

    fn vuln(id: &str, pkg: &str) -> Vulnerability {
        serde_json::from_value(json!({"id": id, "package": pkg})).unwrap()
    }

    #[test]
    fn classification_prefers_the_distribution_rating() {
        let mut v = vuln("CVE-1", "openssl");
        v.cvss = vec!["CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H".into(), "CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:U/C:L/I:L/A:N".into()];
        classify(&mut v);
        assert_eq!((v.cvss_score, v.severity.as_str()), (Some(9.8), "critical"), "highest score");
        v.rating = Some("low".into());
        classify(&mut v);
        assert_eq!(v.severity, "low", "distribution rating wins");
        v.rating = Some("not yet assigned".into());
        classify(&mut v);
        assert_eq!(v.severity, "critical", "no rating -> CVSS");
        let mut u = vuln("VuXML-1", "curl");
        classify(&mut u);
        assert_eq!((u.cvss_score, u.severity.as_str()), (None, "unknown"));
    }

    #[test]
    fn normalize_dedups_and_sorts() {
        let out = normalize(json!({
            "available": true, "source": "osv", "ecosystem": "Debian:12", "error": null, "checked_packages": 3, "not_covered": ["pve-manager"],
            "vulns": [
                {"id": "DEBIAN-CVE-2024-1", "aliases": ["CVE-2024-1"], "package": "openssl", "installed": "3.0.1", "fixed": null, "summary": "",
                 "url": "u1", "rating": null, "cvss": ["CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H"]},
                {"id": "DSA-5000-1", "aliases": ["CVE-2024-1", "CVE-2024-1"], "package": "openssl", "installed": "3.0.1", "fixed": "3.0.2",
                 "summary": "openssl security update", "url": "u2", "rating": null, "cvss": []},
                {"id": "DEBIAN-CVE-2024-9", "aliases": ["CVE-2024-9"], "package": "bash", "installed": "5.2", "fixed": null, "rating": "unimportant", "cvss": []},
                {"id": "CVE-2024-1", "aliases": ["CVE-2024-1"], "package": "curl", "installed": "8.0", "fixed": "8.1", "rating": "Moderate", "cvss": []}
            ],
            "filter": {"min_severity": null, "only_fixable": null}
        })).unwrap();
        let d: VulnerabilitiesData = serde_json::from_value(out).unwrap();
        assert_eq!(d.vulns.len(), 3, "the DSA and the DEBIAN-CVE entry are merged");
        let o = &d.vulns[0];
        assert_eq!((o.id.as_str(), o.package.as_str(), o.fixed.as_deref(), o.severity.as_str()), ("DSA-5000-1", "openssl", Some("3.0.2"), "critical"));
        assert_eq!(o.aliases, ["CVE-2024-1"]);
        assert_eq!(o.summary.as_deref(), Some("openssl security update"));
        assert_eq!(o.url.as_deref(), Some("u2"));
        assert_eq!((d.vulns[1].package.as_str(), d.vulns[1].severity.as_str()), ("curl", "medium"));
        assert_eq!((d.vulns[2].package.as_str(), d.vulns[2].severity.as_str()), ("bash", "low"));
        assert_eq!(d.not_covered, ["pve-manager"]);
        assert!(normalize(json!({"vulns": "x"})).is_err());
    }

    #[test]
    fn rpm_version_comparison() {
        use std::cmp::Ordering::*;
        for (a, b, want) in [
            ("1.0", "1.0", Equal), ("1.0", "1.1", Less), ("1.10", "1.9", Greater), ("1.0a", "1.0", Greater),
            ("1.0", "1.0a", Less), ("2.0", "2.0.1", Less), ("1.0~rc1", "1.0", Less), ("1.0~rc1", "1.0~rc2", Less),
            ("1.0^git1", "1.0", Greater), ("1.0^git1", "1.0.1", Less), ("1.001", "1.1", Equal), ("1.a", "1.1", Less),
            ("6.12.0", "6.12.0", Equal), ("264.22.1.el10_3", "211.22.1.el10_2", Greater), ("el9", "el10", Less),
        ] {
            assert_eq!(rpmvercmp(a, b), want, "{a} vs {b}");
        }
        assert_eq!(rpm_evr_cmp("6.12.0-264.22.1.el10_3", "6.12.0-211.22.1.el10_2"), Greater);
        assert_eq!(rpm_evr_cmp("1:3.2.1-1.fc41", "3.9-1.fc41"), Greater, "epoch wins");
        assert_eq!(rpm_evr_cmp("1:3.2.1-1.fc41", "1:3.2.2-1.el9"), Less);
        assert_eq!(rpm_evr_cmp("8.9.1-2.fc41", "0:8.9.1-2.fc41"), Equal, "missing epoch = 0");
        assert_eq!(rpm_evr_cmp("8.9.1", "8.9.1-2"), Equal, "no release: versions decide");
    }

    #[test]
    fn dnf_entries_fixed_by_a_newer_installed_kernel_are_dropped() {
        let out = normalize(json!({
            "available": true, "source": "dnf", "ecosystem": "dnf", "error": null, "checked_packages": 3, "not_covered": [],
            "vulns": [
                {"id": "CVE-1", "aliases": ["CVE-1"], "package": "kernel", "installed": "6.12.0-211.22.1.el10_2, 6.12.0-264.22.1.el10_3",
                 "fixed": "6.12.0-211.22.1.el10_2", "rating": "Important"},
                {"id": "CVE-2", "aliases": ["CVE-2"], "package": "kernel", "installed": "6.12.0-211.22.1.el10_2, 6.12.0-264.22.1.el10_3",
                 "fixed": "6.12.0-300.1.1.el10_4", "rating": "Critical"},
                {"id": "CVE-3", "aliases": ["CVE-3"], "package": "openssl", "installed": "1:3.2.1-1", "fixed": "1:3.2.2-1", "rating": "Moderate"},
                {"id": "CVE-4", "aliases": ["CVE-4"], "package": "gone", "installed": null, "fixed": "1.0", "rating": "Low"}
            ]
        })).unwrap();
        let d: VulnerabilitiesData = serde_json::from_value(out).unwrap();
        let ids: Vec<&str> = d.vulns.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["CVE-2", "CVE-3", "CVE-4"]);
        // only dnf data is compared this way (Debian versions follow other rules)
        let osv = normalize(json!({"available": true, "source": "osv", "ecosystem": "Debian:12", "error": null, "checked_packages": 1,
            "vulns": [{"id": "X", "package": "p", "installed": "2.0", "fixed": "1.0"}]})).unwrap();
        assert_eq!(osv["vulns"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn filter() {
        let mut s = Settings::default();
        let mut d: VulnerabilitiesData = serde_json::from_value(json!({
            "available": true, "source": "dnf", "ecosystem": "dnf5", "error": null, "checked_packages": 1, "vulns": []})).unwrap();
        let f = Filter::effective(&s, &d);
        assert_eq!(f, Filter { min: MinSeverity::At(Severity::High), only_fixable: true }, "defaults");
        let mut v = vuln("CVE-1", "x");
        v.severity = "high".into();
        assert!(!f.admits(&v), "no fix");
        v.fixed = Some("2".into());
        assert!(f.admits(&v));
        v.severity = "medium".into();
        assert!(!f.admits(&v));
        s.vuln_min_severity = "all".into();
        s.vuln_only_fixable = false;
        v.severity = "unknown".into();
        v.fixed = None;
        assert!(Filter::effective(&s, &d).admits(&v), "all includes unknown");
        // the task override wins
        d.filter.min_severity = Some("critical".into());
        d.filter.only_fixable = Some(true);
        assert_eq!(Filter::effective(&s, &d), Filter { min: MinSeverity::At(Severity::Critical), only_fixable: true });
        assert!(MinSeverity::parse("severe").is_none());
    }
}
