//! Wave S1 integration tests: compositional Boolean obligation simplification,
//! borrowed `ModelEvaluator` memo reuse, and deterministic `CheckTelemetry`.

use sat_smt::{CheckTelemetry, Config, Reason, SolveResult, Solver, Sort, Term, UnsatCert};

const CRC32C_POLY: u32 = 0x82f6_3b78;

fn zero_gate_solver() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, gate_limit: 0, ..Config::default() })
}

fn engine_solver() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() })
}

fn assert_model_satisfies(s: &Solver, result: &SolveResult, formula: &[Term]) {
    let SolveResult::Sat(model) = result else {
        panic!("expected Sat, got {result:?}");
    };
    let mut ev = model.evaluator(s.terms());
    for &t in formula {
        assert_eq!(ev.eval_bool(t), Some(true), "model violated original term {t:?}");
    }
}

fn crc32c_concrete(mut crc: u32, data: u64, width: u32, poly: u32) -> u32 {
    for k in 0..width {
        let mix = (crc ^ ((data >> k) as u32)) & 1;
        crc >>= 1;
        if mix != 0 {
            crc ^= poly;
        }
    }
    crc
}

fn crc32c_linear_map(s: &mut Solver, crc: Term, data: Term, data_width: u32, poly: u32) -> Term {
    let total = 32 + data_width;
    let mut masks = [0u128; 32];
    for pos in 0..total {
        let out = if pos < 32 {
            crc32c_concrete(1u32 << pos, 0, data_width, poly)
        } else {
            crc32c_concrete(0, 1u64 << (pos - 32), data_width, poly)
        };
        for (bit, slot) in masks.iter_mut().enumerate() {
            if (out >> bit) & 1 != 0 {
                *slot |= 1u128 << pos;
            }
        }
    }
    let mut inputs = Vec::with_capacity(total as usize);
    for i in 0..32 {
        inputs.push(s.extract(crc, i, i));
    }
    for i in 0..data_width {
        inputs.push(s.extract(data, i, i));
    }
    let mut out_bits = Vec::with_capacity(32);
    for mask in masks {
        let mut layer = Vec::new();
        for pos in 0..total {
            if (mask >> pos) & 1 != 0 {
                layer.push(inputs[pos as usize]);
            }
        }
        let bit = if layer.is_empty() {
            s.bv_zero(1)
        } else {
            while layer.len() > 1 {
                let mut next = Vec::with_capacity(layer.len().div_ceil(2));
                for pair in layer.chunks(2) {
                    if pair.len() == 2 {
                        next.push(s.bvxor(pair[0], pair[1]));
                    } else {
                        next.push(pair[0]);
                    }
                }
                layer = next;
            }
            layer[0]
        };
        out_bits.push(bit);
    }
    let mut acc = out_bits[31];
    for &b in out_bits[..31].iter().rev() {
        acc = s.concat(acc, b);
    }
    acc
}

fn crc32c_lifted_extract_ite(s: &mut Solver, crc: Term, data: Term, data_width: u32, poly: u32) -> Term {
    let poly_t = s.bv_u64(u64::from(poly), 32);
    let one_bv1 = s.bv_u64(1, 1);
    let one_32 = s.bv_u64(1, 32);
    let mut acc = crc;
    for k in 0..data_width {
        let dbit = s.extract(data, k, k);
        let dbit_z = s.zext(dbit, 31);
        let mixed = s.bvxor(acc, dbit_z);
        let lsb = s.extract(mixed, 0, 0);
        let cond = s.eq(lsb, one_bv1);
        let shifted = s.bvlshr(acc, one_32);
        let xored = s.bvxor(shifted, poly_t);
        acc = s.ite(cond, xored, shifted);
    }
    acc
}

fn modular_add_identity(s: &mut Solver, x: Term, y: Term, width: u32) -> (Term, Term) {
    let xy_xor = s.bvxor(x, y);
    let xy_and = s.bvand(x, y);
    let two = s.bv_u64(2, width);
    let two_and = s.bvmul(two, xy_and);
    let lhs = s.bvadd(xy_xor, two_and);
    let rhs = s.bvadd(x, y);
    (lhs, rhs)
}

fn clmul_const_shift_xor(s: &mut Solver, a: Term, key: u64, width: u32) -> Term {
    let mut acc = s.bv_zero(width);
    for i in 0..width {
        if (key >> i) & 1 != 0 {
            let sh = s.bv_u64(u64::from(i), width);
            let shifted = s.bvshl(a, sh);
            acc = s.bvxor(acc, shifted);
        }
    }
    acc
}

fn clmul_const_ite(s: &mut Solver, a: Term, key: u64, width: u32) -> Term {
    let zero = s.bv_zero(width);
    let one1 = s.bv_u64(1, 1);
    let mut acc = zero;
    for i in (0..width).rev() {
        let bit = s.extract(a, i, i);
        let cond = s.eq(bit, one1);
        let k_shifted = s.bv_u64(key.wrapping_shl(i), width);
        let term = s.ite(cond, k_shifted, zero);
        acc = s.bvxor(acc, term);
    }
    acc
}

fn telemetry_assert_zero_gate_unsat(t: &CheckTelemetry) {
    assert_eq!(t.fresh_gates, 0, "expected 0 fresh gates, got {t:?}");
    assert_eq!(t.cdcl_calls, 0, "expected 0 CDCL calls, got {t:?}");
    assert_eq!(t.cdcl_ticks, 0, "expected 0 CDCL ticks, got {t:?}");
}

#[test]
fn zero_gate_mixed_modular_and_crc32c_miter() {
    let mut s = zero_gate_solver();
    let x = s.declare_bv("x", 32);
    let y = s.declare_bv("y", 32);
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);

    let limit = s.bv_u64(0x1000_0000, 32);
    let dom_x = s.bvult(x, limit);
    let dom_y = s.bvult(y, limit);
    let domain = s.and2(dom_x, dom_y);

    let (mod_l, mod_r) = modular_add_identity(&mut s, x, y, 32);
    let eq_mod = s.eq(mod_l, mod_r);
    let neq_mod = s.not(eq_mod);

    let gf2_l = crc32c_lifted_extract_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let gf2_r = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY);
    let eq_gf2 = s.eq(gf2_l, gf2_r);
    let neq_gf2 = s.not(eq_gf2);

    let bad = s.or2(neq_mod, neq_gf2);
    let miter = s.and2(domain, bad);
    s.assert(miter);

    let res = s.check_sat();
    let t = s.last_check_telemetry();
    assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "got {res:?}, telemetry={t:?}");
    telemetry_assert_zero_gate_unsat(t);
    assert!(t.affine_proved >= 1, "expected affine proof: {t:?}");
    assert!(t.gf2_proved >= 1, "expected gf2 proof: {t:?}");
    assert!(t.obligation_rewrites >= 3, "expected rewrites: {t:?}");
    assert_eq!(t.word_program_ops, 0);
    assert_eq!(t.exhaustive_points, 0);
    assert!(!t.family_active);
    assert!(t.active_terms > 0 && t.active_terms <= t.historical_terms);
    assert_eq!(s.telemetry(), t);
}

