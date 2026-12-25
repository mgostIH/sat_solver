//! Bounded GF(2) identity proving tests, including variable-seed reflected
//! CRC32C (Castagnoli, `0x82f6_3b78`) at zero Boolean gates.

use sat_smt::{BvVal, Config, Reason, SolveResult, Solver, Term, UnsatCert};
use std::time::Instant;

const CRC32C_POLY: u32 = 0x82f6_3b78;

fn zero_gate_solver() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, gate_limit: 0, ..Config::default() })
}

fn engine_solver() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() })
}

/// Plain concrete reference for reflected CRC32C update of `width` bits (LSB first).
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

/// Builds an independent linear bit map from basis evaluation of `crc32c_concrete`.
/// Bit positions `0..32` hold `crc`, and `32..32 + data_width` hold `data`.
fn crc32c_linear_map(s: &mut Solver, crc: Term, data: Term, data_width: u32, poly: u32, reverse_order: bool) -> Term {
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
    // Extract each input bit once (LSB-first or MSB-first to vary DAG shape).
    let mut inputs = Vec::with_capacity(total as usize);
    for i in 0..32 {
        inputs.push(s.extract(crc, i, i));
    }
    for i in 0..data_width {
        inputs.push(s.extract(data, i, i));
    }
    let mut out_bits = Vec::with_capacity(32);
    for mask in masks {
        let mut terms = Vec::new();
        for pos in 0..total {
            if (mask >> pos) & 1 != 0 {
                terms.push(inputs[pos as usize]);
            }
        }
        if reverse_order {
            terms.reverse();
        }
        let bit = if terms.is_empty() {
            s.bv_zero(1)
        } else {
            // Pairwise tree fold contrasts sharply with the sequential shift loop.
            let mut layer = terms;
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
    // Concat MSB down to LSB.
    let mut acc = out_bits[31];
    for &b in out_bits[..31].iter().rev() {
        acc = s.concat(acc, b);
    }
    acc
}

/// Bit-serial lifted recurrence using `ite(extract(acc, 0, 0) == 1, ...)`.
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

/// Byte-by-byte lifted x86 form with inverted `((acc & 1) == 0)` condition.
fn crc32c_lifted_byte_ite(s: &mut Solver, crc: Term, data: Term, data_width: u32, poly: u32) -> Term {
    assert_eq!(data_width % 8, 0);
    let poly_t = s.bv_u64(u64::from(poly), 32);
    let zero_32 = s.bv_zero(32);
    let one_32 = s.bv_u64(1, 32);
    let mut acc = crc;
    for byte_idx in 0..(data_width / 8) {
        let byte = s.extract(data, byte_idx * 8 + 7, byte_idx * 8);
        let byte_z = s.zext(byte, 24);
        acc = s.bvxor(acc, byte_z);
        for _ in 0..8 {
            let masked = s.bvand(acc, one_32);
            let is_zero = s.eq(masked, zero_32);
            let shifted = s.bvlshr(acc, one_32);
            let xored = s.bvxor(shifted, poly_t);
            acc = s.ite(is_zero, shifted, xored);
        }
    }
    acc
}

/// Branchless lifted x86 form: `(acc >> 1) ^ (-(acc & 1) & poly)`.
fn crc32c_lifted_branchless(s: &mut Solver, crc: Term, data: Term, data_width: u32, poly: u32) -> Term {
    let poly_t = s.bv_u64(u64::from(poly), 32);
    let one_32 = s.bv_u64(1, 32);
    let mut acc = crc;
    for byte_idx in 0..(data_width / 8) {
        let byte = s.extract(data, byte_idx * 8 + 7, byte_idx * 8);
        let byte_z = s.zext(byte, 24);
        acc = s.bvxor(acc, byte_z);
        for _ in 0..8 {
            let lsb = s.bvand(acc, one_32);
            let mask = s.bvneg(lsb);
            let tap = s.bvand(mask, poly_t);
            let shifted = s.bvlshr(acc, one_32);
            acc = s.bvxor(shifted, tap);
        }
    }
    acc
}

fn check_zero_gates(s: &mut Solver, a: Term, b: Term, label: &str) -> bool {
    let eq = s.eq(a, b);
    let bad = s.not(eq);
    let t0 = Instant::now();
    let res = s.check_sat_assuming(&[bad]);
    let elapsed = t0.elapsed();
    let st = s.stats();
    eprintln!(
        "[gf2] {label}: status={:?} gates={} sat_calls={} ticks={} elapsed={elapsed:?}",
        res.status(),
        st.gates,
        st.sat_calls,
        st.cdcl_ticks
    );
    matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)) && st.gates == 0 && st.sat_calls == 0 && st.cdcl_ticks == 0
}

fn prove_zero_gates(s: &mut Solver, a: Term, b: Term, label: &str) {
    assert!(check_zero_gates(s, a, b, label), "{label}: expected UNSAT at 0 gates, 0 sat_calls, 0 ticks");
}

#[test]
fn crc32c_standard_test_vector() {
    let mut crc = 0xffff_ffffu32;
    for &b in b"123456789" {
        crc = crc32c_concrete(crc, u64::from(b), 8, CRC32C_POLY);
    }
    crc ^= 0xffff_ffffu32;
    assert_eq!(crc, 0xe306_9283);
}

