//! SMT-LIB2 front end for `QF_AUFBV` and `QF_AUFBVFP` (and their sub-logics).
//!
//! Supported commands: `set-logic`, `set-option`, `set-info`, `declare-const`,
//! `declare-fun`, `define-fun`, `assert`, `check-sat`, `check-sat-assuming`,
//! `get-model`, `get-value`, `push`, `pop`, `reset`, `reset-assertions`, `echo`,
//! `exit`. Terms: `let`, `!` annotations, `#x`/`#b` literals, `(_ bvN W)`, indexed
//! `extract`, `zero_extend`, `sign_extend`, `rotate_left`, `rotate_right`, `repeat`,
//! `(as const (Array ...))`, `select`, `store`, the Bool and bit-vector operators
//! of the standard theories, and the FloatingPoint theory without `fp.rem` and
//! real-valued conversions. Its names are reserved in logics with floating point
//! (and before `set-logic`), and ordinary symbols in the others.
//! `set-option` accepts `:print-success`, `:produce-models` (on by default)
//! and local declarations (`:global-declarations false`) only.

use crate::bv::BvVal;
use crate::fp::{Format, RoundingMode};
use crate::model::{ArrayVal, Model, Value};
use crate::solver::{Config, Reason, SolveResult, Solver};
use crate::term::{FunId, Sort, Term};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write;

/// A parsed S-expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SExpr {
    Symbol(String),
    /// Still a symbol for name lookup, but not a Boolean option token.
    QuotedSymbol(String),
    Keyword(String),
    Numeral(String),
    /// `#x` or `#b` literal.
    Bits(BvVal),
    Str(String),
    List(Vec<SExpr>),
}

impl SExpr {
    fn symbol(&self) -> Option<&str> {
        match self {
            SExpr::Symbol(s) | SExpr::QuotedSymbol(s) => Some(s),
            _ => None,
        }
    }
}

/// Parses a whole script into top-level S-expressions.
pub fn parse(input: &str) -> Result<Vec<SExpr>, String> {
    let bytes = input.as_bytes();
    let mut stack: Vec<Vec<SExpr>> = vec![Vec::new()];
    let mut i = 0;
    let mut line = 1;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b' ' | b'\t' | b'\r' => i += 1,
            b';' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' => {
                stack.push(Vec::new());
                i += 1;
            }
            b')' => {
                let list = stack.pop().filter(|_| !stack.is_empty()).ok_or(format!("line {line}: unbalanced ')'"))?;
                stack.last_mut().ok_or("unbalanced ')'")?.push(SExpr::List(list));
                i += 1;
            }
            b'"' => {
                let mut s = String::new();
                i += 1;
                loop {
                    match bytes.get(i) {
                        None => return Err(format!("line {line}: unterminated string")),
                        Some(b'"') if bytes.get(i + 1) == Some(&b'"') => {
                            s.push('"');
                            i += 2;
                        }
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(&b) => {
                            if b == b'\n' {
                                line += 1;
                            }
                            s.push(b as char);
                            i += 1;
                        }
                    }
                }
                push_atom(&mut stack, SExpr::Str(s))?;
            }
            b'|' => {
                let start = i + 1;
                let end = input[start..].find('|').ok_or(format!("line {line}: unterminated |symbol|"))? + start;
                line += input[start..end].matches('\n').count();
                push_atom(&mut stack, SExpr::QuotedSymbol(input[start..end].to_owned()))?;
                i = end + 1;
            }
            _ => {
                let start = i;
                while i < bytes.len()
                    && !matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b'(' | b')' | b';' | b'"' | b'|')
                {
                    i += 1;
                }
                let tok = &input[start..i];
                let atom = if let Some(hex) = tok.strip_prefix("#x") {
                    SExpr::Bits(BvVal::from_hex(hex).ok_or(format!("line {line}: bad literal {tok}"))?)
                } else if let Some(bin) = tok.strip_prefix("#b") {
                    SExpr::Bits(BvVal::from_binary(bin).ok_or(format!("line {line}: bad literal {tok}"))?)
                } else if let Some(k) = tok.strip_prefix(':') {
                    SExpr::Keyword(k.to_owned())
                } else if tok.bytes().all(|b| b.is_ascii_digit()) {
                    SExpr::Numeral(tok.to_owned())
                } else {
                    SExpr::Symbol(tok.to_owned())
                };
                push_atom(&mut stack, atom)?;
            }
        }
    }
    if stack.len() != 1 {
        return Err("unbalanced '(' at end of input".into());
    }
    Ok(stack.pop().unwrap_or_default())
}

fn push_atom(stack: &mut [Vec<SExpr>], atom: SExpr) -> Result<(), String> {
    stack.last_mut().ok_or_else(|| "parser stack empty".to_string())?.push(atom);
    Ok(())
}

#[derive(Clone)]
enum Binding {
    Term(Term),
    Fun(FunId),
    /// A `define-fun` with parameters: its body elaborated over one placeholder
    /// constant per parameter, substituted by the arguments at each application.
    Macro {
        params: Vec<Term>,
        body: Term,
    },
}

/// What the script asked for after a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Exit,
}

/// Executes SMT-LIB2 commands against a [`Solver`].
pub struct Driver {
    solver: Solver,
    config: Config,
    symbols: HashMap<String, Vec<Binding>>,
    /// Names declared in each scope, to undo on `pop`.
    declared: Vec<Vec<String>>,
    print_success: bool,
    produce_models: bool,
    /// Whether the logic has floating point (also before any `set-logic`): its names
    /// are reserved then, and ordinary symbols otherwise.
    float_logic: bool,
    last: Option<SolveResult>,
    /// Every `check-sat` result, in order.
    pub results: Vec<SolveResult>,
}

impl Default for Driver {
    fn default() -> Driver {
        Driver::new(Config::default())
    }
}

impl Driver {
    pub fn new(config: Config) -> Driver {
        Driver {
            solver: Solver::with_config(config.clone()),
            config,
            symbols: HashMap::new(),
            declared: vec![Vec::new()],
            print_success: false,
            produce_models: true,
            float_logic: true,
            last: None,
            results: Vec::new(),
        }
    }

