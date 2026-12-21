//! `--dump` and `--trace`: what the Native front end made of a program, and
//! what the Native VM did while running it.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use clap::{Args, ValueEnum};
use ppl_compiler::CompiledProgram;
use ppl_syntax::{Diagnostics, SourceFile, Span};
use ppl_vm::{DebugAction, Debugger, Machine, RuntimeError, SourceIdentity, Value};

/// A Native front-end stage `--dump` can print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Stage {
    /// The lexer's tokens, each with its `line:col`.
    Tokens,
    /// The parsed syntax tree.
    Ast,
    /// The bytecode with each instruction's `line:col`, plus the constant
    /// and global tables.
    Bytecode,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Tokens => "tokens",
            Stage::Ast => "ast",
            Stage::Bytecode => "bytecode",
        }
    }
}

#[derive(Args, Debug, Clone, Default)]
pub struct DumpOpts {
    /// Native only: print a front-end stage on stdout, as text or in the
    /// JSON report's `backend.dumps`: tokens, ast or bytecode (repeatable or
    /// comma-separated). Each starts with a `== STAGE ==` line; tokens and
    /// ast print even when the program does not compile.
    #[arg(long, value_enum, value_delimiter = ',', value_name = "STAGE")]
    pub dump: Vec<Stage>,
    /// Same as `--dump bytecode`. (With --json it also fills
    /// `backend.disassembly`, as before.)
    #[arg(long)]
    pub dump_bytecode: bool,
}

impl DumpOpts {
    pub fn any(&self) -> bool {
        self.dump_bytecode || !self.dump.is_empty()
    }

    /// The requested stages, in pipeline order, without repeats.
    pub fn stages(&self) -> Vec<Stage> {
        let mut stages = self.dump.clone();
        if self.dump_bytecode {
            stages.push(Stage::Bytecode);
        }
        stages.sort();
        stages.dedup();
        stages
    }
}

/// The text of `stage` for `file`. Bytecode needs the compiled `program`.
pub fn render(stage: Stage, file: &SourceFile, program: Option<&CompiledProgram>) -> String {
    match stage {
        Stage::Tokens => {
            let mut diagnostics = Diagnostics::default();
            let mut out = String::new();
            for token in ppl_syntax::lexer::lex(&file.text, &mut diagnostics) {
                let lc = file.line_col(token.span.start);
                let at = format!("{}:{}", lc.line, lc.col);
                out.push_str(&format!("{at:>9}  {:?}", token.tok));
                if let Some(spelling) = &token.soft {
                    out.push_str(&format!("  (written `{spelling}`)"));
                }
                out.push('\n');
            }
            out
        }
        Stage::Ast => {
            let (ast, _) = ppl_syntax::parse(&file.text);
            format!("{ast:#?}\n")
        }
        Stage::Bytecode => match program {
            Some(program) => program.disassemble_annotated(file),
            None => "(no bytecode: the program did not compile)\n".to_owned(),
        },
    }
}

/// Prints the requested stages that are ready: tokens and ast when
/// `program` is `None` (before compiling, so they print even when the
/// program has errors), bytecode when it is `Some`.
pub fn print(stages: &[Stage], file: &SourceFile, program: Option<&CompiledProgram>) {
    let mut out = std::io::stdout().lock();
    for &stage in stages {
        if (stage == Stage::Bytecode) != program.is_some() {
            continue;
        }
        let _ = writeln!(out, "== {} ==", stage.name());
        let _ = out.write_all(render(stage, file, program).as_bytes());
    }
    let _ = out.flush();
}

/// Every requested stage as JSON text fields, for a report's
/// `backend.dumps`. Compiles `file` again on its own for the bytecode.
pub fn json(stages: &[Stage], file: &SourceFile) -> serde_json::Value {
    let program = stages
        .contains(&Stage::Bytecode)
        .then(|| ppl_compiler::compile_source(file, &ppl_compiler::CompileOptions::default()).0);
    let program = program.flatten();
    serde_json::Value::Object(
        stages
            .iter()
            .map(|&stage| {
                (
                    stage.name().to_owned(),
                    serde_json::Value::String(render(stage, file, program.as_ref())),
                )
            })
            .collect(),
    )
}

/// Events `--trace` can record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum TraceEvent {
    /// Each statement before it runs.
    Statements,
    /// User function calls and their returns.
    Calls,
    /// Built-in commands with their arguments.
    Builtins,
    /// All of the above, and the error that stops the run.
    All,
}

#[derive(Args, Debug, Clone, Default)]
pub struct TraceOpts {
    /// Native only: log execution on stderr, one line per event with the
    /// step count, call depth, function and `line:col`. Choose events with
    /// `--trace=statements,calls,builtins`; plain `--trace` records all of
    /// them. An uncaught error is always recorded.
    #[arg(
        long,
        value_enum,
        value_name = "EVENTS",
        value_delimiter = ',',
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "all"
    )]
    pub trace: Option<Vec<TraceEvent>>,
    /// Write the trace to FILE instead of stderr.
    #[arg(long, value_name = "FILE", requires = "trace")]
    pub trace_file: Option<PathBuf>,
    /// Stop writing the trace after N lines (0: no limit). The program
    /// keeps running.
    #[arg(
        long,
        value_name = "N",
        default_value_t = 1_000_000,
        requires = "trace"
    )]
    pub trace_limit: u64,
}