#[test]
fn zero_gate_mixed_modular_and_pclmulqdq_miter() {
    let mut s = zero_gate_solver();
    let x = s.declare_bv("x", 16);
    let y = s.declare_bv("y", 16);
    let a = s.declare_bv("a", 16);

    let (mod_l, mod_r) = modular_add_identity(&mut s, x, y, 16);
    let eq_mod = s.eq(mod_l, mod_r);
    let neq_mod = s.not(eq_mod);

    let key = 0x573b_u64;
    let gf2_l = clmul_const_shift_xor(&mut s, a, key, 16);
    let gf2_r = clmul_const_ite(&mut s, a, key, 16);
    let eq_gf2 = s.eq(gf2_l, gf2_r);
    let neq_gf2 = s.not(eq_gf2);

    let bad = s.or2(neq_mod, neq_gf2);
    s.assert(bad);

    let res = s.check_sat();
    let t = s.last_check_telemetry();
    assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "got {res:?}, telemetry={t:?}");
    telemetry_assert_zero_gate_unsat(t);
    assert!(t.affine_proved >= 1, "{t:?}");
    assert!(t.gf2_proved >= 1, "{t:?}");
}

#[test]
fn zero_gate_guarded_ite_branches_combine_modular_and_gf2() {
    // Boolean ITE with negated modular and GF(2) leaves.
    let mut s = zero_gate_solver();
    let guard = s.declare_bool("guard");
    let x = s.declare_bv("x", 32);
    let y = s.declare_bv("y", 32);
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);

    let (mod_l, mod_r) = modular_add_identity(&mut s, x, y, 32);
    let eq_mod = s.eq(mod_l, mod_r);
    let neq_mod = s.not(eq_mod);

    let gf2_l = crc32c_lifted_extract_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let gf2_r = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY);
    let eq_gf2 = s.eq(gf2_l, gf2_r);
    let neq_gf2 = s.not(eq_gf2);

    let bool_ite = s.ite(guard, neq_mod, neq_gf2);
    s.assert(bool_ite);

    let res = s.check_sat();
    let t = s.last_check_telemetry();
    assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "got {res:?}, telemetry={t:?}");
    telemetry_assert_zero_gate_unsat(t);
    assert!(t.affine_proved >= 1, "{t:?}");
    assert!(t.gf2_proved >= 1, "{t:?}");

    // Matching-condition BV ITE combining a modular branch and a GF(2) branch.
    let mut s2 = zero_gate_solver();
    let g2 = s2.declare_bool("g2");
    let x2 = s2.declare_bv("x2", 32);
    let y2 = s2.declare_bv("y2", 32);
    let crc2 = s2.declare_bv("crc2", 32);
    let data2 = s2.declare_bv("data2", 8);

    let (m_l, m_r) = modular_add_identity(&mut s2, x2, y2, 32);
    let g_l = crc32c_lifted_extract_ite(&mut s2, crc2, data2, 8, CRC32C_POLY);
    let g_r = crc32c_linear_map(&mut s2, crc2, data2, 8, CRC32C_POLY);
    let lhs = s2.ite(g2, m_l, g_l);
    let rhs = s2.ite(g2, m_r, g_r);
    let eq_ite = s2.eq(lhs, rhs);
    let neq_ite = s2.not(eq_ite);
    s2.assert(neq_ite);

    let res2 = s2.check_sat();
    assert!(matches!(res2, SolveResult::Unsat(UnsatCert::SmtUnsat)), "got {res2:?}");
    let t2 = s2.last_check_telemetry();
    telemetry_assert_zero_gate_unsat(t2);
    assert!(t2.affine_proved >= 1, "{t2:?}");
    assert!(t2.gf2_proved >= 1, "{t2:?}");
}

#[test]
fn mixed_miter_drops_proven_arms_and_solves_residual() {
    let build_mixed = |residual_unsat: bool| -> (Solver, Vec<Term>, u64) {
        let mut s = engine_solver();
        let x = s.declare_bv("x", 32);
        let y = s.declare_bv("y", 32);
        let crc = s.declare_bv("crc", 32);
        let data = s.declare_bv("data", 8);
        let r = s.declare_bv("r", 32);

        let limit = s.bv_u64(0x1000_0000, 32);
        let dom = s.bvult(r, limit);
        let (mod_l, mod_r) = modular_add_identity(&mut s, x, y, 32);
        let eq_mod = s.eq(mod_l, mod_r);
        let neq_mod = s.not(eq_mod);
        let gf2_l = crc32c_lifted_extract_ite(&mut s, crc, data, 8, CRC32C_POLY);
        let gf2_r = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY);
        let eq_gf2 = s.eq(gf2_l, gf2_r);
        let neq_gf2 = s.not(eq_gf2);

        let target = s.bv_u64(if residual_unsat { 0x2000_0000 } else { 0x0012_3456 }, 32);
        let residual = s.eq(r, target);
        let dis = s.or(&[neq_mod, neq_gf2, residual]);
        let orig = vec![dom, dis];
        for &t in &orig {
            s.assert(t);
        }

        // Baseline: same shape with unprovable nonlinear/CRC arms so nothing drops.
        let mut base = engine_solver();
        let bx = base.declare_bv("x", 32);
        let by = base.declare_bv("y", 32);
        let bcrc = base.declare_bv("crc", 32);
        let bdata = base.declare_bv("data", 8);
        let br = base.declare_bv("r", 32);
        let blimit = base.bv_u64(0x1000_0000, 32);
        let bdom = base.bvult(br, blimit);
        let bmod = base.bvmul(bx, by);
        let bmod_eq = base.eq(bmod, bx);
        let bneq_mod = base.not(bmod_eq);
        let bgf2_l = crc32c_lifted_extract_ite(&mut base, bcrc, bdata, 8, CRC32C_POLY);
        let bgf2_r = crc32c_linear_map(&mut base, by, bdata, 8, CRC32C_POLY);
        let bgf2_eq = base.eq(bgf2_l, bgf2_r);
        let bneq_gf2 = base.not(bgf2_eq);
        let btgt = base.bv_u64(if residual_unsat { 0x2000_0000 } else { 0x0012_3456 }, 32);
        let bres_arm = base.eq(br, btgt);
        let bdis = base.or(&[bneq_mod, bneq_gf2, bres_arm]);
        base.assert(bdom);
        base.assert(bdis);
        let _ = base.check_sat();
        let base_gates = base.last_check_telemetry().fresh_gates;
        (s, orig, base_gates)
    };

    let (mut sat_s, sat_orig, sat_base_gates) = build_mixed(false);
    let sat_res = sat_s.check_sat();
    assert_model_satisfies(&sat_s, &sat_res, &sat_orig);
    let sat_t = sat_s.last_check_telemetry();
    assert!(sat_t.affine_proved >= 1, "{sat_t:?}");
    assert!(sat_t.gf2_proved >= 1, "{sat_t:?}");
    assert!(
        sat_t.fresh_gates < sat_base_gates,
        "expected fewer gates after dropping proven arms: {} vs baseline {}",
        sat_t.fresh_gates,
        sat_base_gates
    );
    println!(
        "[s1-mixed-sat] gates={} baseline_gates={} affine_proved={} gf2_proved={} rewrites={}",
        sat_t.fresh_gates, sat_base_gates, sat_t.affine_proved, sat_t.gf2_proved, sat_t.obligation_rewrites
    );

    let (mut unsat_s, _unsat_orig, unsat_base_gates) = build_mixed(true);
    let unsat_res = unsat_s.check_sat();
    assert!(matches!(unsat_res, SolveResult::Unsat(_)), "got {unsat_res:?}");
    let unsat_t = unsat_s.last_check_telemetry();
    assert!(unsat_t.affine_proved >= 1, "{unsat_t:?}");
    assert!(unsat_t.gf2_proved >= 1, "{unsat_t:?}");
    assert!(
        unsat_t.fresh_gates < unsat_base_gates,
        "expected fewer gates on UNSAT residual: {} vs baseline {}",
        unsat_t.fresh_gates,
        unsat_base_gates
    );
}

