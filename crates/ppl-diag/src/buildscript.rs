//! Build-script side of [`build_info!`](crate::build_info).
//!
//! A binary package adds `ppl-diag` as a build dependency (without default
//! features) and calls [`emit`] from its `build.rs`. It sets
//! `PPL_GIT_SHA`, `PPL_GIT_DIRTY`, `PPL_BUILD_PROFILE`, `PPL_BUILD_TARGET`,
//! `PPL_RUSTC_VERSION` and `PPL_BUILD_SUMMARY` for the package's code.
//!
//! The script reruns when the commit changes (`HEAD`, the current branch
//! ref, `packed-refs`). With [`Dirty::Track`] it also reruns when the index or
//! any file under `crates/` changes, so the dirty flag follows edits; that
//! costs a rebuild of the package, which suits a leaf binary only. The flag
//! describes the tree when the script last ran. `PPL_BUILD_GIT_SHA`
//! overrides the commit for builds without git.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Whether the binary reports uncommitted changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dirty {
    /// Recompute on index and `crates/` changes (rebuilds the package).
    Track,
    /// Recompute only when the commit changes; dirty state is unknown.
    Ignore,
}

pub fn emit(dirty: Dirty) {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PPL_BUILD_GIT_SHA");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());

    let (sha, dirty_flag) = match env::var("PPL_BUILD_GIT_SHA") {
        Ok(sha) if !sha.trim().is_empty() => (sha.trim().to_owned(), None),
        _ => git_identity(&manifest, dirty),
    };
    let profile = profile_name();
    let target = env::var("TARGET").unwrap_or_else(|_| "unknown".into());
    let rustc = rustc_version();
    let commit = match dirty_flag {
        Some(true) => format!("{sha}-dirty"),
        _ => sha.clone(),
    };
    println!("cargo:rustc-env=PPL_GIT_SHA={sha}");
    println!(
        "cargo:rustc-env=PPL_GIT_DIRTY={}",
        match dirty_flag {
            Some(true) => "1",
            Some(false) => "0",
            None => "",
        }
    );
    println!("cargo:rustc-env=PPL_BUILD_PROFILE={profile}");
    println!("cargo:rustc-env=PPL_BUILD_TARGET={target}");
    println!("cargo:rustc-env=PPL_RUSTC_VERSION={rustc}");
    println!("cargo:rustc-env=PPL_BUILD_SUMMARY={commit}, {profile}, {target}, rustc {rustc}");
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn watch(path: &Path) {
    // A missing path would make Cargo rerun the script on every build.
    if path.exists() {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

fn git_identity(manifest: &Path, dirty: Dirty) -> (String, Option<bool>) {
    let Some(sha) = git(manifest, &["rev-parse", "--short", "HEAD"]) else {
        return ("unknown".into(), None);
    };
    if let Some(git_dir) = git(manifest, &["rev-parse", "--absolute-git-dir"]) {
        let git_dir = PathBuf::from(git_dir);
        watch(&git_dir.join("HEAD"));
        let common = git(manifest, &["rev-parse", "--git-common-dir"])
            .map(PathBuf::from)
            .map(|p| if p.is_absolute() { p } else { manifest.join(p) })
            .unwrap_or_else(|| git_dir.clone());
        if let Some(reference) = git(manifest, &["symbolic-ref", "-q", "HEAD"]) {
            watch(&common.join(reference));
        }
        watch(&common.join("packed-refs"));
        if dirty == Dirty::Track {
            watch(&git_dir.join("index"));
            if let Some(crates) = manifest.parent() {
                watch(crates);
            }
        }
    }
    let flag = match dirty {
        Dirty::Track => {
            git(manifest, &["status", "--porcelain", "--untracked-files=no"]).map(|s| !s.is_empty())
        }
        Dirty::Ignore => None,
    };
    (sha, flag)
}

/// The profile directory from `OUT_DIR` (`.../<profile>/build/<pkg>-<hash>/out`,
/// or `.../<profile>/build/<pkg>/<hash>/out` in newer Cargo), which names
/// custom profiles such as `dev-full`; `PROFILE` says only debug or release.
fn profile_name() -> String {
    env::var_os("OUT_DIR")
        .and_then(|out| profile_from_out_dir(Path::new(&out)))
        .or_else(|| env::var("PROFILE").ok())
        .unwrap_or_else(|| "unknown".into())
}

fn profile_from_out_dir(out: &Path) -> Option<String> {
    let build = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))?;
    build
        .parent()?
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

fn rustc_version() -> String {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .nth(1)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::profile_from_out_dir;
    use std::path::Path;

    #[test]
    fn profile_comes_from_the_directory_above_build() {
        for (out, profile) in [
            ("/t/debug/build/ppl-cli-0123abcd/out", "debug"),
            ("/t/debug/build/ppl-cli/0123abcd/out", "debug"),
            ("/t/aarch64-apple-darwin/release/build/x-1/out", "release"),
            ("/t/dev-full/build/x/1/out", "dev-full"),
        ] {
            assert_eq!(
                profile_from_out_dir(Path::new(out)).as_deref(),
                Some(profile)
            );
        }
    }
}