impl TraceOpts {
    pub fn enabled(&self) -> bool {
        self.trace.is_some()
    }

    /// The tracer to attach, if `--trace` was given. `modules` names the
    /// sources of a linked run, so frames in them show their own lines.
    pub fn tracer(
        &self,
        root: &SourceFile,
        modules: BTreeMap<String, SourceFile>,
    ) -> Result<Option<Tracer>, String> {
        let Some(events) = &self.trace else {
            return Ok(None);
        };
        let has = |event| events.contains(&TraceEvent::All) || events.contains(&event);
        let out: Box<dyn Write> = match &self.trace_file {
            Some(path) => Box::new(std::io::BufWriter::new(
                std::fs::File::create(path)
                    .map_err(|e| format!("cannot write the trace to {}: {e}", path.display()))?,
            )),
            None => Box::new(std::io::stderr()),
        };
        Ok(Some(Tracer {
            out,
            statements: has(TraceEvent::Statements),
            calls: has(TraceEvent::Calls),
            builtins: has(TraceEvent::Builtins),
            root: root.clone(),
            modules,
            written: 0,
            limit: self.trace_limit,
        }))
    }
}

/// A [`Debugger`] that writes one line per event:
/// `STEP DEPTH  FUNCTION LINE:COL  EVENT`, indented by call depth.
pub struct Tracer {
    out: Box<dyn Write>,
    statements: bool,
    calls: bool,
    builtins: bool,
    root: SourceFile,
    modules: BTreeMap<String, SourceFile>,
    written: u64,
    limit: u64,
}

/// At most `max` characters of `text`, marking a cut with `…`.
fn clip(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

impl Tracer {
    fn position(&self, module: Option<&SourceIdentity>, span: Span) -> String {
        let expression;
        let file = match module {
            // EXPR text: its identity's revision is the text itself.
            Some(id) if id.name == "<expr>" => {
                expression = SourceFile::new("<expr>", id.revision.clone());
                &expression
            }
            Some(id) => self.modules.get(&id.name).unwrap_or(&self.root),
            None => &self.root,
        };
        let lc = file.line_col(span.start);
        if file.name == self.root.name {
            format!("{}:{}", lc.line, lc.col)
        } else {
            format!("{}:{}:{}", file.name, lc.line, lc.col)
        }
    }

    fn value(machine: &Machine, value: &Value) -> String {
        clip(value.display(machine.settings.format()), 80)
    }

    fn line(&mut self, machine: &Machine, depth: usize, function: &str, at: &str, event: &str) {
        if self.limit != 0 && self.written >= self.limit {
            return;
        }
        self.written += 1;
        let indent = "  ".repeat(depth.saturating_sub(1).min(40));
        let mut line = format!(
            "{:>9} {depth:>3}  {indent}{function} {at}  {event}\n",
            machine.steps()
        );
        if self.limit != 0 && self.written == self.limit {
            line.push_str(&format!(
                "(trace stopped after {} lines; --trace-limit changes this)\n",
                self.limit
            ));
        }
        let _ = self.out.write_all(line.as_bytes());
    }

    fn here(&self, machine: &Machine) -> (String, String) {
        match machine.current_frame() {
            Some(frame) => {
                let at = self.position(frame.module.as_ref(), frame.span);
                (frame.function, at)
            }
            None => ("?".into(), "?".into()),
        }
    }
}

impl Debugger for Tracer {
    fn on_statement(
        &mut self,
        machine: &Machine,
        function: &str,
        span: Span,
        depth: usize,
    ) -> DebugAction {
        if self.statements {
            let at = self.position(machine.current_source(), span);
            self.line(machine, depth, function, &at, "statement");
        }
        DebugAction::Continue
    }

    fn on_call(&mut self, machine: &Machine, function: &str, depth: usize) {
        if self.calls {
            let (_, at) = self.here(machine);
            self.line(machine, depth, function, &at, "call");
        }
    }

    fn on_return(&mut self, machine: &Machine, function: &str, depth: usize, value: &Value) {
        if self.calls {
            let (_, at) = self.here(machine);
            let event = format!("return {}", Self::value(machine, value));
            self.line(machine, depth, function, &at, &event);
        }
    }

    fn on_builtin(&mut self, machine: &Machine, name: &str, args: &[Value]) {
        if self.builtins {
            let (function, at) = self.here(machine);
            let args: Vec<String> = args.iter().map(|a| Self::value(machine, a)).collect();
            let event = clip(format!("builtin {name}({})", args.join(", ")), 200);
            let depth = machine.call_depth();
            self.line(machine, depth, &function, &at, &event);
        }
    }

    fn on_error(&mut self, machine: &Machine, error: &RuntimeError) {
        let (function, at) = self.here(machine);
        let mut event = format!("error {error}");
        if let Some(origin) = error.rust_origin() {
            event.push_str(&format!(" (raised at {origin})"));
        }
        let depth = machine.call_depth();
        self.line(machine, depth, &function, &at, &event);
        let _ = self.out.flush();
    }
}

impl Drop for Tracer {
    fn drop(&mut self) {
        let _ = self.out.flush();
    }
}