#[test]
fn mutant_single_bit_flips_are_sat_with_valid_models() {
    // 1) Flip constant bit in modular arm: (x^y) + 2*(x&y) == x + y + 1.
    let mut s = engine_solver();
    let x = s.declare_bv("x", 32);
    let y = s.declare_bv("y", 32);
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let (mod_l, mod_r) = modular_add_identity(&mut s, x, y, 32);
    let one = s.bv_u64(1, 32);
    let mod_r_mut = s.bvadd(mod_r, one);
    let eq_mod = s.eq(mod_l, mod_r_mut);
    let neq_mod = s.not(eq_mod);
    let gf2_l = crc32c_lifted_extract_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let gf2_r = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY);
    let eq_gf2 = s.eq(gf2_l, gf2_r);
    let neq_gf2 = s.not(eq_gf2);
    let bad = s.or2(neq_mod, neq_gf2);
    s.assert(bad);
    let res = s.check_sat();
    assert_model_satisfies(&s, &res, &[bad]);

    // 2) Flip polynomial LSB in CRC32C arm.
    let mut s2 = engine_solver();
    let x2 = s2.declare_bv("x", 32);
    let y2 = s2.declare_bv("y", 32);
    let crc2 = s2.declare_bv("crc", 32);
    let data2 = s2.declare_bv("data", 8);
    let (mod_l2, mod_r2) = modular_add_identity(&mut s2, x2, y2, 32);
    let eq_mod2 = s2.eq(mod_l2, mod_r2);
    let neq_mod2 = s2.not(eq_mod2);
    let gf2_l2 = crc32c_lifted_extract_ite(&mut s2, crc2, data2, 8, CRC32C_POLY ^ 1);
    let gf2_r2 = crc32c_linear_map(&mut s2, crc2, data2, 8, CRC32C_POLY);
    let eq_gf2_2 = s2.eq(gf2_l2, gf2_r2);
    let neq_gf2_2 = s2.not(eq_gf2_2);
    let bad2 = s2.or2(neq_mod2, neq_gf2_2);
    s2.assert(bad2);
    let res2 = s2.check_sat();
    assert_model_satisfies(&s2, &res2, &[bad2]);

    // 3) Flip constant key bit in PCLMULQDQ arm.
    let mut s3 = engine_solver();
    let a = s3.declare_bv("a", 16);
    let cl_l = clmul_const_shift_xor(&mut s3, a, 0x573b, 16);
    let cl_r = clmul_const_ite(&mut s3, a, 0x573a, 16);
    let eq_cl = s3.eq(cl_l, cl_r);
    let neq_cl = s3.not(eq_cl);
    s3.assert(neq_cl);
    let res3 = s3.check_sat();
    assert_model_satisfies(&s3, &res3, &[neq_cl]);
}

#[test]
fn no_self_anchoring_and_no_disjunct_anchor_leak() {
    // Self-anchoring regression on eq(a, b) and a | b.
    let mut s = engine_solver();
    let a = s.declare_bv("a", 16);
    let b = s.declare_bv("b", 16);
    let c = s.declare_bv("c", 16);
    let a_plus_c = s.bvadd(a, c);
    let eq_ac_b = s.eq(a_plus_c, b);
    s.assert(eq_ac_b);
    let neq_ac_b = s.not(eq_ac_b);
    assert!(matches!(s.check_sat_assuming(&[neq_ac_b]), SolveResult::Unsat(_)));
    let seven = s.bv_u64(7, 16);
    let a7 = s.eq(a, seven);
    let nine = s.bv_u64(9, 16);
    let b9 = s.eq(b, nine);
    let sat = s.check_sat_assuming(&[a7, b9]);
    assert_model_satisfies(&s, &sat, &[eq_ac_b, a7, b9]);
    let res_check = s.check_sat_assuming(&[a7]);
    assert_model_satisfies(&s, &res_check, &[eq_ac_b, a7]);
    let c_zero = s.bv_u64(0, 16);
    let c0 = s.eq(c, c_zero);
    let b_eq_7 = s.eq(b, seven);
    let b_neq_7 = s.not(b_eq_7);
    assert!(matches!(s.check_sat_assuming(&[a7, c0, b_neq_7]), SolveResult::Unsat(_)));

    let mut sb = engine_solver();
    let p = sb.declare_bool("p");
    let q = sb.declare_bool("q");
    let pq = sb.or2(p, q);
    sb.assert(pq);
    let np = sb.not(p);
    let nq = sb.not(q);
    assert!(matches!(sb.check_sat_assuming(&[np, nq]), SolveResult::Unsat(_)));
    let sat_pq = sb.check_sat_assuming(&[np]);
    assert_model_satisfies(&sb, &sat_pq, &[pq, np]);

    // Disjunct anchor leak regression: (a == b) | (f(a) != f(b)).
    let mut sd = engine_solver();
    let u = sd.declare_bv("u", 8);
    let v = sd.declare_bv("v", 8);
    let f = sd.declare_fun("f", &[Sort::BitVec(8)], Sort::BitVec(8));
    let fu = sd.apply(f, &[u]);
    let fv = sd.apply(f, &[v]);
    let eq_uv = sd.eq(u, v);
    let neq_uv = sd.not(eq_uv);
    let eq_f = sd.eq(fu, fv);
    let neq_f = sd.not(eq_f);
    let disj = sd.or2(eq_uv, neq_f);
    sd.assert(disj);

    // Must be UNSAT when u != v and f(u) == f(v).
    assert!(matches!(sd.check_sat_assuming(&[neq_uv, eq_f]), SolveResult::Unsat(_)));
    // Must be SAT when u != v and f(u) != f(v) (right disjunct must NOT be dropped).
    let sat_right = sd.check_sat_assuming(&[neq_uv, neq_f]);
    assert_model_satisfies(&sd, &sat_right, &[disj, neq_uv, neq_f]);
    // Must be SAT when u == v and f(u) == f(v), and UNSAT when u == v and f(u) != f(v).
    let sat_left = sd.check_sat_assuming(&[eq_uv, eq_f]);
    assert_model_satisfies(&sd, &sat_left, &[disj, eq_uv, eq_f]);
    assert!(matches!(sd.check_sat_assuming(&[eq_uv, neq_f]), SolveResult::Unsat(_)));
    // Same checks in family mode, plus family-mode self-anchoring check.
    sd.begin_family();
    assert!(matches!(sd.check_sat_assuming(&[neq_uv, eq_f]), SolveResult::Unsat(_)));
    let fam_right = sd.check_sat_assuming(&[neq_uv, neq_f]);
    assert_model_satisfies(&sd, &fam_right, &[disj, neq_uv, neq_f]);
    let fam_left = sd.check_sat_assuming(&[eq_uv, eq_f]);
    assert_model_satisfies(&sd, &fam_left, &[disj, eq_uv, eq_f]);
    assert!(matches!(sd.check_sat_assuming(&[eq_uv, neq_f]), SolveResult::Unsat(_)));
    sd.end_family();

    s.begin_family();
    assert!(matches!(s.check_sat_assuming(&[neq_ac_b]), SolveResult::Unsat(_)));
    let fam_ac_sat = s.check_sat_assuming(&[a7, c0]);
    assert_model_satisfies(&s, &fam_ac_sat, &[eq_ac_b, a7, c0]);
    assert!(matches!(s.check_sat_assuming(&[a7, c0, b_neq_7]), SolveResult::Unsat(_)));
    s.end_family();
}

