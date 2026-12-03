//! Embeds the git commit of the build as `SYMO_GIT_COMMIT` (shown by
//! `GET /api/version`). Taken from the environment variable of the same name
//! if set (container builds: `.git` is not in the build context, run.sh passes
//! it as a build argument), otherwise from `git rev-parse`; empty when neither
//! is available (e.g. a source tarball).

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(env!("CARGO_MANIFEST_DIR")).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

fn main() {
    println!("cargo:rerun-if-env-changed=SYMO_GIT_COMMIT");
    let commit = match std::env::var("SYMO_GIT_COMMIT").ok().filter(|c| !c.trim().is_empty()) {
        Some(c) => c.trim().to_string(),
        None => {
            // rebuild when HEAD moves: a commit, checkout or pull changes HEAD or its ref
            if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
                let dir = Path::new(&dir);
                println!("cargo:rerun-if-changed={}", dir.join("HEAD").display());
                println!("cargo:rerun-if-changed={}", dir.join("packed-refs").display());
                if let Some(r) = git(&["symbolic-ref", "-q", "HEAD"]) {
                    println!("cargo:rerun-if-changed={}", dir.join(r).display());
                }
            }
            git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_default()
        }
    };
    println!("cargo:rustc-env=SYMO_GIT_COMMIT={commit}");
}
