//! Programs for `ppl diag-parity fuzz`: which PPL sources to check on the
//! native analyzer and on the original firmware compiler.
//!
//! Everything here is a pure function of the seed, the program's index and
//! the pool of existing programs, so a finding is reproduced from
//! `seed:index`. Nothing here decides whether a program is valid: that is
//! what the firmware is asked.

use std::fmt::Write;

/// SplitMix64: small, seedable, and the same on every platform.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64, stream: u64) -> Rng {
        let mut rng = Rng(seed ^ stream.wrapping_mul(0xD6E8_FEB8_6659_FD93));
        rng.next_u64();
        rng
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number below `n`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    pub fn pick<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[self.below(from.len())]
    }
}

/// Where a program came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Family {
    /// An existing program, unchanged.
    Real,
    /// One built-in with one argument count.
    Builtin,
    /// Written from the grammar in this module.
    Grammar,
    /// An existing or generated program with a few tokens changed.
    Mutation,
}

/// One program to check.
#[derive(Clone, Debug)]
pub struct Sample {
    pub family: Family,
    /// What it is, for the report: a file, `NAME/3`, or the mutated base.
    pub label: String,
    pub source: String,
}

/// The programs of one run: the existing ones and the built-ins first, each
/// once, then grammar and mutations up to `count`.
pub struct Plan {
    pub seed: u64,
    pub count: usize,
    /// Existing programs: `(label, source)`.
    pub pool: Vec<(String, String)>,
    /// Built-in names to call with every argument count.
    pub names: Vec<String>,
}

/// Argument counts tried for each built-in: 0 to 7.
const ARGUMENT_COUNTS: usize = 8;
/// Mutation bases larger than this would spend the run on one program.
const MAX_BASE: usize = 6000;

impl Plan {
    /// How many programs the run has: never fewer than the fixed part.
    pub fn len(&self) -> usize {
        self.count.max(self.fixed())
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn fixed(&self) -> usize {
        self.pool.len() + self.names.len() * ARGUMENT_COUNTS
    }
    pub fn sample(&self, index: usize) -> Sample {
        if let Some((label, source)) = self.pool.get(index) {
            return Sample {
                family: Family::Real,
                label: label.clone(),
                source: source.clone(),
            };
        }
        let mut rng = Rng::new(self.seed, index as u64);
        let call = index - self.pool.len();
        if let Some(name) = self.names.get(call / ARGUMENT_COUNTS) {
            let arguments = call % ARGUMENT_COUNTS;
            return Sample {
                family: Family::Builtin,
                label: format!("{name}/{arguments}"),
                source: builtin_call(name, arguments, &mut rng),
            };
        }
        if rng.chance(45) {
            return Sample {
                family: Family::Grammar,
                label: "grammar".into(),
                source: Writer::program(rng),
            };
        }
        let bases: Vec<&(String, String)> = self
            .pool
            .iter()
            .filter(|(_, source)| source.len() <= MAX_BASE)
            .collect();
        let (label, base) = if bases.is_empty() || rng.chance(50) {
            let inner = Rng::new(self.seed, !(index as u64));
            ("grammar".to_string(), Writer::program(inner))
        } else {
            bases[rng.below(bases.len())].clone()
        };
        Sample {
            family: Family::Mutation,
            label: format!("mutation of {label}"),
            source: mutate(&base, &mut rng),
        }
    }
}

/// A program that calls `name` with `count` arguments, as a statement or as
/// a value.
fn builtin_call(name: &str, count: usize, rng: &mut Rng) -> String {
    const ARGUMENTS: [&str; 10] = [
        "1", "2", "A", "x", "\"s\"", "{1,2}", "[1,2]", "L1", "G1", "#Ah",
    ];
    let arguments: Vec<&str> = (0..count)
        .map(|_| {
            // Mostly plain numbers: other types make the call harder to
            // read, and the compiler rarely looks at them.
            if rng.chance(60) {
                "1"
            } else {
                rng.pick(&ARGUMENTS)
            }
        })
        .collect();
    let arguments = arguments.join(",");
    let call = if count == 0 && rng.chance(50) {
        name.to_string()
    } else {
        format!("{name}({arguments})")
    };
    let body = match rng.below(3) {
        0 => format!(" {call};"),
        1 => format!(" x:={call};"),
        _ => format!(" RETURN {call};"),
    };
    format!("EXPORT FZ()\nBEGIN\n LOCAL x:=0;\n{body}\nEND;\n")
}

/// Splits source into the pieces mutations work on: words, numbers, strings,
/// comments, runs of blanks, and single symbols.
pub fn tokens(source: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let end = if first == '"' {
            rest[1..].find('"').map_or(rest.len(), |i| i + 2)
        } else if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if word(first) {
            rest.find(|c| !word(c)).unwrap_or(rest.len())
        } else if first.is_whitespace() {
            rest.find(|c: char| !c.is_whitespace())
                .unwrap_or(rest.len())
        } else if [":=", "<=", ">=", "<>", "=="]
            .iter()
            .any(|two| rest.starts_with(two))
        {
            2
        } else {
            first.len_utf8()
        };
        let (token, after) = rest.split_at(end);
        out.push(token);
        rest = after;
    }
    out
}