#[test]
fn budget_cap_exceeded_falls_back_cleanly() {
    let build_deep_dag = |solver: &mut Solver| -> (Term, Term) {
        let mut acc = solver.declare_bool("b0");
        let mut last = acc;
        for i in 1..4_200 {
            let v = solver.declare_bool(&format!("b{i}"));
            last = v;
            let pair = solver.xor(acc, v);
            acc = if i % 2 == 0 { solver.or2(pair, v) } else { solver.and2(pair, acc) };
        }
        (acc, last)
    };

    // 1a) SAT cap-exceeded fallback: `acc | free` with `acc` exceeding DEFAULT_MAX_NODES.
    let mut s_sat = engine_solver();
    let (acc_sat, _last_sat) = build_deep_dag(&mut s_sat);
    let free = s_sat.declare_bool("free");
    let root_sat = s_sat.or2(acc_sat, free);
    s_sat.assert(root_sat);
    let res_sat = s_sat.check_sat();
    let t_sat = s_sat.last_check_telemetry();
    assert!(t_sat.obligation_budget_exits >= 1, "expected obligation budget exit: {t_sat:?}");
    assert_model_satisfies(&s_sat, &res_sat, &[root_sat]);

    // 1b) UNSAT/fresh comparison on `acc & last` and `acc & last & !last`.
    let mut s = engine_solver();
    let (acc, last_true) = build_deep_dag(&mut s);
    let root = s.and2(acc, last_true);
    s.assert(root);
    let res = s.check_sat();
    let t = s.last_check_telemetry();
    assert!(t.obligation_budget_exits >= 1, "expected obligation budget exit: {t:?}");

    let mut fresh_root = engine_solver();
    let (f_acc, f_last) = build_deep_dag(&mut fresh_root);
    let f_root = fresh_root.and2(f_acc, f_last);
    fresh_root.assert(f_root);
    let fresh_res = fresh_root.check_sat();
    assert_eq!(outcome_of(&res), outcome_of(&fresh_res));
    if matches!(res, SolveResult::Sat(_)) {
        assert_model_satisfies(&s, &res, &[root]);
    } else {
        assert!(matches!(res, SolveResult::Unsat(_)), "unexpected {res:?}");
    }

    let not_last = s.not(last_true);
    let res_unsat = s.check_sat_assuming(&[not_last]);
    let mut fresh_unsat = engine_solver();
    let (fu_acc, fu_last) = build_deep_dag(&mut fresh_unsat);
    let fu_root = fresh_unsat.and2(fu_acc, fu_last);
    let fu_not_last = fresh_unsat.not(fu_last);
    fresh_unsat.assert(fu_root);
    let fresh_unsat_res = fresh_unsat.check_sat_assuming(&[fu_not_last]);
    assert!(matches!(res_unsat, SolveResult::Unsat(_)), "got {res_unsat:?}");
    assert_eq!(outcome_of(&res_unsat), outcome_of(&fresh_unsat_res));

    // 2) Exceed affine fuel (128) on a long modular XOR/add chain while staying valid.
    let mut sa = engine_solver();
    let mut chain = sa.declare_bv("c0", 16);
    let mut sum = chain;
    for i in 1..100 {
        let v = sa.declare_bv(&format!("c{i}"), 16);
        chain = sa.bvxor(chain, v);
        sum = sa.bvadd(sum, v);
    }
    let zero16 = sa.bv_u64(0, 16);
    let rhs = sa.bvadd(sum, zero16);
    let eq_chain = sa.eq(chain, rhs);
    let neq_chain = sa.not(eq_chain);
    sa.assert(neq_chain);
    let resa = sa.check_sat();
    let ta = sa.last_check_telemetry();
    assert!(ta.affine_cap_exits >= 1, "expected affine cap exit: {ta:?}");
    assert_model_satisfies(&sa, &resa, &[neq_chain]);

    // 3) Exceed GF(2) node/work limit on a wide multi-bit XOR/ITE tree.
    let mut sg = Solver::with_config(Config {
        // This tests the obligation cap, not the larger system normalizer.
        linear: None,
        exhaustive_limit: 0,
        prop_steps: 0,
        gate_limit: 0,
        eliminate_unconstrained: false,
        ..Config::default()
    });
    let base_vars: Vec<Term> = (0..260).map(|i| sg.declare_bv(&format!("g{i}"), 1)).collect();
    let mut parity = base_vars[0];
    for &v in &base_vars[1..] {
        parity = sg.bvxor(parity, v);
    }
    let other = sg.declare_bv("other", 1);
    let eq_g = sg.eq(parity, other);
    sg.assert(eq_g);
    let resg = sg.check_sat();
    let tg = sg.last_check_telemetry();
    assert!(tg.gf2_cap_exits >= 1, "expected gf2 cap exit: {tg:?}");
    assert!(matches!(resg, SolveResult::Unknown(Reason::GateLimit | Reason::TickLimit)), "got {resg:?}");
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Sat,
    Unsat,
    Unknown,
}

fn outcome_of(r: &SolveResult) -> Outcome {
    match r {
        SolveResult::Sat(_) => Outcome::Sat,
        SolveResult::Unsat(_) => Outcome::Unsat,
        SolveResult::Unknown(_) => Outcome::Unknown,
    }
}

#[derive(Clone)]
struct StreamStep {
    kind: &'static str,
    outcome: Outcome,
    fresh_gates: u64,
    cdcl_calls: u64,
    rewrites: u64,
    affine_proved: u64,
    gf2_proved: u64,
    ob_budget_exits: u64,
    family_active: bool,
    active_selects: usize,
    historical_selects: usize,
    active_uapps: usize,
    historical_uapps: usize,
}

