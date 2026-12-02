//! The one place in kdraft that uses `unsafe`: loading OpenCascade's
//! compiled WebAssembly module from the disk cache, so that the 20-60 s
//! compile runs once per installation and not every time a STEP model is
//! opened.
//!
//! Reviewed exception to `forbid(unsafe_code)` (decided by the project
//! owner, see docs/STEP.md). Nothing else may be added to this module.
#![allow(unsafe_code)]

use occt_wasm::wasmtime::{Engine, Module};

/// Turns bytes that kdraft itself wrote with `Module::serialize` back into
/// a module.
///
/// # Safety (why this is acceptable, and what it does not protect against)
///
/// `Module::deserialize` trusts its input as machine code: wasmtime only
/// checks a header, so bytes made by anyone else run as native code with
/// the user's rights. A tampered cache file is code execution as the user.
///
/// What limits it, enforced by the caller (`kernel::load_module`):
/// - the file lives in the user's own cache folder, which other users
///   cannot write to; whoever can write there can already run code as
///   this user;
/// - its name is derived from the pinned occt-wasm version (which fixes the
///   embedded WebAssembly), the target and the engine's compatibility hash
///   (wasmtime's version and compiler settings), so a module for another
///   build is never picked up;
/// - the blake3 hash of the bytes, recorded when the module was written,
///   is checked on the bytes in memory right before this call (no window
///   between check and load); a missing or different hash, or any error
///   here, makes the caller compile again and overwrite the file.
///
/// The hash catches truncation, disk errors and stale files; it does not
/// stop a deliberate attacker who can write to the user's cache folder.
pub(crate) fn deserialize(engine: &Engine, bytes: &[u8]) -> Option<Module> {
    // SAFETY: see above; `bytes` were checked against the recorded hash of
    // a module this program serialized with the same engine configuration.
    unsafe { Module::deserialize(engine, bytes) }.ok()
}
