# Built-in commands

Which PPL built-in commands the Native engine supports, and how closely. The
tables below list all 179 commands the Native compiler knows:
132 implemented and 47 approximate. Run `ppl commands` for the
current list from your build, or `ppl commands NAME` to look one up.

| Status | Meaning |
|---|---|
| implemented | Implemented from documented behaviour; not yet compared with a G1 |
| approximate | Implemented, with known deviations |
| unsupported | A known Prime command this emulator does not implement: running it is a runtime error, never a placeholder value |

No command is hardware-verified yet. With the [G1 Firmware engine](../guide/firmware.md)
every command is HP's own.

CAS commands go through the `CAS` command to an optional Giac helper, built
separately (see [tools/giac-helper](https://github.com/golba98/hp-prime-emulator/blob/main/tools/giac-helper/README.md)).
Without it, CAS requests report that the helper is unavailable.

## Notes on selected commands

| Command | Notes |
|---|---|
| `+`, `-`, `*`, `/` | Exact 12-digit BCD decimal arithmetic |
| `MOD`, `DIV` | Floored negative arithmetic (`-7 MOD 3 == 2`) |
| `^`, `SQRT` | Powers, roots, exponent bounds ±499 |
| `ROUND` | Half-away-from-zero rounding |
| `ABS`, `SIGN` | Real, Int, and Complex support |
| `SIN`, `COS`, `TAN` | Respects `HAngle` (Radians, Degrees, Gradians) |
| `ASIN`, `ACOS`, `ATAN` | Inverse trigonometric operations |
| `LN`, `EXP`, `LOG`, `ALOG` | Exponential and logarithmic operations |
| `TYPE` | Types: 0 real, 1 int, 2 str, 3 cplx, 4 mat, 6 list |
| `STRING` | Terminal-compatible display formatting |
| `LEFT`, `RIGHT`, `MID` | 1-based substring slicing |
| `DIM`, `INSTRING` | String length and character index search |
| `UPPER`, `LOWER` | Case transformation |
| `ASC`, `CHR` | Character code extraction |
| `MAKELIST`, `SIZE` | List generation and element count |
| `HEAD`, `TAIL`, `APPEND` | List head/tail and insertion |
| `SORT`, `REVERSE` | Pure function returning a new sorted/reversed list |
| `POS` | 1-based element search in list |
| `MAKEMAT`, `IDENMAT` | Matrix generation and identity matrices |
| `DET`, `TRN` | Exact determinant and transpose |
| `EDITMAT` | Native fixed-size grid, expression return, M0–M9 writeback, Cancel, titles/headers and read-only mode. Resize/structure menus require Firmware mode; see [evidence report](../history/NATIVE_EDITMAT_REPORT.md). |
| `RECT_P`, `RECT` | Solid rectangles and borders |
| `LINE_P`, `LINE` | Bresenham lines with clipping |
| `PIXON_P`, `PIXOFF_P` | Pixel toggling on G0–G9 |
| `GETPIX_P`, `GETPIX` | Pixel color query in integer color packing |
| `CIRCLE_P`, `FILLCIRCLE_P` | Circle rasterization with midpoint algorithm |
| `ARC_P` | Elliptical arcs |
| `TEXTOUT_P` | Bundled DejaVu Sans rendering |
| `BLIT_P` | Sub-GROB blitting with transparency masking |
| `DIMGROB_P` | Dynamic GROB sizing |
| `GROBW_P`, `GROBH_P` | GROB dimension queries |
| `INVERT_P` | Color inversion |
| `PRINT` | Terminal and emulated screen output |
| `INPUT`, `CHOOSE` | Interactive modal input with headless script feeding. INPUT honours `{{var,[types]}}`: a `[2]`-only field stores the typed text as a string without evaluating it; a rejected entry (syntax error or disallowed type) reopens the dialog with an error instead of stopping the program; Esc/ON cancels (returns 0). Typed-field behaviour follows HP staff statements on the HP Museum forum, UNVERIFIED on G1 (see `tests/fixtures/baseconv/README.md`) |
| `GETKEY`, `ISKEYDOWN` | 0–50 matrix keycode grid |
| `WAIT` | Millisecond pause or keypress wait |
| `MOUSE` | Touch coordinate tracking |

## All commands

### Maths

| Command | Arguments | Status |
|---|---|---|
| `ABS` | 1 | implemented |
| `ACOS` | 1 | implemented |
| `ACOSH` | 1 | implemented |
| `ALOG` | 1 | implemented |
| `APPROX` | 1 | approximate |
| `ARG` | 1 | implemented |
| `ASIN` | 1 | implemented |
| `ASINH` | 1 | implemented |
| `ATAN` | 1 | implemented |
| `ATANH` | 1 | implemented |
| `CEILING` | 1 | implemented |
| `COMB` | 2 | implemented |
| `CONJ` | 1 | implemented |
| `COS` | 1 | implemented |
| `COSH` | 1 | implemented |
| `COT` | 1 | implemented |
| `CSC` | 1 | implemented |
| `EXACT` | 1 | approximate |
| `EXP` | 1 | implemented |
| `EXPM1` | 1 | implemented |
| `FACTORIAL` | 1 | implemented |
| `FLOOR` | 1 | implemented |
| `FP` | 1 | implemented |
| `HMS→` | 1 | implemented |
| `IFTE` | 3 | implemented |
| `IM` | 1 | implemented |
| `IP` | 1 | implemented |
| `LN` | 1 | implemented |
| `LNP1` | 1 | implemented |
| `LOG` | 1-2 | implemented |
| `MANT` | 1 | implemented |
| `MAX` | 1 or more | implemented |
| `MEAN` | 1-2 | implemented |
| `MEDIAN` | 1-2 | implemented |
| `MIN` | 1 or more | implemented |
| `NTHROOT` | 2 | implemented |
| `PERM` | 2 | implemented |
| `PredX` | 3-7 | approximate |
| `PredY` | 3-7 | approximate |
| `RANDINT` | 0-3 | implemented |
| `RANDNORM` | 0-2 | implemented |
| `RANDOM` | 0-3 | implemented |
| `RANDSEED` | 0-1 | implemented |
| `RE` | 1 | implemented |
| `ROUND` | 1-2 | implemented |
| `SEC` | 1 | implemented |
| `SIGN` | 1 | implemented |
| `SIN` | 1 | implemented |
| `SINH` | 1 | implemented |
| `SQ` | 1 | implemented |
| `SQRT` | 1 | implemented |
| `STDDEV` | 1-2 | approximate |
| `TAN` | 1 | implemented |
| `TANH` | 1 | implemented |
| `TRUNCATE` | 1-2 | implemented |
| `XPON` | 1 | implemented |
| `→HMS` | 1 | implemented |

### Integers and bits

| Command | Arguments | Status |
|---|---|---|
| `BITAND` | 2 or more | implemented |
| `BITNOT` | 1 | implemented |
| `BITOR` | 2 or more | implemented |
| `BITSL` | 1-2 | implemented |
| `BITSR` | 1-2 | implemented |
| `BITXOR` | 2 or more | implemented |
| `B→R` | 1 | implemented |
| `GETBASE` | 1 | implemented |
| `GETBITS` | 1 | implemented |
| `R→B` | 1-2 | implemented |
| `SETBASE` | 1-2 | implemented |
| `SETBITS` | 1-2 | implemented |

### Strings

| Command | Arguments | Status |
|---|---|---|
| `ASC` | 1 | implemented |
| `CHAR` | 1 | implemented |
| `DIM` | 1 | implemented |
| `EXPR` | 1 | approximate |
| `INSTRING` | 2 | implemented |
| `LEFT` | 2 | implemented |
| `LOWER` | 1 | implemented |
| `MID` | 2-3 | implemented |
| `REPLACE` | 3 | implemented |
| `RIGHT` | 2 | implemented |
| `ROTATE` | 1-2 | implemented |
| `STRING` | 1-5 | approximate |
| `UPPER` | 1 | implemented |

### Lists

| Command | Arguments | Status |
|---|---|---|
| `APPEND` | 2 | approximate |
| `CONCAT` | 2 or more | implemented |
| `EQ` | 2 | implemented |
| `HEAD` | 1 | implemented |
| `MAKELIST` | 2-5 | implemented |
| `POS` | 2 | implemented |
| `REVERSE` | 1 | implemented |
| `SIZE` | 1 | implemented |
| `SORT` | 1-2 | implemented |
| `TAIL` | 1 | implemented |
| `ΔLIST` | 1 | implemented |
| `ΣLIST` | 1 | implemented |
| `∏LIST` | 1 | implemented |

### Matrices

| Command | Arguments | Status |
|---|---|---|
| `ADDCOL` | 3 | implemented |
| `ADDROW` | 3 | implemented |
| `COLNORM` | 1 | implemented |
| `CROSS` | 2 | implemented |
| `DELCOL` | 2 | implemented |
| `DELROW` | 2 | implemented |
| `DET` | 1 | implemented |
| `DOT` | 2 | implemented |
| `EDITMAT` | 1-3 | approximate |
| `IDENMAT` | 1 | implemented |
| `INVERSE` | 1 | implemented |
| `MAKEMAT` | 2-3 | implemented |
| `RANK` | 1 | implemented |
| `REDIM` | 2 | implemented |
| `ROWNORM` | 1 | implemented |
| `TRN` | 1 | implemented |

### Graphics

| Command | Arguments | Status |
|---|---|---|
| `ARC` | 3-7 | approximate |
| `ARC_P` | 3-7 | implemented |
| `BLIT` | 1-12 | approximate |
| `BLIT_P` | 1-12 | implemented |
| `CIRCLE` | 3-5 | approximate |
| `CIRCLE_P` | 3-5 | implemented |
| `C→PX` | 1-2 | approximate |
| `DIMGROB` | 2-4 | approximate |
| `DIMGROB_P` | 2-4 | implemented |
| `FILLCIRCLE_P` | 3-5 | approximate |
| `FILLPOLY` | 1-4 | implemented |
| `FILLPOLY_P` | 1-4 | implemented |
| `GETPIX` | 2-3 | approximate |
| `GETPIX_P` | 2-3 | implemented |
| `GROBH` | 0-1 | implemented |
| `GROBH_P` | 0-1 | implemented |
| `GROBW` | 0-1 | implemented |
| `GROBW_P` | 0-1 | implemented |
| `INVERT_P` | 0-5 | implemented |
| `LINE` | 2-6 | approximate |
| `LINE_P` | 2-6 | implemented |
| `PIXOFF` | 2-3 | approximate |
| `PIXOFF_P` | 2-3 | implemented |
| `PIXON` | 2-4 | approximate |
| `PIXON_P` | 2-4 | implemented |
| `PX→C` | 1-2 | approximate |
| `RECT` | 0-7 | approximate |
| `RECT_P` | 0-7 | implemented |
| `RGB` | 3-4 | implemented |
| `SUBGROB` | 2-6 | approximate |
| `SUBGROB_P` | 2-6 | implemented |
| `TEXTOUT` | 3-8 | approximate |
| `TEXTOUT_P` | 3-8 | approximate |
| `TRIANGLE` | 0-15 | approximate |
| `TRIANGLE_P` | 0-15 | approximate |

### Input and output

| Command | Arguments | Status |
|---|---|---|
| `CHOOSE` | 2 or more | approximate |
| `DISP` | 2 | approximate |
| `DRAWMENU` | 1-6 | approximate |
| `EDITLIST` | 1 | implemented |
| `FREEZE` | 0 | approximate |
| `GETKEY` | 0 | implemented |
| `INPUT` | 1-6 | approximate |
| `ISKEYDOWN` | 1 | implemented |
| `MOUSE` | 0-1 | approximate |
| `MSGBOX` | 1-2 | approximate |
| `PRINT` | 0-1 | implemented |
| `WAIT` | 0-1 | implemented |

### Time

| Command | Arguments | Status |
|---|---|---|
| `DATE` | 0 | implemented |
| `TICKS` | 0 | implemented |
| `TIME` | 0 | implemented |

### System and apps

| Command | Arguments | Status |
|---|---|---|
| `AFILES` | 0-1 | implemented |
| `AVERAGE` | 0 or more | approximate |
| `CHECK` | 1 | approximate |
| `Do1VStats` | 1 | approximate |
| `Do2VStats` | 1 | approximate |
| `EVAL` | 1 | approximate |
| `HVARS` | 0-2 | approximate |
| `ISCHECK` | 1 | approximate |
| `NOTES` | 0-1 | implemented |
| `PROGRAMS` | 0-1 | implemented |
| `STARTAPP` | 1 | approximate |
| `STARTVIEW` | 1-2 | approximate |
| `SUM` | 0 or more | approximate |
| `SetFreq` | 2 | approximate |
| `SetSample` | 2 | approximate |
| `TYPE` | 1 | implemented |
| `UNCHECK` | 1 | approximate |

### CAS

| Command | Arguments | Status |
|---|---|---|
| `CAS` | 1 | approximate |

## Known gaps from real programs

### hpcalc.org `Benchmark` (2026-10-22)

Curated import (single download, `https://www.hpcalc.org/prime/apps/benchmark.zip`,
sha256 28f112ab0ba6e85f47c4e2114d78320acb0df4f7352b45ed52dd38bdf5951528)
classified by `ppl test import`:

* `Benchmark.hpappdir/Benchmark.hpappprgm` → **ppl_parse_error**. The embedded
  PPL (extracted from the binary container) uses constructs the parser does not
  accept at file level: bare variable statements (`nbTests := 3;`) and the
  `VIEW "Setup", NumSetup()` app-view declaration. On real hardware these are
  valid inside an *app* program. Supporting `VIEW` declarations and app-level
  globals is a confirmed compatibility gap (the emulator has no app framework).
* All other archive members are app data (icons, results screenshots) and are
  quarantined unchanged with provenance.

#### Parser robustness (fixed after this import crashed the toolchain)

Feeding the binary container to the parser used to (a) loop forever pushing
diagnostics for an unclaimed top-level `END` token and (b) render one
whole-line diagnostic per invalid character (quadratic; 20 GB from a 13 KB
input). Both are fixed (`crates/ppl-syntax/src/parser.rs` `robustness_tests`,
`diag.rs` line windowing); the importer now also extracts `.hpappprgm`
source and refuses to parse non-source text.