#[test]
fn hundred_step_incremental_and_family_stream_matches_fresh_solver() {
    fn build_handles(s: &mut Solver) -> (Term, Term, Term, Term, Term, Term, Term, Term, Term, Term) {
        let x = s.declare_bv("x", 16);
        let y = s.declare_bv("y", 16);
        let crc = s.declare_bv("crc", 32);
        let data = s.declare_bv("data", 8);
        let p = s.declare_bool("p");
        let q = s.declare_bool("q");
        let arr = s.declare_array("arr", 8, 8);
        let f = s.declare_fun("f", &[Sort::BitVec(16)], Sort::BitVec(16));
        let idx = s.extract(x, 7, 0);
        let sel = s.select(arr, idx);
        let fx = s.apply(f, &[x]);
        (x, y, crc, data, p, q, sel, fx, idx, arr)
    }

    let mut persist = engine_solver();
    let mut family = engine_solver();
    let (px, py, pcrc, pdata, pp, pq, psel, pfx, _pidx, _parr) = build_handles(&mut persist);
    let (fx, fy, fcrc, fdata, fp, fq, fsel, ffx, _fidx, _farr) = build_handles(&mut family);

    let mk_step = |s: &mut Solver,
                   x: Term,
                   y: Term,
                   crc: Term,
                   data: Term,
                   p: Term,
                   q: Term,
                   sel: Term,
                   fx: Term,
                   step: usize|
     -> Vec<Term> {
        let (ml, mr) = modular_add_identity(s, x, y, 16);
        let eq_mod = s.eq(ml, mr);
        let neq_mod = s.not(eq_mod);
        let gl = crc32c_lifted_extract_ite(s, crc, data, 8, CRC32C_POLY);
        let gr = crc32c_linear_map(s, crc, data, 8, CRC32C_POLY);
        let eq_gf2 = s.eq(gl, gr);
        let neq_gf2 = s.not(eq_gf2);
        let k = s.bv_u64((step as u64 * 7 + 3) & 0xff, 8);
        let sel_eq = s.eq(sel, k);
        let f_target = s.bv_u64((step as u64 * 19 + 1) & 0xffff, 16);
        let fx_eq = s.eq(fx, f_target);
        match step % 5 {
            0 => vec![s.or(&[neq_mod, neq_gf2, sel_eq]), p],
            1 => {
                let np = s.not(p);
                vec![s.or2(neq_mod, neq_gf2), np]
            }
            2 => {
                let nq = s.not(q);
                vec![s.ite(q, neq_mod, fx_eq), nq]
            }
            3 => vec![s.ite(p, neq_gf2, fx_eq), q],
            _ => {
                let mut acc = s.xor(p, q);
                let limit = if step % 20 == 4 { 4_200 } else { 8 };
                for i in 0..limit {
                    let b = s.declare_bool(&format!("s{step}_{i}"));
                    acc = if i % 2 == 0 { s.or2(acc, b) } else { s.and2(acc, b) };
                }
                vec![acc, s.or2(neq_mod, p)]
            }
        }
    };

    let base_p = {
        let lim = persist.bv_u64(0x8000, 16);
        persist.bvult(px, lim)
    };
    let base_f = {
        let lim = family.bv_u64(0x8000, 16);
        family.bvult(fx, lim)
    };
    persist.assert(base_p);
    family.assert(base_f);
    family.begin_family();

    let mut fresh_sum = CheckTelemetry::default();
    let mut persist_steps = Vec::with_capacity(100);
    let mut family_steps = Vec::with_capacity(100);
    let mut tick_unknowns = 0usize;
    let mut cap_exits_seen = 0usize;

    for step in 0..100 {
        let use_push = step % 10 == 1;
        if use_push {
            persist.push();
            let flag = if (step / 10) % 2 == 0 { pp } else { pq };
            persist.assert(flag);
        }
        if step == 50 {
            family.end_family();
            family.begin_family();
        }
        let p_assump = mk_step(&mut persist, px, py, pcrc, pdata, pp, pq, psel, pfx, step);
        let f_assump = mk_step(&mut family, fx, fy, fcrc, fdata, fp, fq, fsel, ffx, step);

        // Inject deterministic Unknown budget hits on steps 17 and 57.
        let hit_tick_limit = step == 17 || step == 57;
        if hit_tick_limit {
            persist.set_tick_limit(Some(0));
            family.set_tick_limit(Some(0));
        }

        let p_res = persist.check_sat_assuming(&p_assump);
        let f_res = family.check_sat_assuming(&f_assump);
        let pt = persist.last_check_telemetry().clone();
        let ft = family.last_check_telemetry().clone();
        assert!(!pt.family_active);
        assert!(ft.family_active);
        if pt.obligation_budget_exits > 0 || ft.obligation_budget_exits > 0 {
            cap_exits_seen += 1;
        }

        // Fresh solver Oracle for the exact active formula of this step.
        let mut fresh = engine_solver();
        let (rx, ry, rcrc, rdata, rp, rq, rsel, rfx, _ridx, _rarr) = build_handles(&mut fresh);
        let rlim = fresh.bv_u64(0x8000, 16);
        let rbase = fresh.bvult(rx, rlim);
        fresh.assert(rbase);
        let r_assump = mk_step(&mut fresh, rx, ry, rcrc, rdata, rp, rq, rsel, rfx, step);
        if hit_tick_limit {
            fresh.set_tick_limit(Some(0));
        }
        let r_res = fresh.check_sat_assuming(&r_assump);

        if hit_tick_limit {
            assert!(
                matches!(p_res, SolveResult::Unknown(Reason::TickLimit)),
                "step {step} expected persist Unknown(TickLimit), got {p_res:?}"
            );
            assert!(
                matches!(f_res, SolveResult::Unknown(Reason::TickLimit)),
                "step {step} expected family Unknown(TickLimit), got {f_res:?}"
            );
            assert!(
                matches!(r_res, SolveResult::Unknown(Reason::TickLimit)),
                "step {step} expected fresh Unknown(TickLimit), got {r_res:?}"
            );
            tick_unknowns += 1;
        } else {
            assert!(!matches!(p_res, SolveResult::Unknown(_)), "unexpected persist Unknown at step {step}: {p_res:?}");
            assert!(!matches!(f_res, SolveResult::Unknown(_)), "unexpected family Unknown at step {step}: {f_res:?}");
            assert!(!matches!(r_res, SolveResult::Unknown(_)), "unexpected fresh Unknown at step {step}: {r_res:?}");
        }

        // Compare family vs fresh (exact same active base + assumptions).
        if !hit_tick_limit {
            assert_eq!(outcome_of(&f_res), outcome_of(&r_res), "step {step} family vs fresh mismatch");
            if matches!(f_res, SolveResult::Sat(_)) {
                let mut f_orig = vec![base_f];
                f_orig.extend_from_slice(&f_assump);
                assert_model_satisfies(&family, &f_res, &f_orig);
            }
        }
        // Compare persist vs fresh (when no extra pushed assertion is active).
        if !use_push && !hit_tick_limit {
            assert_eq!(outcome_of(&p_res), outcome_of(&r_res), "step {step} persist vs fresh mismatch");
            if matches!(p_res, SolveResult::Sat(_)) {
                let mut p_orig = vec![base_p];
                p_orig.extend_from_slice(&p_assump);
                assert_model_satisfies(&persist, &p_res, &p_orig);
            }
        } else if use_push && !hit_tick_limit {
            let mut p_fresh = engine_solver();
            let (ux, uy, ucrc, udata, up, uq, usel, ufx, _uidx, _uarr) = build_handles(&mut p_fresh);
            let ulim = p_fresh.bv_u64(0x8000, 16);
            let ubase = p_fresh.bvult(ux, ulim);
            p_fresh.assert(ubase);
            let uflag = if (step / 10) % 2 == 0 { up } else { uq };
            p_fresh.assert(uflag);
            let u_assump = mk_step(&mut p_fresh, ux, uy, ucrc, udata, up, uq, usel, ufx, step);
            let u_res = p_fresh.check_sat_assuming(&u_assump);
            assert_eq!(outcome_of(&p_res), outcome_of(&u_res), "step {step} pushed persist vs fresh mismatch");
            if matches!(p_res, SolveResult::Sat(_)) {
                let mut p_orig = persist.assertions().to_vec();
                p_orig.extend_from_slice(&p_assump);
                assert_model_satisfies(&persist, &p_res, &p_orig);
            }
        }

        // Unrestricted retry immediately after each injected TickLimit must agree with fresh.
        let (mut p_extra, mut f_extra) = (CheckTelemetry::default(), CheckTelemetry::default());
        if hit_tick_limit {
            persist.set_tick_limit(None);
            family.set_tick_limit(None);
            fresh.set_tick_limit(None);
            let p_retry = persist.check_sat_assuming(&p_assump);
            let f_retry = family.check_sat_assuming(&f_assump);
            let r_retry = fresh.check_sat_assuming(&r_assump);
            p_extra = persist.last_check_telemetry().clone();
            f_extra = family.last_check_telemetry().clone();
            assert!(!matches!(p_retry, SolveResult::Unknown(_)), "step {step} persist retry Unknown: {p_retry:?}");
            assert!(!matches!(f_retry, SolveResult::Unknown(_)), "step {step} family retry Unknown: {f_retry:?}");
            assert!(!matches!(r_retry, SolveResult::Unknown(_)), "step {step} fresh retry Unknown: {r_retry:?}");
            assert_eq!(outcome_of(&p_retry), outcome_of(&r_retry), "step {step} persist retry mismatch");
            assert_eq!(outcome_of(&f_retry), outcome_of(&r_retry), "step {step} family retry mismatch");
            if matches!(p_retry, SolveResult::Sat(_)) {
                let mut p_orig = vec![base_p];
                p_orig.extend_from_slice(&p_assump);
                assert_model_satisfies(&persist, &p_retry, &p_orig);
            }
            if matches!(f_retry, SolveResult::Sat(_)) {
                let mut f_orig = vec![base_f];
                f_orig.extend_from_slice(&f_assump);
                assert_model_satisfies(&family, &f_retry, &f_orig);
            }
        }

        let rt = fresh.telemetry();
        fresh_sum.fresh_gates += rt.fresh_gates;
        fresh_sum.cdcl_calls += rt.cdcl_calls;
        fresh_sum.cdcl_ticks += rt.cdcl_ticks;
        fresh_sum.obligation_rewrites += rt.obligation_rewrites;
        fresh_sum.affine_proved += rt.affine_proved;
        fresh_sum.gf2_proved += rt.gf2_proved;
        fresh_sum.obligation_budget_exits += rt.obligation_budget_exits;

        if use_push {
            persist.pop(1);
        }

        persist_steps.push(StreamStep {
            kind: if use_push { "push" } else { "ord" },
            outcome: outcome_of(&p_res),
            fresh_gates: pt.fresh_gates + p_extra.fresh_gates,
            cdcl_calls: pt.cdcl_calls + p_extra.cdcl_calls,
            rewrites: pt.obligation_rewrites + p_extra.obligation_rewrites,
            affine_proved: pt.affine_proved + p_extra.affine_proved,
            gf2_proved: pt.gf2_proved + p_extra.gf2_proved,
            ob_budget_exits: pt.obligation_budget_exits + p_extra.obligation_budget_exits,
            family_active: pt.family_active,
            active_selects: pt.active_selects,
            historical_selects: pt.historical_selects,
            active_uapps: pt.active_uapps,
            historical_uapps: pt.historical_uapps,
        });
        family_steps.push(StreamStep {
            kind: "fam",
            outcome: outcome_of(&f_res),
            fresh_gates: ft.fresh_gates + f_extra.fresh_gates,
            cdcl_calls: ft.cdcl_calls + f_extra.cdcl_calls,
            rewrites: ft.obligation_rewrites + f_extra.obligation_rewrites,
            affine_proved: ft.affine_proved + f_extra.affine_proved,
            gf2_proved: ft.gf2_proved + f_extra.gf2_proved,
            ob_budget_exits: ft.obligation_budget_exits + f_extra.obligation_budget_exits,
            family_active: ft.family_active,
            active_selects: ft.active_selects,
            historical_selects: ft.historical_selects,
            active_uapps: ft.active_uapps,
            historical_uapps: ft.historical_uapps,
        });
    }

    assert_eq!(persist_steps.len(), 100);
    assert_eq!(family_steps.len(), 100);
    assert!(cap_exits_seen >= 1, "expected cap exits in 100-step stream");
    assert_eq!(tick_unknowns, 2, "expected exact TickLimit hits on steps 17 and 57");
    assert!(persist_steps.iter().any(|s| s.kind == "push" && s.outcome == Outcome::Unsat));
    assert!(family_steps.iter().all(|s| s.family_active));
    assert!(
        family_steps.iter().any(|s| s.historical_selects >= s.active_selects && s.historical_uapps >= s.active_uapps)
    );

    let p_tot = persist.telemetry();
    let f_tot = family.telemetry();
    assert_eq!(p_tot.fresh_gates, persist_steps.iter().map(|s| s.fresh_gates).sum::<u64>());
    assert_eq!(p_tot.cdcl_calls, persist_steps.iter().map(|s| s.cdcl_calls).sum::<u64>());
    assert_eq!(p_tot.obligation_rewrites, persist_steps.iter().map(|s| s.rewrites).sum::<u64>());
    assert_eq!(p_tot.affine_proved, persist_steps.iter().map(|s| s.affine_proved).sum::<u64>());
    assert_eq!(p_tot.gf2_proved, persist_steps.iter().map(|s| s.gf2_proved).sum::<u64>());
    assert_eq!(p_tot.obligation_budget_exits, persist_steps.iter().map(|s| s.ob_budget_exits).sum::<u64>());
    assert_eq!(f_tot.fresh_gates, family_steps.iter().map(|s| s.fresh_gates).sum::<u64>());
    assert_eq!(f_tot.cdcl_calls, family_steps.iter().map(|s| s.cdcl_calls).sum::<u64>());

    println!(
        "[s1-100step] mode=fresh   gates={} cdcl={} ticks={} rewrites={} affine_proved={} gf2_proved={} ob_cap_exits={}",
        fresh_sum.fresh_gates,
        fresh_sum.cdcl_calls,
        fresh_sum.cdcl_ticks,
        fresh_sum.obligation_rewrites,
        fresh_sum.affine_proved,
        fresh_sum.gf2_proved,
        fresh_sum.obligation_budget_exits
    );
    println!(
        "[s1-100step] mode=persist gates={} cdcl={} ticks={} rewrites={} affine_proved={} gf2_proved={} ob_cap_exits={} hist_terms={} hist_sel={} hist_uapp={}",
        p_tot.fresh_gates,
        p_tot.cdcl_calls,
        p_tot.cdcl_ticks,
        p_tot.obligation_rewrites,
        p_tot.affine_proved,
        p_tot.gf2_proved,
        p_tot.obligation_budget_exits,
        p_tot.historical_terms,
        p_tot.historical_selects,
        p_tot.historical_uapps
    );
    println!(
        "[s1-100step] mode=family  gates={} cdcl={} ticks={} rewrites={} affine_proved={} gf2_proved={} ob_cap_exits={} hist_terms={} hist_sel={} hist_uapp={}",
        f_tot.fresh_gates,
        f_tot.cdcl_calls,
        f_tot.cdcl_ticks,
        f_tot.obligation_rewrites,
        f_tot.affine_proved,
        f_tot.gf2_proved,
        f_tot.obligation_budget_exits,
        f_tot.historical_terms,
        f_tot.historical_selects,
        f_tot.historical_uapps
    );
}

