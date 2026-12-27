use sat_smt::{Config, Endian, Format, RomTable, SolveResult, Solver, Sort, Term, UnsatCert};

fn probe() -> Solver {
    Solver::with_config(Config { tick_limit: Some(0), exhaustive_limit: 0, ..Config::default() })
}

fn assert_eq_word(s: &mut Solver, expr: Term, value: u64) -> Term {
    let width = s.width(expr);
    let value = s.bv_u64(value, width);
    let eq = s.eq(expr, value);
    s.assert(eq);
    eq
}

fn checked_sat(s: &Solver, result: &SolveResult, assumptions: &[Term]) {
    let model = result.model().unwrap_or_else(|| panic!("expected SAT, got {result:?}"));
    for &root in s.assertions().iter().chain(assumptions) {
        assert_eq!(model.eval(s.terms(), root).as_bool(), Some(true), "root {root:?}");
    }
}

fn probe_sat(s: &mut Solver, assumptions: &[Term]) -> SolveResult {
    let sat = s.stats().prop_sat;
    let calls = s.stats().sat_calls;
    let result = s.check_sat_assuming(assumptions);
    checked_sat(s, &result, assumptions);
    assert_eq!(s.stats().prop_sat, sat + 1);
    assert_eq!(s.stats().sat_calls, calls);
    result
}

#[test]
fn modular_multiplication_at_32_and_64_bits() {
    for w in [32, 64] {
        for k in [0x9e37_79b9, 0x4abc_de12] {
            let mut s = probe();
            let x = s.declare_bv("x", w);
            let factor = s.bv_u64(k, w);
            let p = s.bvmul(x, factor);
            assert_eq_word(&mut s, p, k * 0x102_0305);
            probe_sat(&mut s, &[]);
            assert!(s.stats().prop_steps > 0);
        }
        // Both factors free: a zero assignment has no single-operand inverse.
        let mut s = probe();
        let (x, y) = (s.declare_bv("x", w), s.declare_bv("y", w));
        let two = s.bv_u64(2, w);
        let gx = s.bvult(two, x);
        let gy = s.bvult(two, y);
        s.assert(gx);
        s.assert(gy);
        let p = s.bvmul(x, y);
        assert_eq_word(&mut s, p, 0xabad_1dea5);
        probe_sat(&mut s, &[]);
    }
}

#[test]
fn quotients_and_remainders_in_both_operand_positions() {
    for w in [32, 64] {
        type Op = fn(&mut sat_smt::Terms, Term, Term) -> Term;
        let terms = [
            (sat_smt::Terms::bvudiv as Op, 13, 144, false),
            (sat_smt::Terms::bvudiv as Op, 0x0fed_cba9, 3, true),
            (sat_smt::Terms::bvurem as Op, 901, 650, false),
            (sat_smt::Terms::bvurem as Op, 0x0abc_def2, 0x122, true),
            (sat_smt::Terms::bvsdiv as Op, 197, (-12_i64) as u64, false),
            (sat_smt::Terms::bvsdiv as Op, 67, (-13_i64) as u64, true),
            (sat_smt::Terms::bvsrem as Op, 13, (-7_i64) as u64, false),
            (sat_smt::Terms::bvsrem as Op, (-44_i64) as u64, (-7_i64) as u64, true),
            (sat_smt::Terms::bvsmod as Op, (-44_i64) as u64, 7, true),
        ];
        for (op, k, goal, flip) in terms {
            let mut s = probe();
            let x = s.declare_bv("x", w);
            let k = s.bv_u64(k, w);
            let (a, b) = if flip { (k, x) } else { (x, k) };
            let e = op(s.terms_mut(), a, b);
            assert_eq_word(&mut s, e, goal);
            probe_sat(&mut s, &[]);
        }
    }
}

#[test]
fn nested_chain_and_recovered_variable_validate() {
    let mut s = probe();
    let (x, y) = (s.declare_bv("x", 64), s.declare_bv("y", 64));
    let key = s.bv_u64(0xfaf0, 64);
    let sum = s.bvadd(x, key);
    let quotient = s.bvudiv(sum, y);
    let factor = s.bv_u64(3, 64);
    let product = s.bvmul(quotient, factor);
    let upper = s.bv_u64(500, 64);
    let ten = s.bv_u64(10, 64);
    let lo = s.bvult(ten, y);
    let hi = s.bvult(y, upper);
    s.assert(lo);
    s.assert(hi);
    assert_eq_word(&mut s, product, 1011);
    probe_sat(&mut s, &[]);
    assert!(s.stats().eliminated > 0);
}

