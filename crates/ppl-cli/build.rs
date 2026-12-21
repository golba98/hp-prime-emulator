// Build identity for `ppl --version`, JSON reports and `ppl doctor`. `ppl` is
// a leaf binary, so following uncommitted edits (a rebuild of this package
// when the index or `crates/` changes) is cheap and keeps "-dirty" honest.
fn main() {
    ppl_diag::buildscript::emit(ppl_diag::buildscript::Dirty::Track);
}