#[test]
fn shared_model_evaluator_parity_and_memo_hits() {
    let mut s = engine_solver();
    let x = s.declare_bv("x", 32);
    let y = s.declare_bv("y", 32);
    let z = s.declare_bv("z", 32);
    let g = s.declare_bool("g");

    let mut cur = s.bvadd(x, y);
    let mut bv_terms = Vec::with_capacity(256);
    let mut bool_terms = Vec::with_capacity(256);
    for i in 0..256u64 {
        let c = s.bv_u64(i * 17 + 5, 32);
        let next = match i % 4 {
            0 => s.bvxor(cur, c),
            1 => s.bvadd(cur, z),
            2 => {
                let nc = s.bvnot(c);
                s.bvand(cur, nc)
            }
            _ => {
                let diff = s.bvsub(cur, z);
                s.ite(g, cur, diff)
            }
        };
        let half = s.extract(next, 15, 0);
        let ref_half = s.bv_u64((i * 31) & 0xffff, 16);
        let eq = s.eq(half, ref_half);
        let lt = s.bvult(next, c);
        let b_term = if i % 2 == 0 {
            s.or2(eq, lt)
        } else {
            let neq = s.not(eq);
            s.and2(neq, g)
        };
        bool_terms.push(b_term);
        bv_terms.push(next);
        cur = next;
    }
    let lim = s.bv_u64(0x1234_5678, 32);
    let c0 = s.bvult(x, lim);
    let c1 = s.eq(y, z);
    s.assert(c0);
    s.assert(c1);
    let res = s.check_sat();
    let SolveResult::Sat(model) = res else {
        panic!("expected Sat, got {res:?}");
    };

    let mut ev = model.evaluator(s.terms());
    let batch_bools = ev.eval_many_bool(bool_terms.iter().copied());
    for (&t, &got) in bool_terms.iter().zip(&batch_bools) {
        let expected = model.eval_bool(s.terms(), t);
        assert_eq!(got, expected);
    }
    for &t in &bv_terms {
        let got = ev.eval_bv(t);
        let expected = model.eval_bv(s.terms(), t);
        assert_eq!(got, expected);
    }
    let stats = ev.stats();
    let mut naive_visits = 0u64;
    for &t in bool_terms.iter().chain(&bv_terms) {
        naive_visits += s.terms().topological(&[t]).len() as u64;
    }
    println!(
        "[s1-model-eval] terms={} visits={} memo_hits={} naive_visits={}",
        bool_terms.len() + bv_terms.len(),
        stats.visits,
        stats.memo_hits,
        naive_visits
    );
    assert!(stats.memo_hits > 0, "expected positive memo hits: {stats:?}");
    assert!(
        stats.visits < naive_visits,
        "expected fewer visits than individual eval: {} vs {}",
        stats.visits,
        naive_visits
    );
}

