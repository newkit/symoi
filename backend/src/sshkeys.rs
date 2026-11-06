//! SSH key handling via `ssh-keygen` (import validation, generation, fingerprints).

use anyhow::{bail, Context};
use std::{os::unix::fs::PermissionsExt, path::Path};
use tokio::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub struct KeyMaterial {
    pub key_type: String,
    pub public_key: String,
    pub private_key: String,
    pub fingerprint: String,
}

fn normalize_private(key: &str) -> String {
    let mut k = key.replace("\r\n", "\n").trim().to_string();
    k.push('\n');
    k
}

async fn run(cmd: &mut Command) -> anyhow::Result<String> {
    let out = cmd.stdin(std::process::Stdio::null()).output().await.context("failed to run ssh-keygen")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

async fn fingerprint(dir: &Path, public_key: &str) -> anyhow::Result<String> {
    let pub_path = dir.join("fp.pub");
    tokio::fs::write(&pub_path, format!("{public_key}\n")).await?;
    let out = run(Command::new("ssh-keygen").arg("-l").arg("-E").arg("sha256").arg("-f").arg(&pub_path))
        .await
        .context("invalid public key")?;
    out.split_whitespace().nth(1).map(str::to_string).context("unexpected ssh-keygen -l output")
}

fn key_type(public_key: &str) -> String {
    public_key.split_whitespace().next().unwrap_or("unknown").to_string()
}

/// Validate a pasted private key, derive the public key if not given and
/// check that both belong together.
pub async fn import(private_key: &str, public_key: Option<&str>) -> anyhow::Result<KeyMaterial> {
    let private_key = normalize_private(private_key);
    if !private_key.contains("PRIVATE KEY") {
        bail!("this does not look like a private key (expected a PEM/OpenSSH 'PRIVATE KEY' block)");
    }
    let dir = tempfile::tempdir()?;
    let key_path = dir.path().join("key");
    tokio::fs::write(&key_path, &private_key).await?;
    tokio::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).await?;
    let derived = run(Command::new("ssh-keygen").arg("-y").arg("-P").arg("").arg("-f").arg(&key_path))
        .await
        .map_err(|e| anyhow::anyhow!("invalid private key (passphrase-protected keys are not supported): {e}"))?;

    let public = match public_key.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => {
            let given: Vec<&str> = p.split_whitespace().take(2).collect();
            let derived_parts: Vec<&str> = derived.split_whitespace().take(2).collect();
            if given != derived_parts {
                bail!("public key does not match the private key");
            }
            p.to_string()
        }
        None => derived,
    };
    let fingerprint = fingerprint(dir.path(), &public).await?;
    Ok(KeyMaterial { key_type: key_type(&public), public_key: public, private_key, fingerprint })
}

/// Generate a new key pair without passphrase.
pub async fn generate(kind: &str, comment: &str) -> anyhow::Result<KeyMaterial> {
    let (t, bits): (&str, Option<&str>) = match kind {
        "ed25519" => ("ed25519", None),
        "rsa" => ("rsa", Some("4096")),
        _ => bail!("key_type must be 'ed25519' or 'rsa'"),
    };
    let dir = tempfile::tempdir()?;
    let key_path = dir.path().join("key");
    let mut cmd = Command::new("ssh-keygen");
    cmd.arg("-q").arg("-t").arg(t).arg("-N").arg("").arg("-C").arg(comment).arg("-f").arg(&key_path);
    if let Some(b) = bits {
        cmd.arg("-b").arg(b);
    }
    run(&mut cmd).await?;
    let private_key = tokio::fs::read_to_string(&key_path).await?;
    let public_key = tokio::fs::read_to_string(dir.path().join("key.pub")).await?.trim().to_string();
    let fingerprint = fingerprint(dir.path(), &public_key).await?;
    Ok(KeyMaterial { key_type: key_type(&public_key), public_key, private_key, fingerprint })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn generate_and_reimport() {
        let k = generate("ed25519", "test@symo").await.unwrap();
        assert_eq!(k.key_type, "ssh-ed25519");
        assert!(k.fingerprint.starts_with("SHA256:"));
        assert!(k.public_key.ends_with("test@symo"));

        let imported = import(&k.private_key, None).await.unwrap();
        assert_eq!(imported.fingerprint, k.fingerprint);
        let with_pub = import(&k.private_key, Some(&k.public_key)).await.unwrap();
        assert_eq!(with_pub.public_key, k.public_key);

        let other = generate("ed25519", "other").await.unwrap();
        assert!(import(&k.private_key, Some(&other.public_key)).await.is_err());
    }

    #[tokio::test]
    async fn import_rejects_garbage() {
        assert!(import("hello", None).await.is_err());
        assert!(import("-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----", None)
            .await
            .is_err());
        assert!(generate("dsa", "x").await.is_err());
    }
}