/// Tokens a mutation may insert or substitute.
const INSERTS: &[&str] = &[
    ";",
    ";",
    ",",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ":=",
    "=",
    "==",
    "≠",
    "<>",
    "≤",
    ">=",
    "<",
    "+",
    "-",
    "−",
    "*",
    "/",
    "^",
    "²",
    "√",
    "!",
    "|",
    "▶",
    "\"",
    "#",
    "'",
    ".",
    ":",
    "_",
    "@",
    "&",
    "%",
    "$",
    "?",
    "\\",
    "~",
    "BEGIN",
    "END",
    "IF",
    "THEN",
    "ELSE",
    "CASE",
    "DEFAULT",
    "FOR",
    "FROM",
    "TO",
    "DOWNTO",
    "STEP",
    "DO",
    "WHILE",
    "REPEAT",
    "UNTIL",
    "RETURN",
    "BREAK",
    "CONTINUE",
    "KILL",
    "LOCAL",
    "EXPORT",
    "IFERR",
    "AND",
    "OR",
    "XOR",
    "NOT",
    "MOD",
    "DIV",
    "KEY",
    "VIEW",
    "CONST",
    "0",
    "1",
    "1E5",
    "1.2.3",
    "1E",
    ".5",
    "5.",
    "#FFh",
    "#12",
    "#1b",
    "#9o",
    "2x",
    "3A",
    "i",
    "e",
    "π",
    "∞",
    "A",
    "x",
    "θ",
    "L1",
    "M1",
    "G0",
    "Ans",
    "SIN",
    "sin",
    "PRINT",
    "\"a\"",
    "\"\"",
    "{}",
    "[]",
    "()",
    "{1,2}",
    "[[1,2],[3,4]]",
    "// c\n",
    "\n",
    "END;",
    "END;\nEND;",
];

/// One to four random edits.
pub fn mutate(source: &str, rng: &mut Rng) -> String {
    let mut parts: Vec<String> = tokens(source).into_iter().map(str::to_owned).collect();
    for _ in 0..1 + rng.below(4) {
        let visible: Vec<usize> = (0..parts.len())
            .filter(|&i| !parts[i].trim().is_empty())
            .collect();
        if visible.is_empty() {
            break;
        }
        let at = visible[rng.below(visible.len())];
        let other = visible[rng.below(visible.len())];
        match rng.below(9) {
            0 | 1 => {
                parts.remove(at);
            }
            2 => {
                let token = parts[at].clone();
                parts.insert(at, token);
            }
            3 => parts.swap(at, other),
            4 | 5 => parts.insert(at, format!(" {} ", rng.pick(INSERTS))),
            6 => parts[at] = rng.pick(INSERTS).to_string(),
            7 => parts[at] = parts[other].clone(),
            _ => {
                // Cut within a token, or its case.
                let token = &parts[at];
                parts[at] = if token.chars().count() > 1 && rng.chance(60) {
                    let keep = 1 + rng.below(token.chars().count() - 1);
                    token.chars().take(keep).collect()
                } else if token.chars().any(char::is_lowercase) {
                    token.to_uppercase()
                } else {
                    token.to_lowercase()
                };
            }
        }
    }
    // The importers refuse these before any compiler sees them.
    parts.concat().replace(['\0', '\r'], "")
}

