// Link libatomic on Linux: Unicorn 2.x (built from source by `unicorn-engine-sys`)
// references the 16-byte atomic helpers (`__atomic_*_16`) from its bundled
// QEMU TCG code. On Fedora's toolchain (GCC 16 + rust-lld) these are provided
// by libatomic, which is not pulled in automatically. Verified during Phase 1
// (see docs/emulator/FEDORA_COMPATIBILITY.md, finding F-2).
//
// macOS has no separate libatomic: clang's compiler-rt provides the helpers.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=atomic");
    }
}
