//! Log file analysis: classify lines as error / warning.

use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;

/// Upper bound for stored findings per file (counts are always complete).
pub const MAX_FINDINGS: usize = 500;
/// Upper bound for a single stored finding line.
const MAX_LINE: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub line_no: usize,
    pub severity: Severity,
    pub line: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Analysis {
    pub error_count: usize,
    pub warning_count: usize,
    pub findings: Vec<Finding>,
}

static ERROR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(errors?|err|fail(s|ed|ure|ing)?|fatal|crit(ical)?|panic|emerg(ency)?|alert|segfault|segmentation fault|oom[- ]?kill(er|ed)?|out of memory|call trace|kernel bug|i/o error|corrupt(ed|ion)?)\b",
    )
    .unwrap()
});

static WARNING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(warn(ing|ings)?|deprecated|denied|refused|timed? ?out|timeout|retry(ing)?|unable|invalid|degraded)\b")
        .unwrap()
});

/// Lines that contain an error keyword but report that everything is fine.
static BENIGN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(\b(no|0|zero|without) (errors?|failures?|warnings?)\b|\b(errors?|failures?|warnings?)[=:] ?0\b|\berror_?log\b|\bfailover\b|-errors\b)",
    )
    .unwrap()
});

pub fn classify(line: &str) -> Option<Severity> {
    if line.trim().is_empty() {
        return None;
    }
    let benign = BENIGN_RE.is_match(line);
    if ERROR_RE.is_match(line) {
        if !benign {
            return Some(Severity::Error);
        }
        // "0 errors, 3 warnings" etc. – still look for a warning keyword outside the benign part
        let stripped = BENIGN_RE.replace_all(line, "");
        if ERROR_RE.is_match(&stripped) {
            return Some(Severity::Error);
        }
        if WARNING_RE.is_match(&stripped) {
            return Some(Severity::Warning);
        }
        return None;
    }
    if WARNING_RE.is_match(line) {
        let stripped = BENIGN_RE.replace_all(line, "");
        if WARNING_RE.is_match(&stripped) {
            return Some(Severity::Warning);
        }
    }
    None
}

pub fn analyze(content: &str) -> Analysis {
    let mut a = Analysis::default();
    for (idx, line) in content.lines().enumerate() {
        let Some(sev) = classify(line) else { continue };
        match sev {
            Severity::Error => a.error_count += 1,
            Severity::Warning => a.warning_count += 1,
        }
        if a.findings.len() < MAX_FINDINGS {
            let mut l = line.trim_end().to_string();
            if l.len() > MAX_LINE {
                let mut end = MAX_LINE;
                while !l.is_char_boundary(end) {
                    end -= 1;
                }
                l.truncate(end);
                l.push('…');
            }
            a.findings.push(Finding { line_no: idx + 1, severity: sev, line: l });
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_errors() {
        for l in [
            "Nov 06 12:00:01 host kernel: EXT4-fs error (device sda1): bad block",
            "systemd[1]: nginx.service: Failed with result 'exit-code'.",
            "kernel: Out of memory: Killed process 1234 (java)",
            "app[42]: FATAL: database connection lost",
            "kernel: segfault at 0 ip 00007f sp 00007ff error 4 in libc.so",
            "sshd[1]: error: kex_exchange_identification: Connection closed",
            "kernel: blk_update_request: I/O error, dev sdb, sector 1234",
        ] {
            assert_eq!(classify(l), Some(Severity::Error), "{l}");
        }
    }

    #[test]
    fn classifies_warnings() {
        for l in [
            "Nov 06 12:00:01 host app: WARNING: disk almost full",
            "sshd[99]: Connection refused by peer",
            "dnf: Deprecated option used",
            "audit: avc: denied { read } for pid=1",
            "chronyd: Operation timed out",
        ] {
            assert_eq!(classify(l), Some(Severity::Warning), "{l}");
        }
    }

    #[test]
    fn ignores_benign_and_normal_lines() {
        for l in [
            "",
            "systemd[1]: Started Session 42 of user root.",
            "backup finished with 0 errors",
            "fsck: no errors found",
            "stats: errors=0 dropped=0",
            "nginx: using error_log /var/log/nginx/error_log",
        ] {
            assert_eq!(classify(l), None, "{l}");
        }
    }

    #[test]
    fn benign_with_other_warning_is_warning() {
        assert_eq!(classify("build done: 0 errors, deprecated api used"), Some(Severity::Warning));
    }

    #[test]
    fn analyze_counts_and_line_numbers() {
        let content = "ok line\nERROR something broke\nwarning: careful\nanother ok\nfailed to start\n";
        let a = analyze(content);
        assert_eq!(a.error_count, 2);
        assert_eq!(a.warning_count, 1);
        assert_eq!(a.findings.iter().map(|f| f.line_no).collect::<Vec<_>>(), vec![2, 3, 5]);
        assert_eq!(a.findings[1].severity, Severity::Warning);
    }

    #[test]
    fn analyze_caps_findings_but_not_counts() {
        let content = "error x\n".repeat(MAX_FINDINGS + 10);
        let a = analyze(&content);
        assert_eq!(a.error_count, MAX_FINDINGS + 10);
        assert_eq!(a.findings.len(), MAX_FINDINGS);
    }
}