/// Writes one program from a small grammar of PPL.
///
/// The compilers report only their first error, so one rejected form hides
/// whatever follows it. Half of the programs therefore use ordinary forms
/// only; the others mix in unusual ones, at a low rate.
struct Writer {
    rng: Rng,
    /// Percentage of choices that take an unusual form.
    unusual: usize,
    out: String,
    /// Expression and statement nesting still allowed.
    depth: usize,
    names: Vec<&'static str>,
    functions: Vec<(String, usize)>,
    loops: usize,
}

const NAMES: &[&str] = &[
    "x", "y", "n", "k", "tmp", "res", "a1", "b_2", "θ", "val", "Total", "xX",
];

impl Writer {
    fn program(mut rng: Rng) -> String {
        let unusual = [0, 0, 0, 0, 0, 2, 2, 4, 8, 20][rng.below(10)];
        let mut w = Writer {
            rng,
            unusual,
            out: String::new(),
            depth: 4,
            names: Vec::new(),
            functions: Vec::new(),
            loops: 0,
        };
        w.file_level();
        let functions = 1 + w.rng.below(3);
        for number in 0..functions {
            w.function(number);
        }
        w.out
    }

    fn odd(&mut self) -> bool {
        self.unusual > 0 && self.rng.chance(self.unusual)
    }

