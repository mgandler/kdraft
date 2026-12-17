//! Tells cargo to build this crate again when the variables that make up
//! the version string change. The string itself is composed in `lib.rs`
//! from `option_env!`, so the rule can be read and tested there; without
//! these lines a string from an earlier build would be cached into a
//! release.

fn main() {
    for v in [
        "KDRAFT_VERSION",
        "KDRAFT_COMMIT",
        "KDRAFT_BUILD_DATE",
        "KDRAFT_RELEASE",
    ] {
        println!("cargo:rerun-if-env-changed={v}");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