#[test]
fn crc32c_8_32_64_proved_at_zero_gates() {
    let mut failed = Vec::new();
    for width in [8u32, 32, 64] {
        let mut s = zero_gate_solver();
        let crc = s.declare_bv("crc", 32);
        let data = s.declare_bv("data", width);
        let reference = crc32c_linear_map(&mut s, crc, data, width, CRC32C_POLY, false);
        let extract_ite = crc32c_lifted_extract_ite(&mut s, crc, data, width, CRC32C_POLY);
        let label = format!("crc32c_{width}_extract_ite");
        if !check_zero_gates(&mut s, extract_ite, reference, &label) {
            failed.push(label);
        }

        let mut s = zero_gate_solver();
        let crc = s.declare_bv("crc", 32);
        let data = s.declare_bv("data", width);
        let reference = crc32c_linear_map(&mut s, crc, data, width, CRC32C_POLY, true);
        let byte_ite = crc32c_lifted_byte_ite(&mut s, crc, data, width, CRC32C_POLY);
        let label = format!("crc32c_{width}_byte_ite");
        if !check_zero_gates(&mut s, byte_ite, reference, &label) {
            failed.push(label);
        }

        let mut s = zero_gate_solver();
        let crc = s.declare_bv("crc", 32);
        let data = s.declare_bv("data", width);
        let reference = crc32c_linear_map(&mut s, crc, data, width, CRC32C_POLY, false);
        let branchless = crc32c_lifted_branchless(&mut s, crc, data, width, CRC32C_POLY);
        let label = format!("crc32c_{width}_branchless");
        if !check_zero_gates(&mut s, branchless, reference, &label) {
            failed.push(label);
        }
    }

    // 64-bit x86 `crc32 r64, r/m64` zero-extends the 32-bit digest into 64 bits.
    let mut s = zero_gate_solver();
    let crc64 = s.declare_bv("crc64", 64);
    let data64 = s.declare_bv("data64", 64);
    let low32 = s.extract(crc64, 31, 0);
    let byte_ite = crc32c_lifted_byte_ite(&mut s, low32, data64, 64, CRC32C_POLY);
    let dst = s.zext(byte_ite, 32);
    let reference = crc32c_linear_map(&mut s, low32, data64, 64, CRC32C_POLY, true);
    let ref_z = s.zext(reference, 32);
    if !check_zero_gates(&mut s, dst, ref_z, "crc32c_r64_zext") {
        failed.push("crc32c_r64_zext".to_owned());
    }
    assert!(failed.is_empty(), "failed zero-gate CRC32C proofs: {failed:?}");
}

#[test]
fn crc32c_wrong_variants_are_sat_with_valid_models() {
    // Wrong polynomial (IEEE 802.3 CRC32 instead of CRC32C).
    let mut s = engine_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let wrong_poly = crc32c_lifted_byte_ite(&mut s, crc, data, 8, 0xedb8_8320);
    let reference = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let eq = s.eq(wrong_poly, reference);
    let bad = s.not(eq);
    let t0 = Instant::now();
    let res = s.check_sat_assuming(&[bad]);
    eprintln!("[gf2] miss_wrong_poly: status={:?} gates={} elapsed={:?}", res.status(), s.stats().gates, t0.elapsed());
    let model = res.model().expect("wrong polynomial must be SAT");
    assert_eq!(model.eval_bool(&s, bad), Some(true));

    // Wrong bit order (MSB byte read reversed vs LSB-first reference).
    let mut s = engine_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let mut rev_bits = s.extract(data, 0, 0);
    for i in 1..8 {
        let b = s.extract(data, i, i);
        rev_bits = s.concat(rev_bits, b);
    }
    let wrong_order = crc32c_lifted_byte_ite(&mut s, crc, rev_bits, 8, CRC32C_POLY);
    let reference = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let eq = s.eq(wrong_order, reference);
    let bad = s.not(eq);
    let res = s.check_sat_assuming(&[bad]);
    let model = res.model().expect("wrong bit order must be SAT");
    assert_eq!(model.eval_bool(&s, bad), Some(true));

    // Omitted last update step (7 bit updates instead of 8).
    let mut s = engine_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let omitted = crc32c_lifted_extract_ite(&mut s, crc, data, 7, CRC32C_POLY);
    let reference = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let eq = s.eq(omitted, reference);
    let bad = s.not(eq);
    let res = s.check_sat_assuming(&[bad]);
    let model = res.model().expect("omitted update must be SAT");
    assert_eq!(model.eval_bool(&s, bad), Some(true));

    // Non-linear substitution (`bvadd` instead of `bvxor`) must be SAT and never falsely proved.
    let mut s = engine_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let poly_t = s.bv_u64(u64::from(CRC32C_POLY), 32);
    let one_32 = s.bv_u64(1, 32);
    let mut acc = crc;
    let byte_z = s.zext(data, 24);
    acc = s.bvadd(acc, byte_z);
    let z0 = s.bv_zero(32);
    for _ in 0..8 {
        let masked = s.bvand(acc, one_32);
        let is_zero = s.eq(masked, z0);
        let shifted = s.bvlshr(acc, one_32);
        let xored = s.bvxor(shifted, poly_t);
        acc = s.ite(is_zero, shifted, xored);
    }
    let reference = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let eq = s.eq(acc, reference);
    let bad = s.not(eq);
    let res = s.check_sat_assuming(&[bad]);
    let model = res.model().expect("bvadd instead of bvxor must be SAT");
    assert_eq!(model.eval_bool(&s, bad), Some(true));
}