    /// An ordinary choice, or now and then an unusual one.
    fn either(&mut self, ordinary: &[&'static str], unusual: &[&'static str]) -> &'static str {
        let from = if self.odd() { unusual } else { ordinary };
        from[self.rng.below(from.len())]
    }

    fn file_level(&mut self) {
        if self.rng.chance(15) {
            self.out.push_str("// generated\n");
        }
        for name in ["gA", "gB"] {
            if !self.rng.chance(20) {
                continue;
            }
            let value = self.constant();
            let form = if self.odd() {
                3 + self.rng.below(2)
            } else {
                self.rng.below(3)
            };
            let line = match form {
                0 => format!("LOCAL {name}:={value};\n"),
                1 => format!("EXPORT {name}:={value};\n"),
                2 => format!("LOCAL {name};\n"),
                3 => format!("{name};\n"),
                _ => format!("{name}:={value};\n"),
            };
            self.out.push_str(&line);
            self.names.push(name);
        }
        if self.odd() {
            self.out.push_str("F9();\n");
        }
    }

    fn function(&mut self, number: usize) {
        let kept = self.names.len();
        let parameters = self.rng.below(4);
        let names: Vec<&str> = (0..parameters).map(|i| NAMES[(i * 5 + 1) % 12]).collect();
        self.names.extend(&names);
        let name = format!("F{number}");
        let exported = number == 0 || self.rng.chance(40);
        if self.odd() {
            self.out.push_str("KEY K_Sin()\nBEGIN\n RETURN 1;\nEND;\n");
        }
        if self.odd() {
            let _ = writeln!(self.out, "VIEW \"Show\",V{number}()\nBEGIN\nEND;");
        }
        let prefix = if exported { "EXPORT " } else { "" };
        let _ = writeln!(self.out, "{prefix}{name}({})\nBEGIN", names.join(","));
        self.functions.push((name, parameters));
        for _ in 0..self.rng.below(3) {
            self.local();
        }
        for _ in 0..1 + self.rng.below(5) {
            self.statement(1);
        }
        self.out.push_str("END;\n");
        self.names.truncate(kept);
    }

    fn local(&mut self) {
        let name = self.rng.pick(NAMES);
        if self.names.contains(&name) && !self.odd() {
            return;
        }
        let value = self.expression();
        let line = if self.odd() {
            format!(" LOCAL {name}={value};\n")
        } else {
            match self.rng.below(4) {
                0 => format!(" LOCAL {name};\n"),
                1 => format!(" LOCAL {name}, m2:={value};\n"),
                _ => format!(" LOCAL {name}:={value};\n"),
            }
        };
        self.out.push_str(&line);
        self.names.push(name);
    }

    fn line(&mut self, level: usize, text: &str) {
        self.out.push_str(&" ".repeat(level));
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn body(&mut self, level: usize) {
        self.depth -= 1;
        for _ in 0..self.rng.below(3) {
            self.statement(level + 1);
        }
        self.depth += 1;
    }

    fn statement(&mut self, level: usize) {
        let compound = self.depth > 1 && self.rng.chance(45);
        if !compound {
            return self.simple(level);
        }
        let condition = self.expression();
        let variable = self.variable();
        match self.rng.below(7) {
            0 | 1 => {
                self.line(level, &format!("IF {condition} THEN"));
                self.body(level);
                if self.rng.chance(40) {
                    self.line(level, "ELSE");
                    self.body(level);
                }
                self.line(level, "END;");
            }
            2 => {
                let (from, to) = (self.expression(), self.expression());
                let direction = self.rng.pick(&["TO", "DOWNTO"]);
                let step = if self.rng.chance(30) {
                    format!(" STEP {}", self.constant())
                } else {
                    String::new()
                };
                self.line(
                    level,
                    &format!("FOR {variable} FROM {from} {direction} {to}{step} DO"),
                );
                self.looped(level);
                self.line(level, "END;");
            }
            3 => {
                self.line(level, &format!("WHILE {condition} DO"));
                self.looped(level);
                self.line(level, "END;");
            }
            4 => {
                self.line(level, "REPEAT");
                self.looped(level);
                self.line(level, &format!("UNTIL {condition};"));
            }
            5 => {
                self.line(level, "CASE");
                for _ in 0..self.rng.below(3) {
                    let arm = self.expression();
                    self.line(level + 1, &format!("IF {arm} THEN"));
                    self.body(level + 1);
                    self.line(level + 1, "END;");
                }
                if self.rng.chance(50) {
                    self.line(level + 1, "DEFAULT");
                    self.body(level + 1);
                }
                self.line(level, "END;");
            }
            _ => {
                self.line(level, "IFERR");
                self.body(level);
                self.line(level, "THEN");
                self.body(level);
                if self.rng.chance(40) {
                    self.line(level, "ELSE");
                    self.body(level);
                }
                self.line(level, "END;");
            }
        }
    }

    fn looped(&mut self, level: usize) {
        self.loops += 1;
        self.body(level);
        self.loops -= 1;
    }

    fn simple(&mut self, level: usize) {
        let value = self.expression();
        let other = self.expression();
        let variable = self.variable();
        let form = if self.odd() {
            8 + self.rng.below(5)
        } else {
            self.rng.below(8)
        };
        let text = match form {
            0..=2 => format!("{variable}:={value};"),
            3 => format!("RETURN {value};"),
            4 => format!("L1({value}):={other};"),
            5 => format!("PRINT({value});"),
            6 if self.loops > 0 => self.rng.pick(&["BREAK;", "CONTINUE;"]).into(),
            6 | 7 => {
                let call = self.call();
                format!("{call};")
            }
            8 => format!("{value}▶{variable};"),
            9 => self
                .rng
                .pick(&["RETURN;", "BREAK(2);", "BREAK 2;", "BREAK;", "KILL;"])
                .into(),
            10 => format!("{{{variable},A}}:={{{value},{other}}};"),
            11 => format!("{value};"),
            _ => format!("LOCAL z{level}:={value};"),
        };
        self.line(level, &text);
    }

    fn variable(&mut self) -> String {
        if !self.names.is_empty() && self.rng.chance(70) {
            self.names[self.rng.below(self.names.len())].into()
        } else {
            self.either(
                &["A", "B", "X", "θ", "L1", "Z1"],
                &["M1", "G1", "HAngle", "Xmin", "Ans", "undeclared"],
            )
            .into()
        }
    }

    fn constant(&mut self) -> String {
        self.either(
            &[
                "0",
                "1",
                "2",
                "10",
                "3.5",
                "1E3",
                "−4",
                "#FFh",
                "\"txt\"",
                "\"\"",
                "{1,2,3}",
                "[1,2,3]",
                "[[1,2],[3,4]]",
                "π",
            ],
            &[
                ".5",
                "7.",
                "2.5E−3",
                "1E-3",
                "-4",
                "#1010b",
                "#17o",
                "#25d",
                "#FF:16h",
                "{}",
                "e",
                "i",
                "(1,2)",
                "3+4*i",
                "5_m",
                "1_(m/s)",
                "∞",
                "1°30′",
                "'X+1'",
                "\"a\\\"b\"",
            ],
        )
        .into()
    }

    fn call(&mut self) -> String {
        if !self.functions.is_empty() && self.rng.chance(30) {
            let at = self.rng.below(self.functions.len());
            let (name, parameters) = self.functions[at].clone();
            let count = if self.odd() {
                self.rng.below(5)
            } else {
                parameters
            };
            let arguments: Vec<String> = (0..count).map(|_| self.expression()).collect();
            return format!("{name}({})", arguments.join(","));
        }
        let calls: &[(&str, usize)] = if self.odd() {
            &[
                ("RECT", 0),
                ("INPUT", 1),
                ("CHOOSE", 4),
                ("CAS", 1),
                ("ΣLIST", 1),
                ("Function.SIN", 1),
                ("sin", 1),
                ("Sin", 1),
                ("ABS", 2),
                ("MAKELIST", 3),
            ]
        } else {
            &[
                ("SIN", 1),
                ("MAX", 2),
                ("MIN", 3),
                ("SIZE", 1),
                ("ABS", 1),
                ("IFTE", 3),
                ("ROUND", 2),
                ("STRING", 1),
                ("EXPR", 1),
                ("MID", 3),
                ("LEFT", 2),
                ("CONCAT", 2),
                ("RANDINT", 2),
                ("RGB", 3),
                ("PIXON_P", 3),
                ("LINE_P", 5),
                ("RECT_P", 5),
                ("TEXTOUT_P", 4),
                ("WAIT", 1),
                ("GETKEY", 0),
                ("MSGBOX", 1),
                ("SORT", 1),
                ("BITAND", 2),
                ("TRN", 1),
                ("DET", 1),
            ]
        };
        let (name, count) = calls[self.rng.below(calls.len())];
        let arguments: Vec<String> = (0..count).map(|_| self.expression()).collect();
        if arguments.is_empty() && self.rng.chance(50) {
            name.into()
        } else {
            format!("{name}({})", arguments.join(","))
        }
    }

    fn expression(&mut self) -> String {
        if self.depth == 0 || self.rng.chance(40) {
            return if self.rng.chance(50) {
                self.constant()
            } else {
                self.variable()
            };
        }
        self.depth -= 1;
        let left = self.expression();
        let form = if self.odd() {
            8 + self.rng.below(5)
        } else {
            self.rng.below(8)
        };
        let text = match form {
            0..=3 => {
                let operator = self.either(
                    &[
                        "+", "-", "*", "/", "^", " MOD ", " AND ", " OR ", "==", "<", ">", "≤",
                        "≥", "≠",
                    ],
                    &[
                        "−", " DIV ", " XOR ", "=", "<=", ">=", "<>", ".*", "./", ".^", "·",
                    ],
                );
                let right = self.expression();
                format!("{left}{operator}{right}")
            }
            4 => format!("({left})"),
            5 => {
                let index = self.expression();
                let base = self.variable();
                if self.rng.chance(50) {
                    format!("{base}({index})")
                } else {
                    format!("{base}[{index}]")
                }
            }
            6 => {
                let right = self.expression();
                format!("{{{left},{right}}}")
            }
            8 => {
                let sign = self.rng.pick(&["−", "-", "NOT ", "√", "+"]);
                format!("{sign}{left}")
            }
            9 => format!("({left}){}", self.rng.pick(&["²", "!", "^2^3", "′", "%"])),
            10 => {
                let (base, index) = (self.variable(), self.expression());
                format!("{base}({index},{left})")
            }
            11 => {
                let name = self.variable();
                format!("2{name}")
            }
            12 => format!("|{left}|"),
            _ => self.call(),
        };
        self.depth += 1;
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(count: usize) -> Plan {
        Plan {
            seed: 7,
            count,
            pool: vec![
                ("a".into(), "EXPORT A1() BEGIN RETURN 1; END;".into()),
                ("big".into(), "X".repeat(MAX_BASE + 1)),
            ],
            names: vec!["SIN".into(), "MAX".into()],
        }
    }

    #[test]
    fn a_run_is_reproduced_from_its_seed_and_covers_every_family() {
        let plan = plan(400);
        assert_eq!(plan.len(), 400);
        let mut families = std::collections::BTreeMap::new();
        for index in 0..plan.len() {
            let sample = plan.sample(index);
            assert_eq!(sample.source, plan.sample(index).source, "{index}");
            assert!(!sample.source.contains(['\0', '\r']), "{index}");
            *families.entry(sample.family).or_insert(0) += 1;
        }
        assert_eq!(families[&Family::Real], 2);
        assert_eq!(families[&Family::Builtin], 16);
        assert!(families[&Family::Grammar] > 100 && families[&Family::Mutation] > 100);
        let other = Plan { seed: 8, ..plan };
        let same = (18..400)
            .filter(|&i| other.sample(i).source == self::plan(400).sample(i).source)
            .count();
        assert!(same < 20, "{same} programs do not depend on the seed");
    }

    #[test]
    fn every_builtin_is_called_with_no_to_seven_arguments() {
        let plan = plan(0);
        assert_eq!(plan.len(), 18);
        let labels: Vec<String> = (2..18).map(|i| plan.sample(i).label).collect();
        assert_eq!(labels[0], "SIN/0");
        assert_eq!(labels[7], "SIN/7");
        assert_eq!(labels[15], "MAX/7");
        assert_eq!(plan.sample(9).source.matches(',').count(), 6);
    }

    #[test]
    fn tokens_put_the_source_back_together() {
        let source = "EXPORT θ1(x)\nBEGIN // é\n x:=\"a;b\"+2.5≥3;\nEND;\"open";
        let parts = tokens(source);
        assert_eq!(parts.concat(), source);
        for token in ["θ1", ":=", "\"a;b\"", "≥", "// é", "\"open"] {
            assert!(parts.contains(&token), "{token}: {parts:?}");
        }
    }

    /// The grammar is worth running only if most of it is real PPL.
    #[test]
    fn most_generated_programs_are_accepted_by_the_native_compiler() {
        let accepted = (0..300)
            .filter(|&i| {
                let source = Writer::program(Rng::new(1, i));
                crate::diag_parity::analyze_native("fuzz", &source).accepted
            })
            .count();
        assert!(accepted > 120, "{accepted} of 300");
    }
}
