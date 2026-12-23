//! Bytecode for the PPL stack machine.

use ppl_math::{Complex, HpInt, Real};
use ppl_syntax::Span;
use ppl_syntax::ast::BinOp;
use std::num::NonZeroU32;

use crate::builtins::Builtin;

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Symbolic(String),
    Real(Real),
    /// Retain the original digits until the execution model is selected.
    Number {
        source: String,
        legacy: Real,
    },
    Pi,
    Int(HpInt),
    Complex(Complex),
    Str(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppendCallbackContext {
    Collection { preceding: u16 },
    Base,
    AfterBaseCallback,
    ScalarBase { diagnose_quotient: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Const(u32),
    Zero,
    LoadLocal(u16),
    StoreLocal(u16),
    LoadGlobal(u32),
    StoreGlobal(u32),
    /// Replace the retained RHS with Geometry's canonical stored setting;
    /// other apps and declared variables retain their normal assignment value.
    GeometryAssignmentResult(u32),
    /// Explicit CAS namespace access; the name indexes `CompiledProgram.names`.
    CasVariable {
        name: u32,
        store: bool,
    },
    /// App-owned variable access; the qualified name indexes `names`. Stack:
    /// indices, optional assigned value -> actual returned value.
    AppVariable {
        name: u32,
        argc: u8,
        store: bool,
    },
    Pop,
    Dup,
    /// Duplicate an existing stack value beneath `depth` newer values.
    DupFrom(u8),
    Bin(BinOp),
    /// Arithmetic while materializing the expressions in encoded stddev cells.
    StddevCellBin {
        op: BinOp,
        literal_zero_quotient: bool,
    },
    Neg,
    StddevCellNeg,
    Not,
    Sqrt,
    Sexagesimal,
    Factorial,
    Square,
    Cube,
    Jump(u32),
    /// Pops a condition; jumps when it is false (zero).
    JumpIfFalse(u32),
    /// Typed lazy AND/OR. Keep the left operand for the eventual binary
    /// operation, or preserve its word metadata when it decides the result.
    LogicJump {
        or: bool,
        target: u32,
    },
    /// Calls user function `func` with `argc` arguments on the stack.
    Call {
        func: u32,
        argc: u8,
    },
    /// A genuine installed external export, resolved by the Native linker.
    CallExternal {
        name: u32,
        argc: u8,
    },
    /// Relocated external call in a linked execution image.
    CallLinked {
        func: u32,
        argc: u8,
    },
    /// A CAS argument retains quoted syntax independently of Native execution.
    /// Statement syntax produces the firmware's error *value*, not an IFERR
    /// exception or a Native side effect. The argument remains on the stack.
    CasCall {
        assignment: bool,
        source: bool,
    },
    /// Stack: native operands, source template, private marker -> quoted algebra.
    CasCompose {
        argc: u8,
    },
    Builtin {
        id: Builtin,
        argc: u8,
    },
    /// Direct lowercase append with two evaluated operands and payload provenance.
    AppendCollection {
        literal_payload: bool,
        callback_payload: bool,
        encoded_base: bool,
    },
    /// Completes an APPEND whose recorded diagnostic retains both source operands.
    AppendCallbackDiagnostic {
        base_callback: bool,
        diagnose_quotient: bool,
    },
    /// Direct lowercase APPEND with an unquoted quotient as the payload.
    /// Stack: base, numerator, denominator → appended collection.
    AppendQuotient {
        literal_operands: bool,
        leading_dot_numerator: bool,
        callback_operands: [bool; 2],
        encoded_base: bool,
    },
    /// Evaluate a nested APPEND quotient or append infinity and skip the remaining operations.
    /// Stack: base, numerator, denominator → base, quotient or appended collection.
    AppendNestedQuotient(u32),
    /// Evaluate a complete quotient argument of an immediate APPEND callback.
    /// Callback operands each carry a fault status after the value.
    /// Stack: base, preceding operands, numerator, denominator → base, preceding operands, value.
    AppendCallbackArgumentQuotient {
        preceding: u16,
        literal_operands: bool,
        diagnose_scalar: bool,
        nested_callbacks: bool,
    },
    /// Adds a literal to a callback result while retaining its fault status.
    /// Stack: value, status, literal → value, status.
    AppendCallbackAdd,
    /// Adds a literal to a callback argument after evaluating its quotient.
    /// A string quotient diagnostic is carried into the callback as-is.
    AppendCallbackQuotientAdd,
    /// Direct lowercase stddev can produce exact series or weighted matrix results.
    StddevExact {
        argc: u8,
        encoded_vector: bool,
        evaluated_matrices: bool,
        row_mismatch_diagnostic: bool,
        list_sources: Option<NonZeroU32>,
    },
    /// Materialized numeric matrix operands with source-encoded complex pairs.
    StddevEncodedComplexMatrix,
    /// Two lists of evaluated cells, callback status and diagnostic source.
    StddevInlineCollection {
        shapes: NonZeroU32,
        encoded_weights: bool,
    },
    /// Two evaluated operands and a diagnostic string for mixed matrix source forms.
    StddevMatrixDiagnostic,
    /// Evaluated ordinary operand, encoded vector source, and ordinary source.
    StddevMixedVectorDiagnostic {
        encoded_first: bool,
        evaluated_list: bool,
    },
    /// Like `Builtin`, but pushes `refs` updated values for variable
    /// arguments after the result; the compiler stores them back.
    BuiltinRef {
        id: Builtin,
        argc: u8,
        refs: u8,
    },
    /// Unsupported command called by name (CAS functions, app commands…).
    Unsupported {
        name: u32,
        argc: u8,
    },
    Return,
    MakeList(u32),
    MakeVector(u32),
    MakeMatrix {
        rows: u32,
        cols: u32,
    },
    MakeComplex,
    StddevCellPair,
    /// Stack: base, i1..in → element.
    Index(u8),
    /// Stack: i1..in, value → stores into the local's element, then pushes
    /// the whole changed list or matrix: the value of the assignment.
    StoreIndexLocal {
        slot: u16,
        n: u8,
    },
    /// Stack: value → writes at index zero, then pushes the whole list.
    StoreIndexZeroLocal(u16),
    StoreIndexGlobal {
        slot: u32,
        n: u8,
    },
    /// Stack: name, value → writes a calculator note (empty value deletes
    /// it); pushes the value back.
    StoreNote,
    StoreHomeVariable,
    StoreHomeParameters,
    StoreAppFile,
    /// Stack: name, value → writes a calculator program (empty value
    /// deletes it); pushes the value back.
    StoreProgram,
    /// Registers an IFERR handler at the given address.
    TryBegin(u32),
    /// Registers a handler for argument failures in source-encoded stddev cells.
    TryStddevCell(u32),
    /// Protects only the callback invocation. On a fault, jumps with the
    /// placeholder operand and fault status already on the stack.
    TryAppendCallback {
        handler: u32,
        argc: u8,
        context: AppendCallbackContext,
    },
    TryEnd,
    /// Pops the counter and limit and jumps when the counter passes the limit.
    ForExit {
        down: bool,
        target: u32,
    },
    /// Stack: value → appends to the list held in a local (MAKELIST).
    AppendLocal(u16),
    Kill,
    /// Marks a statement boundary for the debugger (statement start).
    Stmt,
}

/// Source information used by the specialized STDDEV instructions.
#[derive(Clone, Debug)]
pub enum StddevMetadata {
    /// An identifier name, or no name for a literal list.
    ListSources([Option<String>; 2]),
    /// Kind, row count and column count for the observations and weights.
    InlineShapes([[u32; 3]; 2]),
}

#[cfg(test)]
#[test]
fn stddev_metadata_keeps_the_instruction_stream_compact() {
    assert!(std::mem::size_of::<Op>() <= 12);
}

/// One compiled function.
#[derive(Clone, Debug)]
pub struct Chunk {
    pub name: String,
    pub params: u8,
    pub locals: u16,
    pub local_names: Vec<String>,
    /// Lexical visibility of each local slot, in instruction positions.
    pub local_scopes: Vec<std::ops::Range<u32>>,
    pub code: Vec<Op>,
    pub stddev_metadata: Vec<StddevMetadata>,
    /// Source span for each instruction (same length as `code`).
    pub spans: Vec<Span>,
    pub exported: bool,
    pub span: Span,
}

impl Chunk {
    pub(crate) fn add_stddev_metadata(&mut self, metadata: StddevMetadata) -> NonZeroU32 {
        self.stddev_metadata.push(metadata);
        NonZeroU32::new(self.stddev_metadata.len() as u32).expect("STDDEV metadata index")
    }

    pub fn stddev_metadata(&self, index: NonZeroU32) -> &StddevMetadata {
        &self.stddev_metadata[index.get() as usize - 1]
    }

    pub fn local_visible(&self, slot: usize, instruction: usize) -> bool {
        self.local_scopes
            .get(slot)
            .is_some_and(|scope| scope.contains(&(instruction as u32)))
    }
    pub fn emit(&mut self, op: Op, span: Span) -> usize {
        self.code.push(op);
        self.spans.push(span);
        self.code.len() - 1
    }

    pub fn here(&self) -> u32 {
        self.code.len() as u32
    }

    pub fn patch_jump(&mut self, at: usize, target: u32) {
        match &mut self.code[at] {
            Op::Jump(t)
            | Op::JumpIfFalse(t)
            | Op::AppendNestedQuotient(t)
            | Op::TryBegin(t)
            | Op::TryStddevCell(t)
            | Op::TryAppendCallback { handler: t, .. }
            | Op::LogicJump { target: t, .. }
            | Op::ForExit { target: t, .. } => *t = target,
            other => panic!("patching non-jump {other:?}"),
        }
    }
}

/// How a global slot is initialised before the program runs.
#[derive(Clone, Debug, PartialEq)]
pub enum GlobalInit {
    Zero,
    Real(Real),
    EmptyList,
    ZeroMatrix,
    ComplexZero,
    Grob(u8),
    Setting(Setting),
}

/// Calculator settings exposed as variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    HAngle,
    HFormat,
    HSeparator,
    HDigits,
    HComplex,
    AAngle,
    AFormat,
    ADigits,
    AComplex,
    NumStart,
    NumStep,
    NumZoom,
    NumType,
    NumIndep,
    Base,
    Bits,
    Signed,
}

#[derive(Clone, Debug)]
pub struct GlobalSlot {
    pub name: String,
    pub init: GlobalInit,
    /// Declared by the program (file-level LOCAL/EXPORT).
    pub program_var: bool,
    /// File-level EXPORT, visible to independently compiled modules.
    pub exported: bool,
    /// Unresolved reference to an installed exported variable; linker-owned.
    pub external: bool,
    pub read_only: bool,
}

#[derive(Clone, Debug)]
pub struct CompiledProgram {
    pub functions: Vec<Chunk>,
    pub consts: Vec<Const>,
    pub globals: Vec<GlobalSlot>,
    /// Names used by `Op::Unsupported`.
    pub names: Vec<String>,
    /// Chunk that initialises file-level variables.
    pub init: Chunk,
}

impl CompiledProgram {
    pub fn function_index(&self, name: &str) -> Option<usize> {
        self.functions.iter().position(|f| f.name == name)
    }

    pub fn exported(&self) -> impl Iterator<Item = (usize, &Chunk)> {
        self.functions
            .iter()
            .enumerate()
            .filter(|(_, f)| f.exported)
    }

    /// The function a run starts in: `entry` when given, else the only (or
    /// first) exported function, else the program's only function. Shared
    /// by `ppl run` and the IDE so both pick the same entry point.
    pub fn pick_entry(&self, entry: Option<&str>) -> Result<String, String> {
        self.pick_entry_with_stem(entry, None)
    }

    /// Like [`pick_entry`], but if `entry` is not given and an exported function
    /// matches `preferred_stem` (e.g. the file or program name), it is preferred
    /// over the first exported function in file order.
    pub fn pick_entry_with_stem(
        &self,
        entry: Option<&str>,
        preferred_stem: Option<&str>,
    ) -> Result<String, String> {
        if let Some(e) = entry {
            return self
                .function_index(e)
                .map(|_| e.to_string())
                .ok_or_else(|| format!("no function named `{e}` in this program"));
        }
        if let Some(stem) = preferred_stem {
            if let Some((_, f)) = self
                .exported()
                .find(|(_, f)| f.name.eq_ignore_ascii_case(stem))
            {
                return Ok(f.name.clone());
            }
        }
        if let Some((_, first)) = self.exported().next() {
            return Ok(first.name.clone());
        }
        match self.functions.as_slice() {
            [only] => Ok(only.name.clone()),
            _ => Err("the program has no EXPORT function to run (use --entry NAME)".into()),
        }
    }

    /// Disassembly for the JSON report's `backend.disassembly`. Tests pin
    /// this text: [`Self::disassemble_annotated`] is the readable listing.
    pub fn disassemble(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for c in std::iter::once(&self.init).chain(self.functions.iter()) {
            let _ = writeln!(
                out,
                "fn {} (params {}, locals {}):",
                c.name, c.params, c.locals
            );
            for (i, op) in c.code.iter().enumerate() {
                let detail = self.op_detail(c, op, false);
                let _ = writeln!(out, "  {i:4}  {op:?}{detail}");
            }
        }
        out
    }

    /// The listing for `ppl check --dump bytecode`: the constant and global
    /// tables, then each function with every instruction's `line:col` in
    /// `source` and the names its operands refer to.
    pub fn disassemble_annotated(&self, source: &ppl_syntax::SourceFile) -> String {
        use std::fmt::Write;
        let at = |span: Span| {
            let lc = source.line_col(span.start);
            format!("{}:{}", lc.line, lc.col)
        };
        let mut out = String::new();
        let _ = writeln!(out, "constants ({}):", self.consts.len());
        for (i, k) in self.consts.iter().enumerate() {
            let _ = writeln!(out, "  k{i:<5} {}", const_text(k));
        }
        let _ = writeln!(out, "globals ({}):", self.globals.len());
        for (i, g) in self.globals.iter().enumerate() {
            let flags: Vec<&str> = [
                (g.program_var, "program"),
                (g.exported, "exported"),
                (g.external, "external"),
                (g.read_only, "read-only"),
            ]
            .into_iter()
            .filter_map(|(set, name)| set.then_some(name))
            .collect();
            let flags = if flags.is_empty() {
                "calculator".to_owned()
            } else {
                flags.join(", ")
            };
            let _ = writeln!(out, "  g{i:<5} {}  ({flags}; init {:?})", g.name, g.init);
        }
        for c in std::iter::once(&self.init).chain(self.functions.iter()) {
            let _ = writeln!(
                out,
                "\nfn {} (params {}, locals {}{}) at {}:",
                c.name,
                c.params,
                c.locals,
                if c.exported { ", exported" } else { "" },
                at(c.span),
            );
            for (i, op) in c.code.iter().enumerate() {
                let position = c.spans.get(i).map_or_else(|| "?".to_owned(), |s| at(*s));
                let detail = match op {
                    Op::Const(k) => format!("    ; {}", const_text(&self.consts[*k as usize])),
                    _ => self.op_detail(c, op, true),
                };
                let _ = writeln!(out, "  {position:>9}  {i:4}  {op:?}{detail}");
            }
        }
        out
    }

    /// The `    ; …` note after an instruction. `all` adds the names that
    /// [`Self::disassemble`] has never shown, so its pinned text is kept.
    fn op_detail(&self, c: &Chunk, op: &Op, all: bool) -> String {
        let name = |index: u32| {
            self.names
                .get(index as usize)
                .map_or("?", String::as_str)
                .to_owned()
        };
        let function = |index: u32| {
            self.functions
                .get(index as usize)
                .map_or("?", |f| f.name.as_str())
                .to_owned()
        };
        let note = match op {
            Op::Const(k) => format!("{:?}", self.consts[*k as usize]),
            Op::LoadGlobal(g) | Op::StoreGlobal(g) | Op::GeometryAssignmentResult(g) => {
                self.globals[*g as usize].name.clone()
            }
            Op::LoadLocal(l) | Op::StoreLocal(l) => c
                .local_names
                .get(*l as usize)
                .map(String::as_str)
                .unwrap_or("?")
                .to_owned(),
            Op::Call { func, .. } => self.functions[*func as usize].name.clone(),
            Op::CallLinked { func, .. } if all => function(*func),
            Op::CallExternal { name: n, .. } | Op::Unsupported { name: n, .. } if all => name(*n),
            _ => return String::new(),
        };
        format!("    ; {note}")
    }
}

/// A constant as the annotated listing shows it: its kind and value.
fn const_text(k: &Const) -> String {
    match k {
        Const::Symbolic(text) => format!("symbolic {text}"),
        Const::Real(value) => format!("real {value}"),
        Const::Number { source, .. } => format!("number {source}"),
        Const::Pi => "π".to_owned(),
        Const::Int(value) => format!("integer {value}"),
        Const::Complex(value) => format!("complex {value:?}"),
        Const::Str(text) => format!("string {text:?}"),
    }
}