#[test]
fn bool_xor_simplified_by_gf2_at_zero_gates() {
    // 1) Zero-gate solver with exhaustive & prop disabled: `cancels` vanishes so `g`
    //    stays a 0-gate Sat residual (with 1 CDCL call solely to assign `g = true`;
    //    before the fix this hit `GateLimit`).
    let mut s = zero_gate_solver();
    let g = s.declare_bool("g");
    let p = s.declare_bool("p");
    let q = s.declare_bool("q");
    let qp = s.xor(q, p);
    let qqp = s.xor(q, qp);
    let cancels = s.xor(p, qqp);
    let root = s.or2(g, cancels);
    s.assert(root);

    let res = s.check_sat();
    assert_model_satisfies(&s, &res, &[root]);
    let t = s.last_check_telemetry();
    assert_eq!(t.fresh_gates, 0, "expected 0 fresh gates, got {t:?}");
    assert!(t.gf2_proved >= 1, "expected GF(2) to simplify Bool Xor: {t:?}");
    assert!(t.obligation_rewrites >= 2, "expected rewrites: {t:?}");

    // 2) With `not(g)` or exhaustive enabled (default), CDCL is never called at all.
    let ng = s.not(g);
    let unsat = s.check_sat_assuming(&[ng]);
    assert!(matches!(unsat, SolveResult::Unsat(UnsatCert::SmtUnsat)), "got {unsat:?}");
    let tu = s.last_check_telemetry();
    telemetry_assert_zero_gate_unsat(tu);
    assert!(tu.gf2_proved >= 1, "expected GF(2) proof: {tu:?}");

    let mut s_ex = Solver::with_config(Config { gate_limit: 0, prop_steps: 0, ..Config::default() });
    let ge = s_ex.declare_bool("g");
    let pe = s_ex.declare_bool("p");
    let qe = s_ex.declare_bool("q");
    let qpe = s_ex.xor(qe, pe);
    let qqpe = s_ex.xor(qe, qpe);
    let cancels_e = s_ex.xor(pe, qqpe);
    let root_e = s_ex.or2(ge, cancels_e);
    s_ex.assert(root_e);
    let res_e = s_ex.check_sat();
    assert_model_satisfies(&s_ex, &res_e, &[root_e]);
    let te = s_ex.last_check_telemetry();
    telemetry_assert_zero_gate_unsat(te);
    assert!(te.gf2_proved >= 1, "expected GF(2) to simplify Bool Xor: {te:?}");

    // 3) Contradiction at exact term limit must return Unsat without interning `false`.
    let mut s_lim = zero_gate_solver();
    let pl = s_lim.declare_bool("p");
    let ql = s_lim.declare_bool("q");
    let qpl = s_lim.xor(ql, pl);
    let qqpl = s_lim.xor(ql, qpl);
    let false_xor = s_lim.xor(pl, qqpl);
    s_lim.assert(false_xor);
    s_lim.config_mut().term_limit = s_lim.terms().len() as u64;
    let res_lim = s_lim.check_sat();
    assert!(matches!(res_lim, SolveResult::Unsat(UnsatCert::SmtUnsat)), "got {res_lim:?}");
    let t_lim = s_lim.last_check_telemetry();
    telemetry_assert_zero_gate_unsat(t_lim);
    assert_eq!(t_lim.obligation_budget_exits, 0, "expected 0 budget exits: {t_lim:?}");
    assert!(t_lim.gf2_proved >= 1, "expected GF(2) proof: {t_lim:?}");
}