#[test]
fn rom_inverse_uses_only_valid_addresses() {
    let mut s = probe();
    let base = 0xfeff_0000_u64;
    let bytes = (0..128).map(|i| (i * 13 + 19) as u8).collect::<Vec<_>>();
    let goal = u64::from(bytes[85]);
    let rom = s.add_rom(RomTable::new(base, bytes));
    let x = s.declare_bv("address", 32);
    let read = s.rom_read(rom, x, 1, Endian::Little);
    assert_eq_word(&mut s, read, goal);
    let lower = s.bv_u64(base + 20, 32);
    let in_domain = s.bvule(lower, x);
    s.assert(in_domain);
    let res = probe_sat(&mut s, &[]);
    assert_eq!(res.model().unwrap().eval_bv(&s, x).unwrap().to_u64(), Some(base + 85));
}

#[test]
fn rom_inverse_finds_wrapped_reads() {
    let mut s = probe();
    let rom = s.add_rom(RomTable::new(0, vec![0x21, 0x88]));
    let x = s.declare_bv("address", 32);
    let read = s.rom_read(rom, x, 2, Endian::Little);
    assert_eq_word(&mut s, read, 0x2100);
    let res = probe_sat(&mut s, &[]);
    assert_eq!(res.model().unwrap().eval_bv(&s, x).unwrap().to_u64(), Some(u32::MAX.into()));
}

#[test]
fn floating_point_classification_and_equality() {
    let mut s = probe();
    let f = Format::F32;
    let x = s.declare("x", Sort::Fp(f));
    let y = s.declare("y", Sort::Fp(f));
    let inf = s.fp_is_infinite(x);
    let negative = s.fp_is_negative(x);
    let same = s.fp_eq(x, y);
    s.assert(inf);
    s.assert(negative);
    s.assert(same);
    probe_sat(&mut s, &[]);
}

#[test]
fn exhausted_probe_does_not_decide_unsat() {
    // Leave the conflicting modular equations for the probe, not the bridge.
    let mut s = Solver::with_config(Config { linear: None, exhaustive_limit: 0, prop_steps: 7, ..Config::default() });
    let x = s.declare_bv("x", 32);
    let k = s.bv_u64(0x10203, 32);
    let p = s.bvmul(x, k);
    assert_eq_word(&mut s, p, 17);
    assert_eq_word(&mut s, p, 19);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!((s.stats().prop_runs, s.stats().prop_steps, s.stats().prop_sat), (1, 7, 0));
    assert!(s.stats().sat_calls > 0);
}

#[test]
fn unsupported_and_exhaustive_queries_bypass_probe() {
    let mut s = Solver::new();
    let a = s.declare_array("a", 32, 32);
    let x = s.declare_bv("x", 32);
    let read = s.select(a, x);
    assert_eq_word(&mut s, read, 17);
    let result = s.check_sat();
    checked_sat(&s, &result, &[]);
    assert_eq!(s.stats().prop_runs, 0);
    assert!(s.stats().sat_calls > 0);

    // Isolate exhaustive evaluation from the closed modular solver.
    let mut s = Solver::with_config(Config { linear: None, ..Config::default() });
    let x = s.declare_bv("x", 8);
    let k = s.bv_u64(3, 8);
    let p = s.bvmul(x, k);
    assert_eq_word(&mut s, p, 29);
    let result = s.check_sat();
    checked_sat(&s, &result, &[]);
    assert_eq!(s.stats().prop_runs, 0);
    assert_eq!(s.stats().exhaustive_checks, 1);
}

#[test]
fn deterministic_incremental_results_stats_and_models() {
    let sequence = || {
        let mut s = probe();
        let (x, y) = (s.declare_bv("x", 32), s.declare_bv("y", 32));
        let three = s.bv_u64(3, 32);
        let p = s.bvmul(x, three);
        let z = s.bvadd(p, y);
        assert_eq_word(&mut s, z, 0x1234_5678);
        let q = s.bvudiv(y, three);
        let goal = s.bv_u64(17, 32);
        let assumption = s.eq(q, goal);
        let mut outcomes = Vec::new();
        for step in 0..3 {
            if step == 1 {
                s.push();
                assert_eq_word(&mut s, p, 0x1234_5644);
            } else if step == 2 {
                s.pop(1);
            }
            let r = probe_sat(&mut s, &[assumption]);
            let m = r.model().unwrap();
            outcomes.push((r.status(), m.eval_bv(&s, x), m.eval_bv(&s, y), format!("{:?}", s.stats())));
        }
        outcomes
    };
    assert_eq!(sequence(), sequence());
}
