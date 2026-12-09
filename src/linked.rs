//! What a build script hands the linker beside an executable's objects: a
//! Windows resource file each, written where cargo builds and linked into
//! that executable alone ([`link`]), and the icon files a crate keeps,
//! read by name ([`icons`]). The file acts of the build helper every
//! binary crate shares; what each executable says, and the bytes of its
//! resource file, are `xmip-core-node`'s `executable`, which opens no file
//! (ADR-0058 clause 1). A build script is one line:
//!
//! ```ignore
//! node::executable::linked(
//!     env!("CARGO_PKG_NAME"),
//!     env!("CARGO_PKG_VERSION"),
//!     file::linked::icons("src/icon"),
//!     file::linked::link,
//! )
//! ```
//!
//! ADR-0053, amendment 2026-12-06: every executable Xmip builds says what
//! it is, and carries the Xmip icon with a badge for what it does.

use std::path::{Path, PathBuf};

/// Whether the build's target links a resource file as it is: Windows,
/// with Microsoft's linker. Elsewhere an executable carries no resources,
/// and a build of another toolchain would need the file converted first.
fn links_resources() -> bool {
    let told = |name: &str, value: &str| std::env::var(name).is_ok_and(|told| told == value);
    told("CARGO_CFG_TARGET_OS", "windows") && told("CARGO_CFG_TARGET_ENV", "msvc")
}

/// A reading of the icon files a crate keeps in `folder`, beneath its
/// manifest: each by its name, none where it is not there. Cargo is told to
/// run the build script again when anything in the folder changes; a crate
/// that keeps no folder is told nothing, since a path that is not there
/// would have every build run it again.
#[expect(
    clippy::print_stdout,
    reason = "cargo reads a build script's directives from its standard output"
)]
pub fn icons(folder: &str) -> impl Fn(&str) -> Option<Vec<u8>> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR")
        .map_or_else(PathBuf::new, PathBuf::from)
        .join(folder);
    if root.is_dir() {
        println!("cargo::rerun-if-changed={}", root.display());
    }
    move |name| std::fs::read(root.join(name)).ok()
}

/// `file`, the resource file of the executable `executable`, written into
/// the build's output directory and linked into that executable alone; on
/// a target that links none, nothing.
///
/// # Errors
/// Cargo named no output directory, or the file could not be written there.
#[expect(
    clippy::print_stdout,
    reason = "cargo reads a build script's directives from its standard output"
)]
pub fn link(executable: &str, file: &[u8]) -> Result<(), String> {
    if !links_resources() {
        return Ok(());
    }
    let out = std::env::var_os("OUT_DIR")
        .ok_or("cargo names a build script's output directory in OUT_DIR, and named none")?;
    let path = Path::new(&out).join(format!("{executable}.res"));
    std::fs::write(&path, file).map_err(|error| format!("{}: {error}", path.display()))?;
    println!("cargo::rustc-link-arg-bin={executable}={}", path.display());
    Ok(())
}