#[test]
fn bool_ite_avoids_const_interning_and_classifies_via_gf2() {
    let false_pair = |s: &mut Solver, a: Term, b: Term| {
        let ab = s.xor(a, b);
        let bab = s.xor(b, ab);
        s.xor(a, bab)
    };

    // 1) `ite(F(p, q), r, F(u, v))` at exact `term_limit = terms.len()` returns Unsat
    //    without interning `tt`/`ff`.
    let mut s = zero_gate_solver();
    let p = s.declare_bool("p");
    let q = s.declare_bool("q");
    let r = s.declare_bool("r");
    let u = s.declare_bool("u");
    let v = s.declare_bool("v");
    let cond = false_pair(&mut s, p, q);
    let el = false_pair(&mut s, u, v);
    let ite = s.ite(cond, r, el);
    s.assert(ite);
    s.config_mut().term_limit = s.terms().len() as u64;

    let res = s.check_sat();
    assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "got {res:?}");
    let t = s.last_check_telemetry();
    telemetry_assert_zero_gate_unsat(t);
    assert_eq!(t.obligation_budget_exits, 0, "expected 0 budget exits: {t:?}");
    assert!(t.gf2_proved >= 2, "expected GF(2) proofs on cond and else branch: {t:?}");

    // 2) `g | ite(p, !x, x)` where `x = q ^ (q ^ p)` simplifies via GF(2) Bool ITE
    //    classification to `g` (`Sat` with 0 gates and `gf2_proved >= 1`).
    let mut s2 = zero_gate_solver();
    let g2 = s2.declare_bool("g");
    let p2 = s2.declare_bool("p");
    let q2 = s2.declare_bool("q");
    let qp2 = s2.xor(q2, p2);
    let x2 = s2.xor(q2, qp2);
    let nx2 = s2.not(x2);
    let ite2 = s2.ite(p2, nx2, x2);
    let root2 = s2.or2(g2, ite2);
    s2.assert(root2);

    let res2 = s2.check_sat();
    assert_model_satisfies(&s2, &res2, &[root2]);
    let t2 = s2.last_check_telemetry();
    assert_eq!(t2.fresh_gates, 0, "expected 0 fresh gates, got {t2:?}");
    assert!(t2.gf2_proved >= 1, "expected GF(2) proof on Bool ITE: {t2:?}");
}

#[test]
fn cached_family_telemetry_matches_fresh_and_preflight_term_limit_skips_scan() {
    let mut fam = engine_solver();
    let x = fam.declare_bv("x", 16);
    let arr = fam.declare_array("arr", 9, 8);
    let idx = fam.extract(x, 8, 0);
    let sel = fam.select(arr, idx);
    let lim = fam.bv_u64(0x100, 16);
    let base = fam.bvult(x, lim);
    let zero8 = fam.bv_zero(8);
    let sel_eq = fam.eq(sel, zero8);
    let sel_nz = fam.not(sel_eq);
    fam.assert(base);
    fam.assert(sel_nz);
    fam.begin_family();

    let ff = fam.ff();
    let _ = fam.check_sat_assuming(&[ff]);
    let ft_ff = fam.last_check_telemetry().clone();

    let mut fresh = engine_solver();
    let fx = fresh.declare_bv("x", 16);
    let farr = fresh.declare_array("arr", 9, 8);
    let fidx = fresh.extract(fx, 8, 0);
    let fsel = fresh.select(farr, fidx);
    let flim = fresh.bv_u64(0x100, 16);
    let fbase = fresh.bvult(fx, flim);
    let fzero8 = fresh.bv_zero(8);
    let fsel_eq = fresh.eq(fsel, fzero8);
    let fsel_nz = fresh.not(fsel_eq);
    fresh.assert(fbase);
    fresh.assert(fsel_nz);
    let fff = fresh.ff();
    let _ = fresh.check_sat_assuming(&[fff]);
    let rt_ff = fresh.last_check_telemetry().clone();

    assert_eq!(ft_ff.active_terms, rt_ff.active_terms);
    assert_eq!(ft_ff.active_selects, rt_ff.active_selects);
    assert_eq!(ft_ff.active_uapps, rt_ff.active_uapps);

    // Cached family check with a distinct probe term matches fresh counts.
    let extra = fam.declare_bool("extra");
    let fextra = fresh.declare_bool("extra");
    let _ = fam.check_sat_assuming(&[extra]);
    let _ = fresh.check_sat_assuming(&[fextra]);
    assert_eq!(fam.last_check_telemetry().active_terms, fresh.last_check_telemetry().active_terms);
    assert_eq!(fam.last_check_telemetry().active_selects, fresh.last_check_telemetry().active_selects);
    assert_eq!(fam.last_check_telemetry().active_uapps, fresh.last_check_telemetry().active_uapps);

    // Preflight TermLimit skips full DAG scan and reports active_* == 0.
    fam.config_mut().term_limit = 0;
    let over = fam.check_sat_assuming(&[extra]);
    assert!(matches!(over, SolveResult::Unknown(Reason::TermLimit)));
    let over_t = fam.last_check_telemetry();
    assert_eq!(over_t.active_terms, 0);
    assert_eq!(over_t.active_selects, 0);
    assert_eq!(over_t.active_uapps, 0);
    assert!(over_t.historical_terms > 0);
}

#[test]
fn generic_index_exclusions_counted_in_refinements_array() {
    let mut s = engine_solver();
    let a = s.declare_array("a", 9, 8);
    let b = s.declare_array("b", 9, 8);
    let i = s.declare_bv("i", 9);
    let v = s.declare_bv("v", 8);
    let w = s.bv_u64(0x5a, 8);
    let a1 = s.store(a, i, v);
    let b1 = s.store(b, i, w);
    let eq_ab = s.eq(a1, b1);
    let eq_vw = s.eq(v, w);
    let neq_vw = s.not(eq_vw);
    let bad = s.and2(eq_ab, neq_vw);
    s.assert(bad);

    let res = s.check_sat();
    assert!(matches!(res, SolveResult::Unsat(_)), "got {res:?}");
    let t = s.last_check_telemetry();
    let base_array_lemmas =
        s.stats().theory.row_lemmas + s.stats().theory.congruence_lemmas + s.stats().theory.extensionality_lemmas;
    assert!(
        t.refinements_array > base_array_lemmas,
        "expected generic-index exclusions counted in refinements_array: {} vs {base_array_lemmas}",
        t.refinements_array
    );
}