    pub fn solver(&self) -> &Solver {
        &self.solver
    }

    pub fn solver_mut(&mut self) -> &mut Solver {
        &mut self.solver
    }

    /// Runs a script, writing responses to `out`. Stops at the first error (after
    /// printing `(error "...")`) or at `exit`.
    pub fn run(&mut self, script: &str, out: &mut dyn Write) -> Result<Flow, String> {
        let commands = match parse(script) {
            Ok(c) => c,
            Err(e) => {
                let _ = writeln!(out, "(error \"{}\")", escape(&e));
                return Err(e);
            }
        };
        for cmd in &commands {
            match self.command(cmd, out) {
                Ok(Flow::Exit) => return Ok(Flow::Exit),
                Ok(Flow::Continue) => {}
                Err(e) => {
                    let _ = writeln!(out, "(error \"{}\")", escape(&e));
                    return Err(e);
                }
            }
        }
        Ok(Flow::Continue)
    }

    /// Binds `name` in the current scope; a symbol in scope cannot be declared again,
    /// nor a floating-point name in a floating-point logic.
    fn bind(&mut self, name: &str, b: Binding) -> Result<(), String> {
        if matches!(name, "true" | "false") || self.symbols.get(name).is_some_and(|s| !s.is_empty()) {
            return Err(format!("symbol {name} is already declared"));
        }
        if self.float_logic && floating_point_name(name) {
            return Err(format!("{name} is a floating-point theory symbol"));
        }
        self.symbols.entry(name.to_owned()).or_default().push(b);
        if let Some(scope) = self.declared.last_mut() {
            scope.push(name.to_owned());
        }
        Ok(())
    }