#[test]
fn boolean_connective_wrappers_and_polarity_soundness() {
    let mut s = zero_gate_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let c = crc32c_lifted_extract_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let eq_ab = s.eq(a, b);
    let eq_ac = s.eq(a, c);
    let neq_ab = s.not(eq_ab);
    let neq_ac = s.not(eq_ac);
    // Mismatch disjunction: `(a != b) || (a != c)` is UNSAT.
    let disj = s.or2(neq_ab, neq_ac);
    assert!(matches!(s.check_sat_assuming(&[disj]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    // Negated conjunction: `!(a == b && a == c)` is UNSAT.
    let conj = s.and2(eq_ab, eq_ac);
    let neg_conj = s.not(conj);
    assert!(matches!(s.check_sat_assuming(&[neg_conj]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    // Distinct: `distinct(a, b, other)` is UNSAT since `a == b`.
    let other = s.declare_bv("other", 32);
    let dist = s.distinct(&[a, other, b]);
    assert!(matches!(s.check_sat_assuming(&[dist]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    // `ite(p, a != b, a != c)` is UNSAT regardless of `p`.
    let p = s.declare_bool("p");
    let ite_bad = s.ite(p, neq_ab, neq_ac);
    assert!(matches!(s.check_sat_assuming(&[ite_bad]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().gates, 0);

    // Soundness check: `(a != b) || p` MUST be SAT (setting `p = true`), never falsely refuted.
    let mut s = engine_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let p = s.declare_bool("p");
    let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let eq_ab = s.eq(a, b);
    let neq_ab = s.not(eq_ab);
    let disj_sat = s.or2(neq_ab, p);
    let res = s.check_sat_assuming(&[disj_sat]);
    let m = res.model().expect("disjunction with free p must be SAT");
    assert_eq!(m.eval_bool(&s, p), Some(true));

    // `not(distinct(a, other, b))` means some pair is equal (which holds), so SAT.
    let other = s.declare_bv("other", 32);
    let dist = s.distinct(&[a, other, b]);
    let not_dist = s.not(dist);
    let res = s.check_sat_assuming(&[not_dist]);
    let m = res.model().expect("not(distinct) must be SAT");
    assert_eq!(m.eval_bool(&s, not_dist), Some(true));

    // `ite(p, a != b, true)` is SAT when `p = false`.
    let tt = s.tt();
    let ite_sat = s.ite(p, neq_ab, tt);
    let res = s.check_sat_assuming(&[ite_sat]);
    let m = res.model().expect("ite with true branch must be SAT");
    assert_eq!(m.eval_bool(&s, p), Some(false));

    // `eq(x, y)` on distinct vars must NEVER be refuted as unequal.
    let x = s.declare_bv("x", 8);
    let y = s.declare_bv("y", 8);
    let eq_xy = s.eq(x, y);
    let res = s.check_sat_assuming(&[eq_xy]);
    let m = res.model().expect("eq(x, y) must be SAT");
    assert_eq!(m.eval_bv(&s, x), m.eval_bv(&s, y));

    // `eq(crc, crc ^ 1)` IS unsatisfiable (differing constant in bit 0 with identical atoms).
    let mut s = zero_gate_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let one = s.bv_u64(1, 32);
    let b_flipped = s.bvxor(b, one);
    let impossible = s.eq(a, b_flipped);
    assert!(matches!(s.check_sat_assuming(&[impossible]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().gates, 0);

    // Boolean `Kind::Xor`: `xor(a == b, a == c)` is validly false (UNSAT), while
    // `xor(a == b, p)` is SAT with `p = false`.
    let mut s = zero_gate_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let c = crc32c_lifted_extract_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let eq_ab = s.eq(a, b);
    let eq_ac = s.eq(a, c);
    let xor_unsat = s.xor(eq_ab, eq_ac);
    assert!(matches!(s.check_sat_assuming(&[xor_unsat]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().gates, 0);
    let mut s = engine_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let p = s.declare_bool("p");
    let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let eq_ab = s.eq(a, b);
    let xor_sat = s.xor(eq_ab, p);
    let res = s.check_sat_assuming(&[xor_sat]);
    let m = res.model().expect("xor(a == b, p) must be SAT");
    assert_eq!(m.eval_bool(&s, p), Some(false));
    assert_eq!(m.eval_bool(&s, xor_sat), Some(true));
}

#[test]
fn exhaustive_small_width_differential_checks() {
    // Compare GF(2) zero-gate verdict against normal engine solver across edge cases:
    // Extract with lo > 0, Concat, ZExt, SExt, overshifts, constant-mask BvAnd/BvOr,
    // constant-diff and non-constant-diff Ite, Bool<->BV1 bridges, nonlinear opaque atoms.
    let mut s = zero_gate_solver();
    let x = s.declare_bv("x", 4);
    let y = s.declare_bv("y", 4);
    let c = s.declare_bool("c");

    // 1. Extract lo > 0, Concat, ZExt, SExt identities.
    let mid = s.extract(x, 2, 1); // 2 bits
    let sx = s.sext(mid, 2); // [x2, x2, x2, x1]
    let x2 = s.extract(x, 2, 2);
    let x1 = s.extract(x, 1, 1);
    let manual_h = s.concat(x2, x2);
    let manual_h = s.concat(manual_h, x2);
    let manual = s.concat(manual_h, x1);
    prove_zero_gates(&mut s, sx, manual, "sext_extract_lo_gt_0");

    // 2. Overshift semantics (constant shift >= width): lshr/shl -> 0, ashr -> sign fill.
    let big = s.bv_u64(9, 4);
    let shl_over = s.bvshl(x, big);
    let lshr_over = s.bvlshr(x, big);
    let ashr_over = s.bvashr(x, big);
    let zero4 = s.bv_zero(4);
    let msb = s.extract(x, 3, 3);
    let sign_fill = s.sext(msb, 3);
    prove_zero_gates(&mut s, shl_over, zero4, "shl_overshift");
    prove_zero_gates(&mut s, lshr_over, zero4, "lshr_overshift");
    prove_zero_gates(&mut s, ashr_over, sign_fill, "ashr_overshift");

    // 3. Constant-mask BvAnd / BvOr identities.
    let m1 = s.bv_u64(0b1010, 4);
    let m2 = s.bv_u64(0b0101, 4);
    let a = s.bvand(x, m1);
    let b = s.bvor(a, m2); // bits: [x3, 1, x1, 1]
    let x3 = s.extract(x, 3, 3);
    let one1 = s.bv_u64(1, 1);
    let ref_b = s.concat(x3, one1);
    let ref_b = s.concat(ref_b, x1);
    let ref_b = s.concat(ref_b, one1);
    prove_zero_gates(&mut s, b, ref_b, "const_mask_and_or");

    // 4. Constant-difference Ite: `ite(c, x ^ 0b1010, x ^ 0b0110) == x ^ 0b0110 ^ (c ? 0b1100 : 0)`.
    let k1 = s.bv_u64(0b1010, 4);
    let k2 = s.bv_u64(0b0110, 4);
    let xk1 = s.bvxor(x, k1);
    let xk2 = s.bvxor(x, k2);
    let ite_expr = s.ite(c, xk1, xk2);
    let c_bv1 = {
        let z1 = s.bv_zero(1);
        s.ite(c, one1, z1)
    };
    let c_mask = s.concat(c_bv1, c_bv1);
    let z2 = s.bv_zero(2);
    let c_mask = s.concat(c_mask, z2);
    let rhs = s.bvxor(xk2, c_mask);
    prove_zero_gates(&mut s, ite_expr, rhs, "const_diff_ite");

    // 5. Bool <-> BV1 bridge: `eq(b1, 1)` inside `ite(cond, 1, 0)` round-trips.
    let x0 = s.extract(x, 0, 0);
    let b0 = s.eq(x0, one1);
    let bx = s.xor(b0, c);
    let z1 = s.bv_zero(1);
    let back = s.ite(bx, one1, z1);
    let direct = s.bvxor(x0, c_bv1);
    prove_zero_gates(&mut s, back, direct, "bool_bv1_bridge");

    // 6. Nonlinear ops (bvadd, bvmul, symbolic bvand, symbolic shl) behave as opaque atoms:
    //    identical nonlinear subterms cancel in XOR, while distinct ones NEVER falsely match.
    let nl1 = s.bvmul(x, y);
    let nl2 = s.bvadd(x, y);
    let nl3 = s.bvand(x, y);
    let inner_l = s.bvxor(nl1, nl2);
    let lhs = s.bvxor(inner_l, nl3);
    let inner_r = s.bvxor(nl2, nl3);
    let rhs = s.bvxor(nl1, inner_r);
    assert_ne!(lhs, rhs, "distinct XOR parenthesizations must not be pre-folded by Terms");
    prove_zero_gates(&mut s, lhs, rhs, "opaque_nonlinear_xor_cancel");

    // Verify exhaustively on all (x, y, c) assignments that non-constant-diff Ite and
    // nonlinear mismatches stay SAT (with valid models) and match concrete evaluation.
    let mut s = Solver::with_config(Config { exhaustive_limit: 1024, prop_steps: 0, ..Config::default() });
    let x = s.declare_bv("x", 4);
    let y = s.declare_bv("y", 4);
    let c = s.declare_bool("c");
    let non_const_ite = s.ite(c, x, y);
    let xy = s.bvxor(x, y);
    let eq = s.eq(non_const_ite, xy);
    let neq = s.not(eq);
    let res = s.check_sat_assuming(&[neq]);
    let m = res.model().expect("non-const-diff ite != xor");
    assert_eq!(m.eval_bool(&s, neq), Some(true));

    // Exhaustive width-4 constant-mask `bvand`/`bvor` with `extract` at `lo > 0`
    // over a symbolic `ite`, compared against branch-pushed form so `Terms` cannot
    // pre-fold them into identical term IDs.
    let mut s = zero_gate_solver();
    let x = s.declare_bv("x", 4);
    let c_mask_flag = s.declare_bool("c_mask_flag");
    let nx = s.bvnot(x);
    let x_ite = s.ite(c_mask_flag, x, nx);
    let x_mid_t = s.extract(x, 2, 1);
    let nx_mid_t = s.extract(nx, 2, 1);
    for mask in 0..16u64 {
        let m_t = s.bv_u64(mask, 4);
        let and_t = s.bvand(x_ite, m_t);
        let or_t = s.bvor(x_ite, m_t);
        let and_mid = s.extract(and_t, 2, 1);
        let or_mid = s.extract(or_t, 2, 1);
        let mm = s.bv_u64((mask >> 1) & 0b11, 2);
        let and_ref = {
            let t = s.bvand(x_mid_t, mm);
            let e = s.bvand(nx_mid_t, mm);
            s.ite(c_mask_flag, t, e)
        };
        let or_ref = {
            let t = s.bvor(x_mid_t, mm);
            let e = s.bvor(nx_mid_t, mm);
            s.ite(c_mask_flag, t, e)
        };
        if (mask >> 1) & 0b11 != 0 {
            assert_ne!(and_mid, and_ref, "mask {mask:#b}: Terms pre-folded bvand extract");
        }
        if (mask >> 1) & 0b11 != 0b11 {
            assert_ne!(or_mid, or_ref, "mask {mask:#b}: Terms pre-folded bvor extract");
        }
        let and_eq = s.eq(and_mid, and_ref);
        let or_eq = s.eq(or_mid, or_ref);
        let bad_and = s.not(and_eq);
        let bad_or = s.not(or_eq);
        assert!(matches!(s.check_sat_assuming(&[bad_and]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
        assert!(matches!(s.check_sat_assuming(&[bad_or]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
        for xv in 0..16u64 {
            assert_eq!(((xv & mask) >> 1) & 0b11, ((xv >> 1) & 0b11) & ((mask >> 1) & 0b11));
            assert_eq!(((xv | mask) >> 1) & 0b11, ((xv >> 1) & 0b11) | ((mask >> 1) & 0b11));
        }
    }
    assert_eq!(s.stats().gates, 0);

    // Upper bits of `bvadd` and `bvsub` have carries and must remain SAT against `bvxor`.
    let mut s = engine_solver();
    let x = s.declare_bv("x", 4);
    let y = s.declare_bv("y", 4);
    let add_hi = {
        let sum = s.bvadd(x, y);
        s.extract(sum, 3, 1)
    };
    let sub_hi = {
        let diff = s.bvsub(x, y);
        s.extract(diff, 3, 1)
    };
    let xor_hi = {
        let xr = s.bvxor(x, y);
        s.extract(xr, 3, 1)
    };
    for (hi, name) in [(add_hi, "bvadd_hi"), (sub_hi, "bvsub_hi")] {
        let eq = s.eq(hi, xor_hi);
        let neq = s.not(eq);
        let res = s.check_sat_assuming(&[neq]);
        let m = res.model().unwrap_or_else(|| panic!("{name} != bvxor_hi must be SAT"));
        assert_eq!(m.eval_bool(&s, neq), Some(true));
    }
    // Check mixed GF(2) equality with nonlinear opaque atom: `ite(c, x*y, ~(x*y))` vs `(x*y) ^ sext(c_bv1, 3)`.
    let mut s = zero_gate_solver();
    let x = s.declare_bv("x", 4);
    let y = s.declare_bv("y", 4);
    let c = s.declare_bool("c");
    let prod = s.bvmul(x, y);
    let nprod = s.bvnot(prod);
    let left = s.ite(c, prod, nprod);
    let nc = s.not(c);
    let one1 = s.bv_u64(1, 1);
    let zero1 = s.bv_zero(1);
    let nc_bv1 = s.ite(nc, one1, zero1);
    let mask = s.sext(nc_bv1, 3);
    let right = s.bvxor(prod, mask);
    prove_zero_gates(&mut s, left, right, "const_diff_ite_over_opaque_mul");

    // Exhaustive sanity: verify `const_diff_ite_over_opaque_mul` for all 16*16*2 values.
    for xv in 0..16u32 {
        for yv in 0..16u32 {
            for cv in [false, true] {
                let p = (xv.wrapping_mul(yv)) & 0xf;
                let l = if cv { p } else { (!p) & 0xf };
                let r = p ^ if !cv { 0xf } else { 0 };
                assert_eq!(l, r);
            }
        }
    }
    // Negative case: `ite(c, x*y, x+y)` vs `x*y` must stay SAT.
    let mut s = engine_solver();
    let x = s.declare_bv("x", 4);
    let y = s.declare_bv("y", 4);
    let c = s.declare_bool("c");
    let prod = s.bvmul(x, y);
    let sum = s.bvadd(x, y);
    let ite = s.ite(c, prod, sum);
    let eq = s.eq(ite, prod);
    let neq = s.not(eq);
    let res = s.check_sat_assuming(&[neq]);
    let m = res.model().expect("ite(c, x*y, x+y) != x*y");
    assert_eq!(m.eval_bool(&s, neq), Some(true));
    let _ = (BvVal::zero(1), m);

    // Negative case: `bvneg(x)` on unconstrained 4-bit `x` is NOT `sext(x[0:0], 3)`.
    let mut s = engine_solver();
    let x = s.declare_bv("x", 4);
    let neg_x = s.bvneg(x);
    let x0 = s.extract(x, 0, 0);
    let sx0 = s.sext(x0, 3);
    let eq = s.eq(neg_x, sx0);
    let neq = s.not(eq);
    let res = s.check_sat_assuming(&[neq]);
    let m = res.model().expect("bvneg(x) != sext(x[0:0], 3) for unconstrained x");
    assert_eq!(m.eval_bool(&s, neq), Some(true));

    // Constant-mask `bvand`/`bvor`, shifts (including overshift), `bvslt(x, 0)`,
    // `bvneg(x & 1)`, and `bvadd`/`bvsub` bit 0 cross-checked exhaustively at width 4.
    let mut s = zero_gate_solver();
    let x = s.declare_bv("x", 4);
    let y = s.declare_bv("y", 4);
    let zero4 = s.bv_zero(4);
    let one4 = s.bv_u64(1, 4);
    let neg_cond = s.bvslt(x, zero4);
    let msb = s.extract(x, 3, 3);
    let o1_tmp = s.bv_u64(1, 1);
    let msb_bool = s.eq(msb, o1_tmp);
    let ite_slt = {
        let z1 = s.bv_zero(1);
        let o1 = s.bv_u64(1, 1);
        s.ite(neg_cond, o1, z1)
    };
    let ite_msb = {
        let z1 = s.bv_zero(1);
        let o1 = s.bv_u64(1, 1);
        s.ite(msb_bool, o1, z1)
    };
    prove_zero_gates(&mut s, ite_slt, ite_msb, "bvslt_zero_is_msb");

    let lsb_mask = s.bvand(x, one4);
    let neg_lsb = s.bvneg(lsb_mask);
    let x0 = s.extract(x, 0, 0);
    let sx0 = s.sext(x0, 3);
    prove_zero_gates(&mut s, neg_lsb, sx0, "bvneg_bool_valued_mask");

    let add_xy = s.bvadd(x, y);
    let sub_xy = s.bvsub(x, y);
    let xor_xy = s.bvxor(x, y);
    let add0 = s.extract(add_xy, 0, 0);
    let sub0 = s.extract(sub_xy, 0, 0);
    let xor0 = s.extract(xor_xy, 0, 0);
    prove_zero_gates(&mut s, add0, xor0, "bvadd_bit0_is_xor");
    prove_zero_gates(&mut s, sub0, xor0, "bvsub_bit0_is_xor");

    // Wide (> 64-bit) single-bit mask condition and overshift > u32::MAX.
    let mut s = zero_gate_solver();
    let w128 = s.declare_bv("w128", 128);
    let bit70 = s.bv(BvVal::from_u128(1u128 << 70, 128));
    let z128 = s.bv_zero(128);
    let masked = s.bvand(w128, bit70);
    let cond = s.eq(masked, bit70);
    let b70 = s.extract(w128, 70, 70);
    let one1 = s.bv_u64(1, 1);
    let z1 = s.bv_zero(1);
    let left = s.ite(cond, one1, z1);
    assert_ne!(left, b70);
    prove_zero_gates(&mut s, left, b70, "wide128_single_varying_bit");
    // Wide (> 64-bit) `Concat(0, bv1)` single-varying-bit condition.
    let y128 = s.declare_bv("y128", 128);
    let bit0_xor = {
        let x0 = s.extract(w128, 0, 0);
        let y0 = s.extract(y128, 0, 0);
        s.bvxor(x0, y0)
    };
    let zext_b1 = s.zext(bit0_xor, 127);
    let one128 = s.bv_u64(1, 128);
    let is_one = s.eq(zext_b1, one128);
    let is_zero = s.eq(zext_b1, z128);
    let back_one = s.ite(is_one, one1, z1);
    let back_zero = s.ite(is_zero, z1, one1);
    assert_ne!(back_one, bit0_xor);
    assert_ne!(back_zero, bit0_xor);
    prove_zero_gates(&mut s, back_one, bit0_xor, "wide128_concat_zero_bv1_eq_one");
    prove_zero_gates(&mut s, back_zero, bit0_xor, "wide128_concat_zero_bv1_eq_zero");
    let huge = s.bv(BvVal::from_u128(1u128 << 100, 128));
    let shl_huge = s.bvshl(w128, huge);
    let lshr_huge = s.bvlshr(w128, huge);
    let ashr_huge = s.bvashr(w128, huge);
    let sign128 = {
        let top = s.extract(w128, 127, 127);
        s.sext(top, 127)
    };
    prove_zero_gates(&mut s, shl_huge, z128, "wide128_shl_huge_overshift");
    prove_zero_gates(&mut s, lshr_huge, z128, "wide128_lshr_huge_overshift");
    prove_zero_gates(&mut s, ashr_huge, sign128, "wide128_ashr_huge_overshift");

    // Non-trivial shift equivalence vs overshift over `ite(c, x, ~x)` (so `Terms`
    // cannot pre-fold shifts into equal term IDs) plus symbolic-shift opacity.
    let mut s = zero_gate_solver();
    let x = s.declare_bv("x", 4);
    let c_sh = s.declare_bool("c_sh");
    let nx = s.bvnot(x);
    let x_ite = s.ite(c_sh, x, nx);
    let one4 = s.bv_u64(1, 4);
    let two4 = s.bv_u64(2, 4);
    let three4 = s.bv_u64(3, 4);
    let four4 = s.bv_u64(4, 4);
    // Double shift by 1 and 2 equals branch-pushed shift by 3; shift by 4 overshifts
    // `ashr` to sign bit (branch-pushed form keeps distinct term IDs from `Terms`).
    let l1 = s.bvlshr(x_ite, one4);
    let l12 = s.bvlshr(l1, two4);
    let l3_ref = {
        let t = s.bvlshr(x, three4);
        let e = s.bvlshr(nx, three4);
        s.ite(c_sh, t, e)
    };
    assert_ne!(l12, l3_ref, "Terms must not pre-fold composed lshr against branch-pushed ite");
    prove_zero_gates(&mut s, l12, l3_ref, "lshr_compose_1_2_eq_3");
    let a1 = s.bvashr(x_ite, one4);
    let a13 = s.bvashr(a1, three4);
    let a4_ref = {
        let t = s.bvashr(x, four4);
        let e = s.bvashr(nx, four4);
        s.ite(c_sh, t, e)
    };
    assert_ne!(a13, a4_ref, "Terms must not pre-fold composed ashr overshift against branch-pushed ite");
    prove_zero_gates(&mut s, a13, a4_ref, "ashr_compose_overshift");
    // Symbolic shift must remain opaque (SAT against `lshr(x, 1)` and `lshr(x, shift_amt) != ashr(x, shift_amt)`).
    let mut s = engine_solver();
    let x = s.declare_bv("x", 4);
    let sh = s.declare_bv("sh", 4);
    let sym_lshr = s.bvlshr(x, sh);
    let sym_ashr = s.bvashr(x, sh);
    let eq = s.eq(sym_lshr, sym_ashr);
    let neq = s.not(eq);
    let res = s.check_sat_assuming(&[neq]);
    let m = res.model().expect("symbolic lshr != ashr must be SAT");
    assert_eq!(m.eval_bool(&s, neq), Some(true));

    // Floating-point soundness: distinct NaN bit patterns are structurally equal (`=`),
    // while `-0.0` and `+0.0` are structurally distinct under `=` (and equal under `fp.eq`).
    let mut s = engine_solver();
    let f = sat_smt::Format::F32;
    let nan1_bits = s.bv_u64(0x7fc0_0001, 32);
    let nan2_bits = s.bv_u64(0x7fc0_0002, 32);
    let fp_nan1 = s.fp_from_ieee(f, nan1_bits);
    let fp_nan2 = s.fp_from_ieee(f, nan2_bits);
    let nan_eq = s.eq(fp_nan1, fp_nan2);
    let res = s.check_sat_assuming(&[nan_eq]);
    assert!(res.model().is_some(), "distinct NaNs must be structurally equal");
    let nan_neq = s.not(nan_eq);
    assert!(matches!(s.check_sat_assuming(&[nan_neq]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    let pz = s.bv(f.zero(false));
    let nz = s.bv(f.zero(true));
    let fp_pz = s.fp_from_ieee(f, pz);
    let fp_nz = s.fp_from_ieee(f, nz);
    let fp_eq = s.eq(fp_pz, fp_nz);
    assert!(matches!(s.check_sat_assuming(&[fp_eq]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    let fp_neq = s.not(fp_eq);
    assert!(s.check_sat_assuming(&[fp_neq]).model().is_some(), "SMT-LIB2 `=` distinguishes -0.0 and +0.0");

    // Symbolic FP regression: `x` and `x ^ 1` both constrained to NaN, requiring both
    // structural FP equality (`=`) AND equal `fp.to_ieee_bv` outputs (witness `x = 0x7fc00000`).
    let mut s = engine_solver();
    let x = s.declare_bv("fp_sym_x", 32);
    let one32 = s.bv_u64(1, 32);
    let x1 = s.bvxor(x, one32);
    let fx = s.fp_from_ieee(f, x);
    let fx1 = s.fp_from_ieee(f, x1);
    let is_nan_x = s.fp_is_nan(fx);
    let is_nan_x1 = s.fp_is_nan(fx1);
    let same_fp = s.eq(fx, fx1);
    let ieee_x = s.fp_to_ieee(fx);
    let ieee_x1 = s.fp_to_ieee(fx1);
    let same_ieee = s.eq(ieee_x, ieee_x1);
    let diff_bv = {
        let e = s.eq(x, x1);
        s.not(e)
    };
    let reqs = [is_nan_x, is_nan_x1, same_fp, same_ieee, diff_bv];
    let res = s.check_sat_assuming(&reqs);
    let m = res.model().expect("symbolic NaN pair (x, x^1) must be SAT");
    for &r in &reqs {
        assert_eq!(m.eval_bool(&s, r), Some(true));
    }
}

#[test]
fn family_isolation_order_reversal_and_push_pop_reset() {
    fn run_sequence(reverse: bool) {
        let mut s = engine_solver();
        let crc = s.declare_bv("crc", 32);
        let data = s.declare_bv("data", 8);
        let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
        let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
        let wrong = crc32c_lifted_byte_ite(&mut s, crc, data, 8, 0xedb8_8320);

        // Base asserts an uninterpreted function equals `a`, so `substitute_definitions`
        // cannot eliminate `f(data)` — only GF(2) anchor matching sees `f(data) == b`.
        let sort32 = sat_smt::Sort::BitVec(32);
        let f = s.declare_fun("f", &[sort32], sort32);
        let data_z = s.zext(data, 24);
        let fd = s.apply(f, &[data_z]);
        let base_eq = s.eq(fd, a);
        s.push();
        s.assert(base_eq);
        s.begin_family();

        let eq_fb = s.eq(fd, b);
        let neq_fb = s.not(eq_fb);
        let eq_ab = s.eq(a, b);
        let neq_ab = s.not(eq_ab);
        let eq_fw = s.eq(fd, wrong);
        let neq_fw = s.not(eq_fw);
        let c_val = s.bv_u64(0x1234_5678, 32);
        let extra = s.eq(crc, c_val);

        let probes: [(&str, Vec<Term>, bool); 4] = [
            ("base_anchor_neq_fb", vec![neq_fb], false),
            ("tautology_neq_ab", vec![neq_ab], false),
            ("sat_extra_with_wrong", vec![extra, neq_fw], true),
            ("sat_eq_fb_only", vec![eq_fb], true),
        ];
        let order: [usize; 4] = if reverse { [3, 2, 1, 0] } else { [0, 1, 2, 3] };
        for idx in order {
            let (name, ref ps, expect_sat) = probes[idx];
            let res = s.check_sat_assuming(ps);
            if expect_sat {
                let m = res.model().unwrap_or_else(|| panic!("{name} (rev={reverse}) expected SAT, got {res:?}"));
                assert_eq!(m.eval_bool(&s, base_eq), Some(true));
                for &p in ps {
                    assert_eq!(m.eval_bool(&s, p), Some(true));
                }
            } else {
                assert!(
                    matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)),
                    "{name} (rev={reverse}) expected UNSAT, got {res:?}"
                );
            }
        }
        // Zero gates used if we only ran the UNSAT probes; and after pop, `fd != b` is SAT!
        s.pop(1);
        let res = s.check_sat_assuming(&[neq_fb]);
        let m = res.model().expect("pop must remove base_eq");
        assert_eq!(m.eval_bool(&s, neq_fb), Some(true));

        // Reset assertions must clear any cached family anchors as well.
        s.assert(base_eq);
        s.begin_family();
        assert!(matches!(s.check_sat_assuming(&[neq_fb]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
        s.reset_assertions();
        let res = s.check_sat_assuming(&[neq_fb]);
        let m = res.model().expect("reset must clear base_eq");
        assert_eq!(m.eval_bool(&s, neq_fb), Some(true));
    }

    run_sequence(false);
    run_sequence(true);

    // Sibling probe isolation: probe 1 asserts `x == y`, probe 2 must NOT see it.
    let mut s = engine_solver();
    let (x, y) = (s.declare_bv("x", 32), s.declare_bv("y", 32));
    let (u, v) = (s.declare_bv("u", 32), s.declare_bv("v", 32));
    let eq_xy = s.eq(x, y);
    let neq_xy = s.not(eq_xy);
    let eq_uv = s.eq(u, v);
    let xu = s.bvxor(x, u);
    let yv = s.bvxor(y, v);
    let base = s.eq(xu, yv);
    s.assert(base);
    s.begin_family();
    assert!(s.check_sat_assuming(&[eq_xy]).model().is_some());
    let res = s.check_sat_assuming(&[neq_xy]);
    let m = res.model().expect("sibling eq_xy must not leak");
    assert_eq!(m.eval_bool(&s, neq_xy), Some(true));
    assert_eq!(m.eval_bool(&s, eq_uv), Some(false));

    // Zero-gate proof through family `context.memo` definition expansion: compare
    // narrower 16-bit slices (with `lo > 0`) so the 32-bit `out ^ a` anchor cannot
    // short-circuit before `context.memo` substitutes `out -> a`.
    let mut s = zero_gate_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let out = s.declare_bv("out", 32);
    let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let def_out = s.eq(out, a);
    s.assert(def_out);
    s.begin_family();
    let out_slice = s.extract(out, 23, 8);
    let b_slice = s.extract(b, 23, 8);
    assert_ne!(out_slice, b_slice);
    prove_zero_gates(&mut s, out_slice, b_slice, "family_memo_def_expansion");

    // Negative base anchor: `base` asserts `f(data) != a`, probe asserts `f(data) == b` or
    // `or(f(data) == b, a != b)` -> UNSAT at 0 gates.
    let mut s = zero_gate_solver();
    let crc = s.declare_bv("crc", 32);
    let data = s.declare_bv("data", 8);
    let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
    let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
    let sort32 = sat_smt::Sort::BitVec(32);
    let f = s.declare_fun("f", &[sort32], sort32);
    let dz = s.zext(data, 24);
    let fd = s.apply(f, &[dz]);
    let eq_fa = s.eq(fd, a);
    let neq_fa = s.not(eq_fa);
    s.assert(neq_fa);
    s.begin_family();
    let eq_fb = s.eq(fd, b);
    let eq_ab = s.eq(a, b);
    let neq_ab = s.not(eq_ab);
    let disj = s.or2(eq_fb, neq_ab);
    assert!(matches!(s.check_sat_assuming(&[eq_fb]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert!(matches!(s.check_sat_assuming(&[disj]), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.stats().gates, 0);
}

#[test]
fn over_cap_and_unrelated_nonlinear_fallback_safely() {
    // Deep shared XOR diamond that exceeds the GF(2) atom/node cap on a wide vector
    // must never invent UNSAT; under `gate_limit: 0` it falls back cleanly to GateLimit.
    let mut s = zero_gate_solver();
    let width = 300u32;
    let mut xs = Vec::new();
    for i in 0..260 {
        xs.push(s.declare_bv(&format!("v{i}"), width));
    }
    let mut left = xs[0];
    for &v in &xs[1..] {
        left = s.bvxor(left, v);
    }
    let mut right = *xs.last().unwrap();
    for &v in xs[..xs.len() - 1].iter().rev() {
        right = s.bvxor(right, v);
    }
    let eq = s.eq(left, right);
    let bad = s.not(eq);
    let t0 = Instant::now();
    let res = s.check_sat_assuming(&[bad]);
    eprintln!("[gf2] over_cap_wide_xor: status={res:?} elapsed={:?}", t0.elapsed());
    assert!(
        matches!(res, SolveResult::Unknown(Reason::GateLimit) | SolveResult::Unsat(UnsatCert::SmtUnsat)),
        "unexpected over-cap verdict: {res:?}"
    );
    // Slightly modify one operand on the over-cap expression -> must NEVER return UNSAT!
    let extra = s.declare_bv("extra", width);
    let right_diff = s.bvxor(right, extra);
    let eq_diff = s.eq(left, right_diff);
    let bad_diff = s.not(eq_diff);
    let res_diff = s.check_sat_assuming(&[bad_diff]);
    assert!(
        matches!(res_diff, SolveResult::Unknown(Reason::GateLimit)),
        "over-cap non-equal formula must fail closed to Unknown, got {res_diff:?}"
    );
    // Under normal budget, it is SAT with a valid model.
    let mut s = engine_solver();
    let mut xs = Vec::new();
    for i in 0..260 {
        xs.push(s.declare_bv(&format!("v{i}"), width));
    }
    let mut left = xs[0];
    for &v in &xs[1..] {
        left = s.bvxor(left, v);
    }
    let mut right = *xs.last().unwrap();
    for &v in xs[..xs.len() - 1].iter().rev() {
        right = s.bvxor(right, v);
    }
    let extra = s.declare_bv("extra", width);
    let right_diff = s.bvxor(right, extra);
    let eq_diff = s.eq(left, right_diff);
    let bad_diff = s.not(eq_diff);
    let res = s.check_sat_assuming(&[bad_diff]);
    let m = res.model().expect("over-cap diff must be SAT");
    assert_eq!(m.eval_bool(&s, bad_diff), Some(true));

    // Unrelated nonlinear miss micro-timing check.
    let mut s = engine_solver();
    let (a, b, c, d) = (s.declare_bv("a", 64), s.declare_bv("b", 64), s.declare_bv("c", 64), s.declare_bv("d", 64));
    let lhs = s.bvmul(a, b);
    let rhs = s.bvadd(c, d);
    let eq = s.eq(lhs, rhs);
    let bad = s.not(eq);
    let t0 = Instant::now();
    let res = s.check_sat_assuming(&[bad]);
    let m = res.model().expect("unrelated nonlinear must be SAT");
    eprintln!("[gf2] unrelated_nonlinear_miss: gates={} elapsed={:?}", s.stats().gates, t0.elapsed());
    assert_eq!(m.eval_bool(&s, bad), Some(true));

    // Pin `MAX_ATOMS_PER_BIT = 256` directly with BV1 parity pairs:
    // 256 atoms fits and proves UNSAT at 0 gates; 257 atoms hits MAX_ATOMS_PER_BIT
    // (well below MAX_NODES / MAX_TOTAL_ATOMS / MAX_XOR_WORK) and falls back to GateLimit.
    for (count, expect_unsat) in [(256usize, true), (257usize, false)] {
        let mut s = zero_gate_solver();
        let xs: Vec<Term> = (0..count).map(|i| s.declare_bv(&format!("p{i}"), 1)).collect();
        let mut left = xs[0];
        for &v in &xs[1..] {
            left = s.bvxor(left, v);
        }
        let mut right = xs[count - 1];
        for &v in xs[..count - 1].iter().rev() {
            right = s.bvxor(right, v);
        }
        assert_ne!(left, right);
        let eq = s.eq(left, right);
        let bad = s.not(eq);
        let t0 = Instant::now();
        let res = s.check_sat_assuming(&[bad]);
        eprintln!("[gf2] atom_cap_{count}: status={:?} elapsed={:?}", res.status(), t0.elapsed());
        if expect_unsat {
            assert!(
                matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)),
                "256 atoms should prove UNSAT, got {res:?}"
            );
            assert_eq!(s.stats().gates, 0);
        } else {
            assert!(
                matches!(res, SolveResult::Unknown(Reason::GateLimit)),
                "257 atoms must fail closed to Unknown(GateLimit), got {res:?}"
            );
        }
    }

    // Repeated 4,096-root `!E || p_i` over 4,096-bit XOR parenthesizations must memoize
    // and charge word comparisons rather than executing 4,096 * 4,096 bit checks.
    let mut s = zero_gate_solver();
    let (w0, w1, w2) = (s.declare_bv("w0", 4096), s.declare_bv("w1", 4096), s.declare_bv("w2", 4096));
    let lhs = {
        let t = s.bvxor(w0, w1);
        s.bvxor(t, w2)
    };
    let rhs = {
        let t = s.bvxor(w1, w2);
        s.bvxor(w0, t)
    };
    assert_ne!(lhs, rhs);
    let e = s.eq(lhs, rhs);
    let ne = s.not(e);
    let roots: Vec<Term> = (0..4096)
        .map(|i| {
            let p = s.declare_bool(&format!("rp{i}"));
            s.or2(ne, p)
        })
        .collect();
    let t0 = Instant::now();
    let res = s.check_sat_assuming(&roots);
    let elapsed = t0.elapsed();
    eprintln!("[gf2] repeated_word_eq_4096: status={:?} elapsed={elapsed:?}", res.status());
    assert!(matches!(res, SolveResult::Unknown(Reason::GateLimit)));

    // Pin `MAX_CONJUNCT_VISITS = 16_384` directly using raw family probes (bypassing
    // standalone `conjuncts` deduplication): a GF(2)-only contradiction placed just
    // before the cap is proved UNSAT at 0 gates, while just after the cap it stops
    // cleanly at `Unknown(GateLimit)`.
    for (dup_count, expect_unsat) in [(16_383usize, true), (16_384usize, false)] {
        let mut s = zero_gate_solver();
        let dup = s.declare_bool("dup");
        let crc = s.declare_bv("crc", 32);
        let data = s.declare_bv("data", 8);
        let a = crc32c_lifted_byte_ite(&mut s, crc, data, 8, CRC32C_POLY);
        let b = crc32c_linear_map(&mut s, crc, data, 8, CRC32C_POLY, false);
        let eq = s.eq(a, b);
        let bad = s.not(eq);
        let mut probes = vec![dup; dup_count];
        probes.push(bad);
        s.begin_family();
        let t0 = Instant::now();
        let res = s.check_sat_assuming(&probes);
        let elapsed = t0.elapsed();
        eprintln!("[gf2] split_conjuncts_dups_{dup_count}: status={:?} elapsed={elapsed:?}", res.status());
        if expect_unsat {
            assert!(
                matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)),
                "dup_count={dup_count} should reach GF(2) contradiction, got {res:?}"
            );
            assert_eq!(s.stats().gates, 0);
            assert_eq!(s.stats().sat_calls, 0);
        } else {
            assert!(
                matches!(res, SolveResult::Unknown(Reason::GateLimit)),
                "dup_count={dup_count} should stop at MAX_CONJUNCT_VISITS, got {res:?}"
            );
        }
    }

    // Deep chain on a small 256 KiB thread stack with <= 3 atoms per node, forcing DFS
    // traversal all the way to `MAX_NODES = 32_768` (never stopping early at 256 atoms).
    let handle = std::thread::Builder::new()
        .stack_size(256 << 10)
        .spawn(|| {
            let mut s = zero_gate_solver();
            let x0 = s.declare_bv("x0", 1);
            let c0 = s.declare_bool("c0");
            let c1 = s.declare_bool("c1");
            let mut a = x0;
            for i in 0..40_000usize {
                let c = if i % 2 == 0 { c0 } else { c1 };
                let na = s.bvnot(a);
                a = s.ite(c, na, a);
            }
            assert!(a.index() >= 40_000, "deep alternating ite chain must not collapse (idx={})", a.index());
            let eq = s.eq(a, x0);
            let bad = s.not(eq);
            let t0 = Instant::now();
            let res = s.check_sat_assuming(&[bad]);
            eprintln!("[gf2] deep_dfs_40k_3atoms: status={:?} elapsed={:?}", res.status(), t0.elapsed());
            matches!(res, SolveResult::Unknown(Reason::GateLimit))
        })
        .expect("spawn");
    assert!(handle.join().expect("deep chain thread must not overflow stack"));
}
