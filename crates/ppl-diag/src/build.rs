//! Build identity: package, version, commit, profile, target and compiler.
//!
//! Each binary embeds its identity with [`build_info!`](crate::build_info)
//! (its `build.rs` calls [`buildscript::emit`](crate::buildscript::emit)) and
//! registers it once at start-up, so libraries such as the GUI can show it.

use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    /// Cargo package that built the binary (`ppl-cli`, `prime-emulator`).
    pub package: &'static str,
    pub version: &'static str,
    /// Abbreviated commit, or `unknown` outside a git checkout.
    pub git_sha: &'static str,
    /// Whether tracked files differed from the commit when the build script
    /// last ran; `None` when the binary does not track it.
    pub git_dirty: Option<bool>,
    /// Cargo profile directory (`debug`, `release`, `dev-full`, ...).
    pub profile: &'static str,
    pub target: &'static str,
    pub rustc: &'static str,
    /// The binary package's `CARGO_MANIFEST_DIR` at build time.
    pub manifest_dir: &'static str,
}

impl BuildInfo {
    /// The commit with a `-dirty` suffix when the tree was dirty.
    pub fn commit(&self) -> String {
        match self.git_dirty {
            Some(true) => format!("{}-dirty", self.git_sha),
            _ => self.git_sha.to_owned(),
        }
    }

    /// `6f04f32-dirty, release, aarch64-apple-darwin, rustc 1.100.1`
    pub fn summary(&self) -> String {
        format!(
            "{}, {}, {}, rustc {}",
            self.commit(),
            self.profile,
            self.target,
            self.rustc
        )
    }

    /// `0.2.0 (6f04f32, release, aarch64-apple-darwin, rustc 1.100.1)`
    pub fn long_version(&self) -> String {
        format!("{} ({})", self.version, self.summary())
    }

    /// The checkout the binary was built from, when it still exists there.
    pub fn source_root(&self) -> Option<PathBuf> {
        let root = PathBuf::from(self.manifest_dir)
            .parent()?
            .parent()?
            .to_path_buf();
        (root.join("Cargo.toml").is_file() && root.join("crates").is_dir()).then_some(root)
    }

    /// The identity as one JSON object (no serde dependency here).
    pub fn to_json(&self) -> String {
        let dirty = match self.git_dirty {
            Some(true) => "true",
            Some(false) => "false",
            None => "null",
        };
        format!(
            "{{\"package\":{},\"version\":{},\"git_sha\":{},\"git_dirty\":{dirty},\"profile\":{},\"target\":{},\"rustc\":{}}}",
            json_string(self.package),
            json_string(self.version),
            json_string(self.git_sha),
            json_string(self.profile),
            json_string(self.target),
            json_string(self.rustc),
        )
    }
}

/// Reads the `PPL_GIT_DIRTY` value a build script emitted.
pub fn parse_dirty(value: &str) -> Option<bool> {
    match value {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

static CURRENT: OnceLock<BuildInfo> = OnceLock::new();

/// Records the running binary's identity; later calls are ignored.
pub fn register(info: BuildInfo) {
    let _ = CURRENT.set(info);
}

/// The running binary's identity, when its `main` registered one.
pub fn current() -> Option<&'static BuildInfo> {
    CURRENT.get()
}

/// The identity line for reports: the registered build, or just the
/// library version when no binary registered one (tests).
pub fn describe_current() -> String {
    current().map_or_else(
        || format!("{} (build not registered)", env!("CARGO_PKG_VERSION")),
        BuildInfo::long_version,
    )
}

pub(crate) fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The calling binary's [`BuildInfo`]. Its package's `build.rs` must call
/// [`buildscript::emit`](crate::buildscript::emit).
#[macro_export]
macro_rules! build_info {
    () => {
        $crate::BuildInfo {
            package: env!("CARGO_PKG_NAME"),
            version: env!("CARGO_PKG_VERSION"),
            git_sha: env!("PPL_GIT_SHA"),
            git_dirty: $crate::build::parse_dirty(env!("PPL_GIT_DIRTY")),
            profile: env!("PPL_BUILD_PROFILE"),
            target: env!("PPL_BUILD_TARGET"),
            rustc: env!("PPL_RUSTC_VERSION"),
            manifest_dir: env!("CARGO_MANIFEST_DIR"),
        }
    };
}

/// A `&'static str` for clap's `long_version`, built at compile time.
#[macro_export]
macro_rules! long_version {
    () => {
        concat!(
            env!("CARGO_PKG_VERSION"),
            " (",
            env!("PPL_BUILD_SUMMARY"),
            ")"
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(dirty: Option<bool>) -> BuildInfo {
        BuildInfo {
            package: "ppl-cli",
            version: "0.2.0",
            git_sha: "6f04f32",
            git_dirty: dirty,
            profile: "release",
            target: "aarch64-apple-darwin",
            rustc: "1.100.1",
            manifest_dir: "/nowhere/crates/ppl-cli",
        }
    }

    #[test]
    fn long_version_names_commit_profile_target_and_compiler() {
        assert_eq!(
            sample(Some(true)).long_version(),
            "0.2.0 (6f04f32-dirty, release, aarch64-apple-darwin, rustc 1.100.1)"
        );
        assert_eq!(sample(None).commit(), "6f04f32");
        assert_eq!(sample(Some(false)).commit(), "6f04f32");
    }

    #[test]
    fn json_is_a_flat_object_with_nullable_dirty_flag() {
        assert_eq!(
            sample(None).to_json(),
            "{\"package\":\"ppl-cli\",\"version\":\"0.2.0\",\"git_sha\":\"6f04f32\",\"git_dirty\":null,\"profile\":\"release\",\"target\":\"aarch64-apple-darwin\",\"rustc\":\"1.100.1\"}"
        );
        assert_eq!(json_string("a\"b\\c\n\u{1}"), "\"a\\\"b\\\\c\\n\\u0001\"");
    }

    #[test]
    fn missing_checkout_has_no_source_root() {
        assert_eq!(sample(None).source_root(), None);
    }
}