    fn success(&self, out: &mut dyn Write) -> Result<(), String> {
        if self.print_success {
            writeln!(out, "success").map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Executes one command.
    pub fn command(&mut self, cmd: &SExpr, out: &mut dyn Write) -> Result<Flow, String> {
        let SExpr::List(items) = cmd else { return Err(format!("expected a command, got {cmd:?}")) };
        let name = items.first().and_then(SExpr::symbol).ok_or("expected a command name")?;
        let w = |out: &mut dyn Write, s: &str| writeln!(out, "{s}").map_err(|e| e.to_string());
        match name {
            "set-logic" => {
                let logic = items.get(1).and_then(SExpr::symbol).ok_or("set-logic expects a logic name")?;
                self.float_logic = logic.contains("FP") || logic == "ALL";
                self.success(out)?;
            }
            "set-info" => self.success(out)?,
            "set-option" => {
                let [_, SExpr::Keyword(key), value] = items.as_slice() else {
                    return Err("set-option expects a keyword and one value".into());
                };
                let boolean = || match value {
                    SExpr::Symbol(s) if s == "true" => Ok(true),
                    SExpr::Symbol(s) if s == "false" => Ok(false),
                    _ => Err(format!("set-option :{key} expects true or false")),
                };
                let (print_success, produce_models) = match key.as_str() {
                    "print-success" => (boolean()?, self.produce_models),
                    "produce-models" => (self.print_success, boolean()?),
                    "global-declarations" => {
                        if boolean()? {
                            return Err("unsupported option :global-declarations true".into());
                        }
                        (self.print_success, self.produce_models)
                    }
                    _ => return Err(format!("unsupported option :{key}")),
                };
                // Acknowledge under the proposed policy before committing either change.
                if print_success {
                    w(out, "success")?;
                }
                self.print_success = print_success;
                self.produce_models = produce_models;
            }
            "declare-const" => {
                let (Some(n), Some(s)) = (items.get(1).and_then(SExpr::symbol), items.get(2)) else {
                    return Err("declare-const expects a name and a sort".into());
                };
                let sort = parse_sort(s)?;
                let t = self.solver.declare(n, sort);
                self.bind(n, Binding::Term(t))?;
                self.success(out)?;
            }
            "declare-fun" => {
                let (Some(n), Some(SExpr::List(dom)), Some(range)) =
                    (items.get(1).and_then(SExpr::symbol), items.get(2), items.get(3))
                else {
                    return Err("declare-fun expects a name, argument sorts and a sort".into());
                };
                let range = parse_sort(range)?;
                if dom.is_empty() {
                    let t = self.solver.declare(n, range);
                    self.bind(n, Binding::Term(t))?;
                } else {
                    let domain: Vec<Sort> = dom.iter().map(parse_sort).collect::<Result<_, _>>()?;
                    if domain.iter().chain([&range]).any(|s| s.is_array()) {
                        return Err(format!("function {n}: array-sorted arguments or results are not supported"));
                    }
                    let f = self.solver.declare_fun(n, &domain, range);
                    self.bind(n, Binding::Fun(f))?;
                }
                self.success(out)?;
            }
            "define-fun" => {
                let (Some(n), Some(SExpr::List(params)), Some(result), Some(body)) =
                    (items.get(1).and_then(SExpr::symbol), items.get(2), items.get(3), items.get(4))
                else {
                    return Err("define-fun expects a name, parameters, a sort and a body".into());
                };
                let result = parse_sort(result)?;
                // The body is elaborated here, so its symbols resolve where it is defined
                // and it cannot mention the function itself.
                let mut env = Vec::with_capacity(params.len());
                for p in params {
                    let SExpr::List(pair) = p else { return Err("bad define-fun parameter".into()) };
                    let (Some(pn), Some(ps)) = (pair.first().and_then(SExpr::symbol), pair.get(1)) else {
                        return Err("bad define-fun parameter".into());
                    };
                    let placeholder = self.solver.declare(&format!("{n}!{pn}"), parse_sort(ps)?);
                    env.push((pn.to_owned(), placeholder));
                }
                let t = self.term(body, &mut env)?;
                if self.solver.sort(t) != result {
                    return Err(format!("define-fun {n}: body sort differs from the declared sort"));
                }
                if env.is_empty() {
                    self.bind(n, Binding::Term(t))?;
                } else {
                    self.bind(n, Binding::Macro { params: env.into_iter().map(|(_, p)| p).collect(), body: t })?;
                }
                self.success(out)?;
            }
            "assert" => {
                let body = items.get(1).ok_or("assert expects a term")?;
                let t = self.term(body, &mut Vec::new())?;
                if !self.solver.sort(t).is_bool() {
                    return Err("assert expects a Bool term".into());
                }
                self.solver.assert(t);
                self.success(out)?;
            }
            "check-sat" | "check-sat-assuming" => {
                let mut assumptions = Vec::new();
                if name == "check-sat-assuming" {
                    let Some(SExpr::List(lits)) = items.get(1) else {
                        return Err("check-sat-assuming expects a list".into());
                    };
                    for l in lits {
                        let t = self.term(l, &mut Vec::new())?;
                        if !self.solver.sort(t).is_bool() {
                            return Err("assumptions must be Bool".into());
                        }
                        assumptions.push(t);
                    }
                }
                let result = self.solver.check_sat_assuming(&assumptions);
                let word = match &result {
                    SolveResult::Sat(_) => "sat",
                    SolveResult::Unsat(_) => "unsat",
                    SolveResult::Unknown(_) => "unknown",
                };
                w(out, word)?;
                self.results.push(result.clone());
                self.last = Some(result);
            }
            "get-model" => {
                let model = self.model()?;
                let text = self.print_model(&model);
                write!(out, "{text}").map_err(|e| e.to_string())?;
            }
            "get-value" => {
                let Some(SExpr::List(ts)) = items.get(1) else {
                    return Err("get-value expects a list of terms".into());
                };
                let model = self.model()?;
                let mut text = String::from("(");
                for (k, e) in ts.iter().enumerate() {
                    let t = self.term(e, &mut Vec::new())?;
                    let v = model.eval(&self.solver, t);
                    if k > 0 {
                        text.push_str("\n ");
                    }
                    let _ = write!(text, "({} {})", print_sexpr(e), self.print_value(&v, self.solver.sort(t)));
                }
                text.push(')');
                w(out, &text)?;
            }
            "get-info" => {
                let key = match items.get(1) {
                    Some(SExpr::Keyword(k)) => k.as_str(),
                    _ => "",
                };
                match key {
                    "name" => w(out, "(:name \"sat-smt\")")?,
                    "version" => w(out, &format!("(:version \"{}\")", env!("CARGO_PKG_VERSION")))?,
                    "reason-unknown" => {
                        let why = match &self.last {
                            Some(SolveResult::Unknown(r)) => reason_word(r),
                            _ => "incomplete".into(),
                        };
                        w(out, &format!("(:reason-unknown \"{}\")", escape(&why)))?;
                    }
                    _ => w(out, "unsupported")?,
                }
            }
            "push" => {
                let n = count_arg(items.get(1))?;
                for _ in 0..n {
                    self.solver.push();
                    self.declared.push(Vec::new());
                }
                self.success(out)?;
            }
            "pop" => {
                let n = count_arg(items.get(1))?;
                if n > self.solver.scope_depth() {
                    return Err("pop below the first scope".into());
                }
                for _ in 0..n {
                    self.solver.pop(1);
                    for name in self.declared.pop().unwrap_or_default() {
                        if let Some(stack) = self.symbols.get_mut(&name) {
                            stack.pop();
                        }
                    }
                }
                self.success(out)?;
            }
            "reset" => {
                *self = Driver::new(self.config.clone());
                self.success(out)?;
            }
            "reset-assertions" => {
                while self.solver.scope_depth() > 0 {
                    self.solver.pop(1);
                    for name in self.declared.pop().unwrap_or_default() {
                        if let Some(stack) = self.symbols.get_mut(&name) {
                            stack.pop();
                        }
                    }
                }
                self.solver.reset_assertions();
                self.success(out)?;
            }
            "echo" => {
                let Some(SExpr::Str(s)) = items.get(1) else { return Err("echo expects a string".into()) };
                w(out, &format!("\"{}\"", s.replace('"', "\"\"")))?;
            }
            "exit" => return Ok(Flow::Exit),
            other => return Err(format!("unsupported command {other}")),
        }
        Ok(Flow::Continue)
    }

    fn model(&self) -> Result<Model, String> {
        if !self.produce_models {
            return Err("model access disabled by :produce-models false".into());
        }
        match &self.last {
            Some(SolveResult::Sat(m)) => Ok(m.clone()),
            _ => Err("model is not available".into()),
        }
    }

    fn lookup(&self, name: &str, env: &[(String, Term)]) -> Option<Binding> {
        if let Some((_, t)) = env.iter().rev().find(|(n, _)| n == name) {
            return Some(Binding::Term(*t));
        }
        self.symbols.get(name).and_then(|s| s.last()).cloned()
    }

    /// Builds the term an S-expression denotes; `env` holds `let` and macro parameters.
    pub fn term(&mut self, e: &SExpr, env: &mut Vec<(String, Term)>) -> Result<Term, String> {
        match e {
            SExpr::Bits(v) => Ok(self.solver.bv(v.clone())),
            SExpr::Symbol(s) | SExpr::QuotedSymbol(s) => match s.as_str() {
                "true" => Ok(self.solver.tt()),
                "false" => Ok(self.solver.ff()),
                _ if rounding_mode(s).is_some() && self.lookup(s, env).is_none() => {
                    Ok(self.solver.rm(rounding_mode(s).expect("a rounding mode")))
                }
                _ => match self.lookup(s, env) {
                    Some(Binding::Term(t)) => Ok(t),
                    Some(_) => Err(format!("{s} needs arguments")),
                    None => Err(format!("unknown symbol {s}")),
                },
            },
            SExpr::List(items) => self.application(items, env),
            SExpr::Numeral(n) => Err(format!("numeral {n} is not a term in this logic")),
            SExpr::Keyword(_) | SExpr::Str(_) => Err(format!("unexpected {e:?}")),
        }
    }

    fn expand(&mut self, name: &str, args: &[Term], params: &[Term], body: Term) -> Result<Term, String> {
        if args.len() != params.len() {
            return Err(format!("{name} expects {} arguments, got {}", params.len(), args.len()));
        }
        if params.iter().zip(args).any(|(&p, &a)| self.solver.sort(p) != self.solver.sort(a)) {
            return Err(format!("{name}: argument sorts differ from its definition"));
        }
        let pairs: Vec<(Term, Term)> = params.iter().copied().zip(args.iter().copied()).collect();
        Ok(self.solver.terms_mut().substitute_pairs(&[body], &pairs)[0])
    }

    fn application(&mut self, items: &[SExpr], env: &mut Vec<(String, Term)>) -> Result<Term, String> {
        let head = items.first().ok_or("empty application")?;
        // Indexed and qualified heads.
        if let SExpr::List(h) = head {
            let tag = h.first().and_then(SExpr::symbol);
            if tag == Some("_") {
                let op = h.get(1).and_then(SExpr::symbol).ok_or("bad indexed operator")?;
                let idx: Vec<u32> = h[2..].iter().map(numeral).collect::<Result<_, _>>()?;
                let args = self.args(&items[1..], env)?;
                return self.indexed(op, &idx, &args);
            }
            if tag == Some("as") && h.get(1).and_then(SExpr::symbol) == Some("const") {
                let sort = parse_sort(h.get(2).ok_or("as const needs a sort")?)?;
                let Sort::Array { index, value } = sort else { return Err("as const needs an array sort".into()) };
                let [v] = self.args(&items[1..], env)?[..] else { return Err("const array takes one value".into()) };
                if self.solver.sort(v) != Sort::BitVec(value) {
                    return Err("const array value sort".into());
                }
                return Ok(self.solver.const_array(index, v));
            }
            return Err(format!("unsupported head {head:?}"));
        }
        let op = head.symbol().ok_or("bad operator")?;
        match op {
            "_" => {
                // (_ bvN W), or a floating-point constant (_ +zero eb sb) and so on.
                let name = items.get(1).and_then(SExpr::symbol).ok_or("bad (_ ...) term")?;
                if matches!(name, "+zero" | "-zero" | "+oo" | "-oo" | "NaN") {
                    let f = format_of(&items[2..])?;
                    let s = &mut self.solver;
                    return Ok(match name {
                        "+zero" => s.fp_zero(f, false),
                        "-zero" => s.fp_zero(f, true),
                        "+oo" => s.fp_inf(f, false),
                        "-oo" => s.fp_inf(f, true),
                        _ => s.fp_nan(f),
                    });
                }
                let digits = name.strip_prefix("bv").ok_or(format!("unsupported indexed constant {name}"))?;
                let width = numeral(items.get(2).ok_or("missing width")?)?;
                check_width(width)?;
                let v = BvVal::from_decimal(digits, width).ok_or(format!("bad numeral {digits}"))?;
                return Ok(self.solver.bv(v));
            }
            "let" => {
                let Some(SExpr::List(bindings)) = items.get(1) else { return Err("bad let".into()) };
                let mut new = Vec::with_capacity(bindings.len());
                for b in bindings {
                    let SExpr::List(pair) = b else { return Err("bad let binding".into()) };
                    let (Some(n), Some(v)) = (pair.first().and_then(SExpr::symbol), pair.get(1)) else {
                        return Err("bad let binding".into());
                    };
                    new.push((n.to_owned(), self.term(v, env)?));
                }
                let depth = env.len();
                env.extend(new);
                let body = self.term(items.get(2).ok_or("let without body")?, env);
                env.truncate(depth);
                return body;
            }
            "!" => return self.term(items.get(1).ok_or("empty annotation")?, env),
            _ if env.iter().any(|(n, _)| n == op) => return Err(format!("{op} is a bound variable, not a function")),
            _ => {}
        }
        let args = self.args(&items[1..], env)?;
        self.operator(op, &args)
    }

    fn args(&mut self, items: &[SExpr], env: &mut Vec<(String, Term)>) -> Result<Vec<Term>, String> {
        items.iter().map(|e| self.term(e, env)).collect()
    }

    fn need(&self, op: &str, args: &[Term], n: usize) -> Result<(), String> {
        if args.len() == n { Ok(()) } else { Err(format!("{op} expects {n} arguments, got {}", args.len())) }
    }

    fn bools(&self, op: &str, args: &[Term]) -> Result<(), String> {
        if args.iter().all(|&a| self.solver.sort(a).is_bool()) {
            Ok(())
        } else {
            Err(format!("{op} expects Bool arguments"))
        }
    }

    fn same_bv(&self, op: &str, args: &[Term]) -> Result<(), String> {
        let first = args.first().map(|&a| self.solver.sort(a));
        if matches!(first, Some(Sort::BitVec(_))) && args.iter().all(|&a| Some(self.solver.sort(a)) == first) {
            Ok(())
        } else {
            Err(format!("{op} expects bit-vectors of one width"))
        }
    }

    fn operator(&mut self, op: &str, a: &[Term]) -> Result<Term, String> {
        let left = |s: &mut Solver, a: &[Term], f: fn(&mut Solver, Term, Term) -> Term| {
            let mut acc = a[0];
            for &x in &a[1..] {
                acc = f(s, acc, x);
            }
            acc
        };
        match op {
            "not" => {
                self.need(op, a, 1)?;
                self.bools(op, a)?;
                Ok(self.solver.not(a[0]))
            }
            "and" | "or" => {
                self.bools(op, a)?;
                Ok(if op == "and" { self.solver.and(a) } else { self.solver.or(a) })
            }
            "xor" => {
                self.bools(op, a)?;
                if a.len() < 2 {
                    return Err("xor expects at least two arguments".into());
                }
                Ok(left(&mut self.solver, a, |s, x, y| s.xor(x, y)))
            }
            "=>" => {
                self.bools(op, a)?;
                if a.len() < 2 {
                    return Err("=> expects at least two arguments".into());
                }
                let mut acc = a[a.len() - 1];
                for &x in a[..a.len() - 1].iter().rev() {
                    acc = self.solver.implies(x, acc);
                }
                Ok(acc)
            }
            "=" | "distinct" => {
                if a.len() < 2 {
                    return Err(format!("{op} expects at least two arguments"));
                }
                let sort = self.solver.sort(a[0]);
                if a.iter().any(|&x| self.solver.sort(x) != sort) {
                    return Err(format!("{op} arguments have different sorts"));
                }
                if op == "distinct" {
                    return Ok(self.solver.distinct(a));
                }
                let eqs: Vec<Term> = a.windows(2).map(|p| self.solver.eq(p[0], p[1])).collect();
                Ok(self.solver.and(&eqs))
            }
            "ite" => {
                self.need(op, a, 3)?;
                if !self.solver.sort(a[0]).is_bool() || self.solver.sort(a[1]) != self.solver.sort(a[2]) {
                    return Err("ite expects a Bool condition and branches of one sort".into());
                }
                Ok(self.solver.ite(a[0], a[1], a[2]))
            }
            "bvnot" | "bvneg" => {
                self.need(op, a, 1)?;
                self.same_bv(op, a)?;
                Ok(if op == "bvnot" { self.solver.bvnot(a[0]) } else { self.solver.bvneg(a[0]) })
            }
            "bvand" | "bvor" | "bvxor" | "bvadd" | "bvmul" => {
                self.same_bv(op, a)?;
                if a.len() < 2 {
                    return Err(format!("{op} expects at least two arguments"));
                }
                let f: fn(&mut Solver, Term, Term) -> Term = match op {
                    "bvand" => |s, x, y| s.bvand(x, y),
                    "bvor" => |s, x, y| s.bvor(x, y),
                    "bvxor" => |s, x, y| s.bvxor(x, y),
                    "bvadd" => |s, x, y| s.bvadd(x, y),
                    _ => |s, x, y| s.bvmul(x, y),
                };
                Ok(left(&mut self.solver, a, f))
            }
            "concat" => {
                if a.len() < 2 || a.iter().any(|&x| !self.solver.sort(x).is_bv()) {
                    return Err("concat expects bit-vectors".into());
                }
                let total: u64 = a.iter().map(|&x| u64::from(self.solver.width(x))).sum();
                check_width(u32::try_from(total).unwrap_or(u32::MAX))?;
                Ok(left(&mut self.solver, a, |s, x, y| s.concat(x, y)))
            }
            "bvsub" | "bvudiv" | "bvurem" | "bvsdiv" | "bvsrem" | "bvsmod" | "bvshl" | "bvlshr" | "bvashr"
            | "bvnand" | "bvnor" | "bvxnor" | "bvcomp" | "bvult" | "bvule" | "bvugt" | "bvuge" | "bvslt" | "bvsle"
            | "bvsgt" | "bvsge" => {
                if op == "bvsub" {
                    self.same_bv(op, a)?;
                    if a.len() < 2 {
                        return Err("bvsub expects at least two arguments".into());
                    }
                    return Ok(left(&mut self.solver, a, |s, x, y| s.bvsub(x, y)));
                }
                self.need(op, a, 2)?;
                self.same_bv(op, a)?;
                let (x, y) = (a[0], a[1]);
                let s = &mut self.solver;
                Ok(match op {
                    "bvudiv" => s.bvudiv(x, y),
                    "bvurem" => s.bvurem(x, y),
                    "bvsdiv" => s.bvsdiv(x, y),
                    "bvsrem" => s.bvsrem(x, y),
                    "bvsmod" => s.bvsmod(x, y),
                    "bvshl" => s.bvshl(x, y),
                    "bvlshr" => s.bvlshr(x, y),
                    "bvashr" => s.bvashr(x, y),
                    "bvnand" => {
                        let t = s.bvand(x, y);
                        s.bvnot(t)
                    }
                    "bvnor" => {
                        let t = s.bvor(x, y);
                        s.bvnot(t)
                    }
                    "bvxnor" => {
                        let t = s.bvxor(x, y);
                        s.bvnot(t)
                    }
                    "bvcomp" => {
                        let e = s.eq(x, y);
                        let (one, zero) = (s.bv_u64(1, 1), s.bv_u64(0, 1));
                        s.ite(e, one, zero)
                    }
                    "bvult" => s.bvult(x, y),
                    "bvule" => s.bvule(x, y),
                    "bvugt" => s.bvugt(x, y),
                    "bvuge" => s.bvuge(x, y),
                    "bvslt" => s.bvslt(x, y),
                    "bvsle" => s.bvsle(x, y),
                    "bvsgt" => s.bvsgt(x, y),
                    _ => s.bvsge(x, y),
                })
            }
            // As with rounding-mode names, a user binding wins (outside FP logics these
            // are ordinary symbols).
            _ if (op == "fp" || op.starts_with("fp.")) && self.lookup(op, &[]).is_none() => self.fp_operator(op, a),
            "select" => {
                self.need(op, a, 2)?;
                match self.solver.sort(a[0]) {
                    Sort::Array { index, .. } if self.solver.sort(a[1]) == Sort::BitVec(index) => {
                        Ok(self.solver.select(a[0], a[1]))
                    }
                    _ => Err("select expects an array and an index of its index sort".into()),
                }
            }
            "store" => {
                self.need(op, a, 3)?;
                match self.solver.sort(a[0]) {
                    Sort::Array { index, value }
                        if self.solver.sort(a[1]) == Sort::BitVec(index)
                            && self.solver.sort(a[2]) == Sort::BitVec(value) =>
                    {
                        Ok(self.solver.store(a[0], a[1], a[2]))
                    }
                    _ => Err("store expects an array, an index and a value of its sorts".into()),
                }
            }
            name => self.user_function(name, a),
        }
    }

    /// An application of a declared function or a macro.
    fn user_function(&mut self, name: &str, a: &[Term]) -> Result<Term, String> {
        match self.lookup(name, &[]) {
            Some(Binding::Fun(f)) => {
                let decl = self.solver.fun(f).clone();
                if decl.domain.len() != a.len() || decl.domain.iter().zip(a).any(|(s, &x)| *s != self.solver.sort(x)) {
                    return Err(format!("{name}: argument sorts differ from its declaration"));
                }
                Ok(self.solver.apply(f, a))
            }
            Some(Binding::Macro { params, body }) => self.expand(name, a, &params, body),
            Some(Binding::Term(_)) => Err(format!("{name} is not a function")),
            None => Err(format!("unknown function {name}")),
        }
    }

    fn indexed(&mut self, op: &str, idx: &[u32], a: &[Term]) -> Result<Term, String> {
        if matches!(op, "to_fp" | "to_fp_unsigned" | "fp.to_ubv" | "fp.to_sbv") {
            return self.fp_indexed(op, idx, a);
        }
        self.need(op, a, 1)?;
        self.same_bv(op, a)?;
        let x = a[0];
        let w = self.solver.width(x);
        let one = |idx: &[u32]| idx.first().copied().filter(|_| idx.len() == 1).ok_or(format!("{op} takes one index"));
        let s = &mut self.solver;
        match op {
            "extract" => {
                let &[hi, lo] = <&[u32; 2]>::try_from(idx).map_err(|_| "extract takes two indices")?;
                if lo > hi || hi >= w {
                    return Err(format!("extract [{hi}:{lo}] of a {w}-bit term"));
                }
                Ok(s.extract(x, hi, lo))
            }
            "zero_extend" | "sign_extend" => {
                let k = one(idx)?;
                check_width(w.checked_add(k).ok_or("width overflow")?)?;
                Ok(if op == "zero_extend" { s.zext(x, k) } else { s.sext(x, k) })
            }
            "rotate_left" => Ok(s.rotate_left(x, one(idx)?)),
            "rotate_right" => Ok(s.rotate_right(x, one(idx)?)),
            "repeat" => {
                let k = one(idx)?;
                if k == 0 {
                    return Err("repeat count must be positive".into());
                }
                check_width(w.checked_mul(k).ok_or("width overflow")?)?;
                Ok(s.repeat(x, k))
            }
            other => Err(format!("unsupported indexed operator {other}")),
        }
    }

    fn print_value(&self, v: &Value, sort: Sort) -> String {
        match (v, sort) {
            (Value::Bool(b), _) => b.to_string(),
            (Value::Bv(x), Sort::Fp(f)) => print_fp(f, x),
            (Value::Bv(x), Sort::RoundingMode) => {
                RoundingMode::from_code(x.low_u64()).map_or_else(|| x.smtlib(), |m| m.smtlib().to_owned())
            }
            (Value::Bv(x), _) => x.smtlib(),
            (Value::Array(a), _) => print_array(a, sort),
        }
    }

    fn fp_args(&self, op: &str, a: &[Term], rounded: bool, n: usize) -> Result<Format, String> {
        self.need(op, a, n + usize::from(rounded))?;
        let operands = if rounded {
            if self.solver.sort(a[0]) != Sort::RoundingMode {
                return Err(format!("{op} expects a rounding mode first"));
            }
            &a[1..]
        } else {
            a
        };
        let Some(f) = self.solver.fp_format(operands[0]) else {
            return Err(format!("{op} expects floating-point arguments"));
        };
        if operands.iter().any(|&x| self.solver.fp_format(x) != Some(f)) {
            return Err(format!("{op} expects floating-point arguments of one format"));
        }
        Ok(f)
    }

    fn fp_operator(&mut self, op: &str, a: &[Term]) -> Result<Term, String> {
        let unary = |d: &mut Driver, f: fn(&mut Solver, Term) -> Term| -> Result<Term, String> {
            d.fp_args(op, a, false, 1)?;
            Ok(f(&mut d.solver, a[0]))
        };
        match op {
            "fp" => {
                self.need(op, a, 3)?;
                let widths: Vec<Option<u32>> =
                    a.iter().map(|&x| self.solver.sort(x).is_bv().then(|| self.solver.width(x))).collect();
                match widths[..] {
                    [Some(1), Some(eb), Some(frac)] if Format::new(eb, frac + 1).is_some() => {
                        Ok(self.solver.fp_from_parts(a[0], a[1], a[2]))
                    }
                    _ => Err("fp expects a 1-bit sign, an exponent and a significand of a valid format".into()),
                }
            }
            "fp.abs" => unary(self, |s, x| s.fp_abs(x)),
            "fp.neg" => unary(self, |s, x| s.fp_neg(x)),
            "fp.isNormal" => unary(self, |s, x| s.fp_is_normal(x)),
            "fp.isSubnormal" => unary(self, |s, x| s.fp_is_subnormal(x)),
            "fp.isZero" => unary(self, |s, x| s.fp_is_zero(x)),
            "fp.isInfinite" => unary(self, |s, x| s.fp_is_infinite(x)),
            "fp.isNaN" => unary(self, |s, x| s.fp_is_nan(x)),
            "fp.isNegative" => unary(self, |s, x| s.fp_is_negative(x)),
            "fp.isPositive" => unary(self, |s, x| s.fp_is_positive(x)),
            "fp.to_ieee_bv" => unary(self, |s, x| s.fp_to_ieee(x)),
            "fp.add" | "fp.sub" | "fp.mul" | "fp.div" => {
                self.fp_args(op, a, true, 2)?;
                let s = &mut self.solver;
                Ok(match op {
                    "fp.add" => s.fp_add(a[0], a[1], a[2]),
                    "fp.sub" => s.fp_sub(a[0], a[1], a[2]),
                    "fp.mul" => s.fp_mul(a[0], a[1], a[2]),
                    _ => s.fp_div(a[0], a[1], a[2]),
                })
            }
            "fp.fma" => {
                self.fp_args(op, a, true, 3)?;
                Ok(self.solver.fp_fma(a[0], a[1], a[2], a[3]))
            }
            "fp.sqrt" | "fp.roundToIntegral" => {
                self.fp_args(op, a, true, 1)?;
                Ok(if op == "fp.sqrt" {
                    self.solver.fp_sqrt(a[0], a[1])
                } else {
                    self.solver.fp_round_to_integral(a[0], a[1])
                })
            }
            "fp.min" | "fp.max" => {
                self.fp_args(op, a, false, 2)?;
                Ok(if op == "fp.min" { self.solver.fp_min(a[0], a[1]) } else { self.solver.fp_max(a[0], a[1]) })
            }
            "fp.eq" | "fp.lt" | "fp.leq" | "fp.gt" | "fp.geq" => {
                if a.len() < 2 {
                    return Err(format!("{op} expects at least two arguments"));
                }
                self.fp_args(op, a, false, a.len())?;
                let s = &mut self.solver;
                // Chainable: every adjacent pair.
                let pairs: Vec<Term> = a
                    .windows(2)
                    .map(|p| match op {
                        "fp.eq" => s.fp_eq(p[0], p[1]),
                        "fp.lt" => s.fp_lt(p[0], p[1]),
                        "fp.leq" => s.fp_leq(p[0], p[1]),
                        "fp.gt" => s.fp_gt(p[0], p[1]),
                        _ => s.fp_geq(p[0], p[1]),
                    })
                    .collect();
                Ok(s.and(&pairs))
            }
            "fp.rem" => Err("fp.rem is not supported".into()),
            other => self.user_function(other, a),
        }
    }

    fn fp_indexed(&mut self, op: &str, idx: &[u32], a: &[Term]) -> Result<Term, String> {
        let rm_first = a.first().is_some_and(|&x| self.solver.sort(x) == Sort::RoundingMode);
        match (op, idx) {
            ("to_fp" | "to_fp_unsigned", &[eb, sb]) => {
                let f = Format::new(eb, sb)
                    .ok_or_else(|| format!("({op} {eb} {sb}) is not a supported floating-point format"))?;
                let s = &mut self.solver;
                match (op, a) {
                    ("to_fp", &[bits]) if s.sort(bits) == Sort::BitVec(f.width()) => Ok(s.fp_from_ieee(f, bits)),
                    ("to_fp", &[rm, x]) if rm_first && s.fp_format(x).is_some() => Ok(s.fp_to_fp(rm, x, f)),
                    ("to_fp", &[rm, x]) if rm_first && s.sort(x).is_bv() => Ok(s.fp_from_int(rm, x, f, true)),
                    ("to_fp_unsigned", &[rm, x]) if rm_first && s.sort(x).is_bv() => Ok(s.fp_from_int(rm, x, f, false)),
                    _ => Err(format!("unsupported arguments to (_ {op} {eb} {sb})")),
                }
            }
            ("fp.to_ubv" | "fp.to_sbv", &[w]) => {
                check_width(w)?;
                if !rm_first || a.len() != 2 || self.solver.fp_format(a[1]).is_none() {
                    return Err(format!("(_ {op} {w}) expects a rounding mode and a floating-point term"));
                }
                Ok(self.solver.fp_to_int(a[0], a[1], w, op == "fp.to_sbv"))
            }
            _ => Err(format!("bad indices for {op}")),
        }
    }

    /// Every declared constant in scope, in declaration order.
    fn print_model(&self, model: &Model) -> String {
        let mut text = String::from("(\n");
        for name in self.declared.iter().flatten() {
            let Some(&Binding::Term(t)) = self.symbols.get(name).and_then(|s| s.last()) else { continue };
            if self.solver.var_name(t) != Some(name.as_str()) {
                continue;
            }
            let sort = self.solver.sort(t);
            let v = model.eval(&self.solver, t);
            let _ =
                writeln!(text, "  (define-fun {} () {} {})", quote(name), sort_text(sort), self.print_value(&v, sort));
        }
        text.push_str(")\n");
        text
    }
}

fn print_array(a: &ArrayVal, sort: Sort) -> String {
    match a {
        ArrayVal::Base { entries, default } => {
            let mut s = format!("((as const {}) {})", sort_text(sort), default.smtlib());
            for (k, v) in entries {
                s = format!("(store {s} {} {})", k.smtlib(), v.smtlib());
            }
            s
        }
        ArrayVal::Const(v) => format!("((as const {}) {})", sort_text(sort), v.smtlib()),
        ArrayVal::Store(inner, i, v) => format!("(store {} {} {})", print_array(inner, sort), i.smtlib(), v.smtlib()),
        ArrayVal::Rom { .. } => "(rom-array)".into(),
    }
}

fn reason_word(r: &Reason) -> String {
    match r {
        Reason::TickLimit | Reason::RefinementLimit | Reason::GateLimit | Reason::TermLimit => "resourceout".into(),
        Reason::Incomplete(_) => "incomplete".into(),
        Reason::Internal(why) => format!("internal: {why}"),
    }
}

/// A value of format `f` as Z3 prints it: special values by name, others as `fp`.
fn print_fp(f: Format, x: &BvVal) -> String {
    let (eb, sb) = (f.eb, f.sb);
    if crate::fp::soft::is_nan(f, x) {
        return format!("(_ NaN {eb} {sb})");
    }
    let sign = x.bit(f.sign_bit());
    let pm = if sign { '-' } else { '+' };
    if crate::fp::soft::is_zero(f, x) {
        return format!("(_ {pm}zero {eb} {sb})");
    }
    if crate::fp::soft::is_inf(f, x) {
        return format!("(_ {pm}oo {eb} {sb})");
    }
    let bin = |v: &BvVal| -> String {
        format!("#b{}", (0..v.width()).rev().map(|i| if v.bit(i) { '1' } else { '0' }).collect::<String>())
    };
    let field = x.extract(f.sign_bit() - 1, sb - 1);
    let frac = x.extract(sb - 2, 0);
    format!("(fp #b{} {} {})", u8::from(sign), bin(&field), bin(&frac))
}

fn rounding_mode(name: &str) -> Option<RoundingMode> {
    Some(match name {
        "RNE" | "roundNearestTiesToEven" => RoundingMode::Rne,
        "RNA" | "roundNearestTiesToAway" => RoundingMode::Rna,
        "RTP" | "roundTowardPositive" => RoundingMode::Rtp,
        "RTN" | "roundTowardNegative" => RoundingMode::Rtn,
        "RTZ" | "roundTowardZero" => RoundingMode::Rtz,
        _ => return None,
    })
}

/// A symbol of the floating-point theory (non-indexed).
fn floating_point_name(name: &str) -> bool {
    rounding_mode(name).is_some()
        || matches!(
            name,
            "fp" | "fp.abs"
                | "fp.neg"
                | "fp.add"
                | "fp.sub"
                | "fp.mul"
                | "fp.div"
                | "fp.fma"
                | "fp.sqrt"
                | "fp.rem"
                | "fp.roundToIntegral"
                | "fp.min"
                | "fp.max"
                | "fp.leq"
                | "fp.lt"
                | "fp.geq"
                | "fp.gt"
                | "fp.eq"
                | "fp.isNormal"
                | "fp.isSubnormal"
                | "fp.isZero"
                | "fp.isInfinite"
                | "fp.isNaN"
                | "fp.isNegative"
                | "fp.isPositive"
                | "fp.to_ieee_bv"
                | "fp.to_real"
        )
}

/// The format of the indices `eb sb` of `(_ FloatingPoint eb sb)` and the constants.
fn format_of(indices: &[SExpr]) -> Result<Format, String> {
    let [eb, sb] = indices else { return Err("a floating-point format takes two indices".into()) };
    let (eb, sb) = (numeral(eb)?, numeral(sb)?);
    Format::new(eb, sb).ok_or_else(|| format!("(_ FloatingPoint {eb} {sb}) is not a supported format"))
}

fn sort_text(sort: Sort) -> String {
    match sort {
        Sort::Bool => "Bool".into(),
        Sort::BitVec(w) => format!("(_ BitVec {w})"),
        Sort::Array { index, value } => format!("(Array (_ BitVec {index}) (_ BitVec {value}))"),
        Sort::Fp(f) => format!("(_ FloatingPoint {} {})", f.eb, f.sb),
        Sort::RoundingMode => "RoundingMode".into(),
    }
}

fn quote(name: &str) -> String {
    let simple = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "~!@$%^&*_-+=<>.?/".contains(c));
    if simple { name.to_owned() } else { format!("|{name}|") }
}

fn escape(s: &str) -> String {
    s.replace('"', "\"\"")
}

fn print_sexpr(e: &SExpr) -> String {
    match e {
        SExpr::Symbol(s) | SExpr::QuotedSymbol(s) => quote(s),
        SExpr::Keyword(k) => format!(":{k}"),
        SExpr::Numeral(n) => n.clone(),
        SExpr::Bits(v) => v.smtlib(),
        SExpr::Str(s) => format!("\"{}\"", escape(s)),
        SExpr::List(items) => format!("({})", items.iter().map(print_sexpr).collect::<Vec<_>>().join(" ")),
    }
}

fn numeral(e: &SExpr) -> Result<u32, String> {
    match e {
        SExpr::Numeral(n) => n.parse().map_err(|_| format!("index {n} out of range")),
        other => Err(format!("expected a numeral, got {other:?}")),
    }
}

fn count_arg(e: Option<&SExpr>) -> Result<usize, String> {
    match e {
        None => Ok(1),
        Some(SExpr::Numeral(n)) => n.parse().map_err(|_| format!("bad count {n}")),
        Some(other) => Err(format!("expected a count, got {other:?}")),
    }
}

fn check_width(w: u32) -> Result<(), String> {
    if (1..=crate::bv::MAX_WIDTH).contains(&w) { Ok(()) } else { Err(format!("bit-vector width {w} out of range")) }
}

fn parse_sort(e: &SExpr) -> Result<Sort, String> {
    match e {
        SExpr::Symbol(s) | SExpr::QuotedSymbol(s) if s == "Bool" => Ok(Sort::Bool),
        SExpr::Symbol(s) | SExpr::QuotedSymbol(s) if s == "RoundingMode" => Ok(Sort::RoundingMode),
        SExpr::Symbol(s) | SExpr::QuotedSymbol(s)
            if matches!(s.as_str(), "Float16" | "Float32" | "Float64" | "Float128") =>
        {
            Ok(Sort::Fp(match s.as_str() {
                "Float16" => Format::F16,
                "Float32" => Format::F32,
                "Float64" => Format::F64,
                _ => Format::F128,
            }))
        }
        SExpr::List(items) => match items.first().and_then(SExpr::symbol) {
            Some("_") if items.get(1).and_then(SExpr::symbol) == Some("FloatingPoint") => {
                Ok(Sort::Fp(format_of(&items[2..])?))
            }
            Some("_") if items.get(1).and_then(SExpr::symbol) == Some("BitVec") => {
                let w = numeral(items.get(2).ok_or("BitVec needs a width")?)?;
                check_width(w)?;
                Ok(Sort::BitVec(w))
            }
            Some("Array") => {
                let (Some(Sort::BitVec(index)), Some(Sort::BitVec(value))) =
                    (items.get(1).map(parse_sort).transpose()?, items.get(2).map(parse_sort).transpose()?)
                else {
                    return Err("arrays map bit-vectors to bit-vectors".into());
                };
                if index > 64 {
                    return Err("array index sorts are at most 64 bits wide".into());
                }
                Ok(Sort::Array { index, value })
            }
            _ => Err(format!("unsupported sort {e:?}")),
        },
        other => Err(format!("unsupported sort {other:?}")),
    }
}

/// Runs a whole script with `config`; returns the responses and every `check-sat` result.
pub fn run_script(script: &str, config: Config) -> Result<(String, Vec<SolveResult>), String> {
    let mut driver = Driver::new(config);
    let mut out = Vec::new();
    driver.run(script, &mut out)?;
    Ok((String::from_utf8_lossy(&out).into_owned(), std::mem::take(&mut driver.results)))
}
