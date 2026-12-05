//! QF_FP against Z3: constant folding of every operator in every rounding mode, and
//! random formulas over Float16/Float32/Float64 variables (answers, and our models
//! replayed in Z3). Needs the z3 executable (or `SAT_SMT_Z3`).

use sat_smt::smtlib::run_script;
use sat_smt::{Config, SolveResult};
use sat_testkit::Rng;
use std::io::Write as _;

fn z3() -> String {
    std::env::var("SAT_SMT_Z3").unwrap_or_else(|_| "z3".into())
}

fn cases(default: usize) -> usize {
    std::env::var("SAT_SMT_Z3_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Z3's answers to `scripts` (one `check-sat` each), in parallel chunks.
fn z3_answers(scripts: &[String], timeout_ms: u64) -> Vec<String> {
    let chunks: Vec<String> = scripts
        .chunks(scripts.len().div_ceil(12).max(1))
        .map(|c| c.iter().map(|s| format!("{s}(reset)\n")).collect())
        .collect();
    let outputs: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .iter()
            .map(|chunk| {
                scope.spawn(move || {
                    let mut child = std::process::Command::new(z3())
                        .args(["-in", "-smt2", &format!("-t:{timeout_ms}")])
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .spawn()
                        .expect("start z3");
                    child.stdin.take().expect("stdin").write_all(chunk.as_bytes()).expect("write");
                    String::from_utf8_lossy(&child.wait_with_output().expect("z3 output").stdout).into_owned()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("z3 thread")).collect()
    });
    let answers: Vec<String> = outputs
        .iter()
        .flat_map(|o| {
            o.lines()
                .filter(|l| matches!(*l, "sat" | "unsat" | "unknown" | "timeout"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(answers.len(), scripts.len(), "{}", outputs.join("\n"));
    answers
}

#[derive(Clone, Copy)]
struct Fmt {
    eb: u32,
    sb: u32,
}

const FORMATS: [Fmt; 3] = [Fmt { eb: 5, sb: 11 }, Fmt { eb: 8, sb: 24 }, Fmt { eb: 11, sb: 53 }];

impl Fmt {
    fn sort(self) -> String {
        format!("(_ FloatingPoint {} {})", self.eb, self.sb)
    }
}

const MODES: [&str; 5] = ["RNE", "RNA", "RTP", "RTN", "RTZ"];

fn bits(rng: &mut Rng, n: u32) -> String {
    (0..n).map(|_| if rng.below(2) == 1 { '1' } else { '0' }).collect()
}

/// A constant: special values and encodings biased toward small and boundary exponents.
fn constant(rng: &mut Rng, f: Fmt) -> String {
    let (eb, sb) = (f.eb, f.sb);
    let field = |e: u64| -> String { (0..eb).rev().map(|i| if e >> i & 1 == 1 { '1' } else { '0' }).collect() };
    let sign = bits(rng, 1);
    match rng.below(10) {
        0 => format!("(_ {} {eb} {sb})", ["+zero", "-zero", "+oo", "-oo", "NaN"][rng.below(5) as usize]),
        // Subnormal, least normal and largest finite exponents.
        1 => format!("(fp #b{sign} #b{} #b{})", field(0), bits(rng, sb - 1)),
        2 => format!("(fp #b{sign} #b{} #b{})", field(1), bits(rng, sb - 1)),
        3 => format!("(fp #b{sign} #b{} #b{})", field((1 << eb) - 2), bits(rng, sb - 1)),
        // Near 1.0 with few fraction bits set: ties, carries and cancellation.
        4 | 5 => {
            let bias = (1u64 << (eb - 1)) - 1;
            let e = bias + rng.below(9) - 4;
            let low = (sb - 1).min(5);
            let frac = format!("{}{}", "0".repeat((sb - 1 - low) as usize), bits(rng, low));
            format!("(fp #b{sign} #b{} #b{frac})", field(e))
        }
        _ => format!("(fp #b{sign} #b{} #b{})", bits(rng, eb), bits(rng, sb - 1)),
    }
}

struct Gen<'r> {
    rng: &'r mut Rng,
    /// Variables per format index, and whether a rounding-mode variable exists.
    vars: Vec<Vec<String>>,
    rm_var: bool,
    bv: Vec<(String, u32)>,
}

impl Gen<'_> {
    fn rm(&mut self) -> String {
        if self.rm_var && self.rng.below(3) == 0 { "r".into() } else { MODES[self.rng.below(5) as usize].into() }
    }

    fn fp(&mut self, k: usize, depth: u32) -> String {
        let f = FORMATS[k];
        if depth == 0 || self.rng.below(4) == 0 {
            return if !self.vars[k].is_empty() && self.rng.below(3) != 0 {
                self.vars[k][self.rng.below(self.vars[k].len() as u64) as usize].clone()
            } else {
                constant(self.rng, f)
            };
        }
        let d = depth - 1;
        match self.rng.below(16) {
            0..=3 => {
                let op = ["fp.add", "fp.sub", "fp.mul", "fp.div"][self.rng.below(4) as usize];
                let rm = self.rm();
                format!("({op} {rm} {} {})", self.fp(k, d), self.fp(k, d))
            }
            4 => {
                let rm = self.rm();
                format!("(fp.fma {rm} {} {} {})", self.fp(k, d), self.fp(k, d), self.fp(k, d))
            }
            5 => {
                let op = ["fp.sqrt", "fp.roundToIntegral"][self.rng.below(2) as usize];
                let rm = self.rm();
                format!("({op} {rm} {})", self.fp(k, d))
            }
            6 => format!("({} {})", ["fp.abs", "fp.neg"][self.rng.below(2) as usize], self.fp(k, d)),
            7 => format!("({} {} {})", ["fp.min", "fp.max"][self.rng.below(2) as usize], self.fp(k, d), self.fp(k, d)),
            8 => {
                let other = self.rng.below(FORMATS.len() as u64) as usize;
                let rm = self.rm();
                format!("((_ to_fp {} {}) {rm} {})", f.eb, f.sb, self.fp(other, d))
            }
            9 if !self.bv.is_empty() => {
                let (b, _) = self.bv[self.rng.below(self.bv.len() as u64) as usize].clone();
                let op = ["to_fp", "to_fp_unsigned"][self.rng.below(2) as usize];
                let rm = self.rm();
                format!("((_ {op} {} {}) {rm} {b})", f.eb, f.sb)
            }
            10 => format!("(ite {} {} {})", self.atom(d), self.fp(k, d), self.fp(k, d)),
            _ => self.fp(k, d),
        }
    }

    fn atom(&mut self, depth: u32) -> String {
        let k = self.rng.below(FORMATS.len() as u64) as usize;
        match self.rng.below(12) {
            0..=4 => {
                let op = ["fp.eq", "fp.lt", "fp.leq", "fp.gt", "fp.geq"][self.rng.below(5) as usize];
                format!("({op} {} {})", self.fp(k, depth), self.fp(k, depth))
            }
            5 | 6 => format!("(= {} {})", self.fp(k, depth), self.fp(k, depth)),
            7 | 8 => {
                let op = [
                    "fp.isNormal",
                    "fp.isSubnormal",
                    "fp.isZero",
                    "fp.isInfinite",
                    "fp.isNaN",
                    "fp.isNegative",
                    "fp.isPositive",
                ][self.rng.below(7) as usize];
                format!("({op} {})", self.fp(k, depth))
            }
            9 => {
                let w = [8, 16, 32][self.rng.below(3) as usize];
                let op = ["fp.to_ubv", "fp.to_sbv"][self.rng.below(2) as usize];
                let rm = self.rm();
                let c = format!("#b{}", bits(self.rng, w));
                format!("(= ((_ {op} {w}) {rm} {}) {c})", self.fp(k, depth))
            }
            10 => {
                let f = FORMATS[k];
                format!("(= (fp.to_ieee_bv {}) #b{})", self.fp(k, depth), bits(self.rng, f.eb + f.sb))
            }
            _ => format!("(not {})", self.atom(depth.saturating_sub(1))),
        }
    }
}

fn declarations(g: &Gen) -> String {
    let mut s = String::new();
    for (k, names) in g.vars.iter().enumerate() {
        for n in names {
            s.push_str(&format!("(declare-const {n} {})\n", FORMATS[k].sort()));
        }
    }
    if g.rm_var {
        s.push_str("(declare-const r RoundingMode)\n");
    }
    for (b, w) in &g.bv {
        s.push_str(&format!("(declare-const {b} (_ BitVec {w}))\n"));
    }
    s
}

fn solver_config() -> Config {
    Config { tick_limit: Some(300_000_000), ..Config::default() }
}

/// Constant expressions folded by the reference evaluator equal Z3's values: each case
/// asserts that the folded constant differs from the expression, which Z3 refutes.
#[test]
#[ignore = "needs the z3 executable (or SAT_SMT_Z3)"]
fn folded_constants_agree_with_z3() {
    let mut rng = Rng::new(0x00f1_0a7e);
    let mut scripts = Vec::new();
    for _ in 0..cases(3000) {
        let mut g = Gen { rng: &mut rng, vars: vec![Vec::new(); 3], rm_var: false, bv: Vec::new() };
        let k = g.rng.below(3) as usize;
        let e = g.fp(k, 2);
        let f = FORMATS[k];
        // Unspecified results make a closed expression a function of free choices.
        if ["fp.to_ubv", "fp.to_sbv", "fp.to_ieee_bv", "fp.min", "fp.max"].iter().any(|op| e.contains(op)) {
            continue;
        }
        // Our value of the closed expression.
        let probe = format!("(set-logic QF_FP)\n(check-sat)\n(get-value ({e}))\n");
        let (out, _) = run_script(&probe, Config::default()).unwrap_or_else(|err| panic!("{err}\n{probe}"));
        let value = out.lines().skip(1).collect::<Vec<_>>().join(" ");
        let Some((_, v)) = parse_pairs(&value).into_iter().next() else {
            panic!("unexpected get-value output {out:?} for {e}");
        };
        let v = v.as_str();
        scripts.push(format!(
            "(set-logic QF_FP)\n(declare-const out {})\n(assert (= out {e}))\n(assert (not (= out {v})))\n(check-sat)\n",
            f.sort()
        ));
    }
    let answers = z3_answers(&scripts, 20_000);
    let mut checked = 0;
    for (script, want) in scripts.iter().zip(&answers) {
        match want.as_str() {
            "unsat" => checked += 1,
            "sat" => panic!("z3 disagrees with the folded value:\n{script}"),
            _ => {}
        }
    }
    eprintln!("folded values agree with z3 on {checked}/{} closed expressions", scripts.len());
    assert!(checked >= scripts.len() * 9 / 10, "{checked}/{}", scripts.len());
}

/// Random QF_FP formulas: our answers agree with Z3's, and Z3 accepts our models.
#[test]
#[ignore = "needs the z3 executable (or SAT_SMT_Z3)"]
fn random_qf_fp_agrees_with_z3() {
    let mut rng = Rng::new(0x00f1_0a7f);
    let mut scripts = Vec::new();
    let mut decls_of = Vec::new();
    let mut names_of = Vec::new();
    for case in 0..cases(600) {
        // Mostly Float16 and Float32; Float64 in a few cases.
        let wide = case % 8 == 0;
        let vars = vec![
            vec!["h0".into(), "h1".into()],
            vec!["s0".into(), "s1".into()],
            if wide { vec!["d0".into()] } else { Vec::new() },
        ];
        let mut g = Gen { rng: &mut rng, vars, rm_var: case % 3 == 0, bv: vec![("b".into(), 16)] };
        let atoms: Vec<String> = (0..1 + g.rng.below(3)).map(|_| g.atom(2)).collect();
        let decls = declarations(&g);
        let body: String = atoms.iter().map(|a| format!("(assert {a})\n")).collect();
        let mut names: Vec<String> = g.vars.iter().flatten().cloned().collect();
        if g.rm_var {
            names.push("r".into());
        }
        names.push("b".into());
        scripts.push(format!("(set-logic QF_BVFP)\n{decls}{body}(check-sat)\n"));
        decls_of.push((decls, body));
        names_of.push(names);
    }
    let answers = z3_answers(&scripts, 10_000);
    let (mut decided, mut replays) = (0, Vec::new());
    for (i, (script, want)) in scripts.iter().zip(&answers).enumerate() {
        let (_, results) = run_script(script, solver_config()).unwrap_or_else(|e| panic!("{e}\n{script}"));
        let got = match results.first() {
            Some(SolveResult::Sat(_)) => "sat",
            Some(SolveResult::Unsat(_)) => "unsat",
            _ => "unknown",
        };
        if got == "sat" {
            // Replay our model in Z3.
            let probe = format!("{script}(get-value ({}))\n", names_of[i].join(" "));
            let (out, _) = run_script(&probe, solver_config()).unwrap_or_else(|e| panic!("{e}\n{script}"));
            let values = out.lines().skip(1).collect::<Vec<_>>().join(" ");
            let (decls, body) = &decls_of[i];
            let mut replay = format!("(set-logic QF_BVFP)\n{decls}{body}");
            for pair in parse_pairs(&values) {
                replay.push_str(&format!("(assert (= {} {}))\n", pair.0, pair.1));
            }
            replay.push_str("(check-sat)\n");
            replays.push((i, replay));
        }
        if !matches!(want.as_str(), "sat" | "unsat") || got == "unknown" {
            continue;
        }
        assert_eq!(got, want, "case {i} disagrees with z3:\n{script}");
        decided += 1;
    }
    let replay_scripts: Vec<String> = replays.iter().map(|(_, s)| s.clone()).collect();
    let replay_answers = z3_answers(&replay_scripts, 10_000);
    let mut accepted = 0;
    for ((i, replay), answer) in replays.iter().zip(&replay_answers) {
        match answer.as_str() {
            "sat" => accepted += 1,
            // Unspecified results (min/max zeros, out-of-range conversions, NaN encodings)
            // are functions Z3 may interpret differently from our model's choice; a replay
            // fixing only the variables still has those choices free.
            "unsat" => panic!("z3 rejects our model of case {i}:\n{replay}"),
            _ => {}
        }
    }
    eprintln!(
        "sat-smt agrees with z3 on {decided}/{} random QF_FP scripts; z3 accepts {accepted}/{} of our models",
        scripts.len(),
        replays.len()
    );
    assert!(decided >= scripts.len() * 8 / 10, "{decided}/{}", scripts.len());
}

/// `((name value) (name value) ...)` from a get-value answer.
fn parse_pairs(text: &str) -> Vec<(String, String)> {
    let inner = text.trim().strip_prefix('(').and_then(|t| t.strip_suffix(')')).unwrap_or("");
    let mut pairs = Vec::new();
    let (mut depth, mut start) = (0, None);
    for (i, c) in inner.char_indices() {
        match c {
            '(' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            ')' => {
                depth -= 1;
                if depth == 0
                    && let Some(s) = start.take()
                    && let Some(pair) = split_top(&inner[s + 1..i])
                {
                    pairs.push(pair);
                }
            }
            _ => {}
        }
    }
    pairs
}

/// The two top-level elements of `a b`, either of which may be a list.
fn split_top(text: &str) -> Option<(String, String)> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ' ' if depth == 0 => return Some((text[..i].to_owned(), text[i + 1..].trim().to_owned())),
            _ => {}
        }
    }
    None
}
