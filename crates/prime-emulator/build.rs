// Link libatomic on Linux: Unicorn 2.x (built from source by `unicorn-engine-sys`)
// references the 16-byte atomic helpers (`__atomic_*_16`) from its bundled
// QEMU TCG code. On Fedora's toolchain (GCC 16 + rust-lld) these are provided
// by libatomic, which is not pulled in automatically. Verified during Phase 1
// (see docs/history/FEDORA_COMPATIBILITY.md, finding F-2).
//
// macOS has no separate libatomic: clang's compiler-rt provides the helpers.
//
// Build identity (`prime-emulator --version`, `protocol --json`) follows the
// commit only: tracking uncommitted edits would rebuild this large library on
// every change. `ppl doctor` compares the commit with `ppl`'s and warns when
// the helper is older than its sources.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    ppl_diag::buildscript::emit(ppl_diag::buildscript::Dirty::Ignore);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=atomic");
    }
}
