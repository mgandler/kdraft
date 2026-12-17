//! What this build of kdraft calls itself.
//!
//! One string, used by the editor's About box and by `kdraft --version`,
//! so the two can never disagree. It is baked in when the crate is
//! compiled, from variables kdraft defines for itself (the build knows
//! nothing of GitHub; the workflow translates its own variables into
//! these):
//!
//! | variable | what it is |
//! | --- | --- |
//! | `KDRAFT_VERSION` | the version to show; default: this crate's |
//! | `KDRAFT_COMMIT` | the commit built, long or short |
//! | `KDRAFT_BUILD_DATE` | the day it was built, `YYYY-MM-DD` |
//! | `KDRAFT_RELEASE` | `1` when the build comes from a version tag |
//!
//! Nothing is read from git and no repository is needed: a source
//! tarball builds and says so ("built from source"), which is also what
//! a build on a developer's machine says. `build.rs` asks cargo to
//! rebuild when any of the variables changes.
//!
//! Drawings do not carry this string. A title block and a PDF say
//! `kdraft <version>` and nothing else: a commit in a drawing would
//! change what every page looks like on every push, which is churn in
//! documents meant to be issued and compared, and it would make the
//! golden page tests differ per build. Provenance belongs in the
//! document (`kdraft check`, the file itself), not in the frame.

#![forbid(unsafe_code)]

use std::sync::OnceLock;

/// The released version, as in `Cargo.toml` (and in a drawing's title
/// block). Never carries a commit.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Said of a build that was not made by the release workflow.
pub const FROM_SOURCE: &str = "built from source";

/// Marks a build made from the main branch rather than a version tag.
pub const DEV: &str = "dev";

/// How many characters of a commit are shown.
pub const COMMIT_CHARS: usize = 7;

/// The whole string: the About box and `kdraft --version`.
///
/// - from a version tag: `0.2.0`
/// - a development build: `0.1.0 dev 1a2b3c4 (2026-12-17)`
/// - anywhere else: `0.1.0 (built from source)`
pub fn long() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| {
        compose(
            option_env!("KDRAFT_VERSION").unwrap_or(VERSION),
            option_env!("KDRAFT_COMMIT"),
            option_env!("KDRAFT_BUILD_DATE"),
            matches!(option_env!("KDRAFT_RELEASE"), Some("1" | "yes" | "true")),
        )
    })
    .as_str()
}

/// True when this build came from a version tag.
pub fn is_release() -> bool {
    matches!(option_env!("KDRAFT_RELEASE"), Some("1" | "yes" | "true"))
}

/// The commit this build was made from, shortened, if it was told one.
pub fn commit() -> Option<&'static str> {
    short(option_env!("KDRAFT_COMMIT"))
}

fn short(commit: Option<&str>) -> Option<&str> {
    commit
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| &c[..c.len().min(COMMIT_CHARS)])
}

/// The rule, so that it can be read and tested in one place.
fn compose(version: &str, commit: Option<&str>, date: Option<&str>, release: bool) -> String {
    let version = version.trim();
    let version = if version.is_empty() { VERSION } else { version };
    if release {
        // A released version says itself and nothing else: the tag, the
        // Cargo version and the installer all carry the same text.
        return version.to_string();
    }
    let date = date.map(str::trim).filter(|d| !d.is_empty());
    match (short(commit), date) {
        (Some(c), Some(d)) => format!("{version} {DEV} {c} ({d})"),
        (Some(c), None) => format!("{version} {DEV} {c}"),
        // Nothing to tell this build from another: say so plainly, so
        // that it is not taken for a release.
        (None, Some(d)) => format!("{version} ({FROM_SOURCE}, {d})"),
        (None, None) => format!("{version} ({FROM_SOURCE})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_shapes() {
        // From a tag: the version alone, whatever else is set.
        assert_eq!(
            compose("0.2.0", Some("1a2b3c4d5e6f"), Some("2026-12-17"), true),
            "0.2.0"
        );
        // A development build: told apart by its commit.
        assert_eq!(
            compose("0.1.0", Some("1a2b3c4d5e6f"), Some("2026-12-17"), false),
            "0.1.0 dev 1a2b3c4 (2026-12-17)"
        );
        assert_eq!(
            compose("0.1.0", Some("1a2b3c4d5e6f"), None, false),
            "0.1.0 dev 1a2b3c4"
        );
        // Built by hand, or from a source tarball: no commit to show.
        assert_eq!(
            compose("0.1.0", None, None, false),
            "0.1.0 (built from source)"
        );
        assert_eq!(
            compose("0.1.0", Some("  "), Some(""), false),
            "0.1.0 (built from source)"
        );
        // A commit shorter than the cut is kept whole.
        assert_eq!(compose("0.1.0", Some("abc"), None, false), "0.1.0 dev abc");
        // An empty version falls back to this crate's own.
        assert_eq!(compose("  ", None, None, true), VERSION);
    }

    /// Nothing that draws may depend on this crate: a per-build string
    /// in a title block would change every page on every push and make
    /// the golden page tests differ per build. The rule is kept by the
    /// dependency graph, so it is checked there.
    #[test]
    fn only_the_two_programs_say_which_build_this_is() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..");
        let mut users = Vec::new();
        for e in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
            let manifest = e.path().join("Cargo.toml");
            let Ok(text) = std::fs::read_to_string(&manifest) else {
                continue;
            };
            if text.contains("kdraft-version") && !text.contains("name = \"kdraft-version\"") {
                users.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        users.sort();
        assert_eq!(users, ["kdraft-cli", "kdraft-ui"], "{users:?}");
    }

    #[test]
    fn this_build_says_something_sensible() {
        let t = long();
        assert!(
            t.starts_with(VERSION) || t.starts_with(char::is_numeric),
            "{t}"
        );
        assert!(!t.is_empty());
        // Nothing but a release calls itself a bare version.
        if !is_release() {
            assert!(t.len() > VERSION.len(), "{t}");
        }
    }
}
