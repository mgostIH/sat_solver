//! Wave S2.1 integration tests: same-width modular address normalization,
//! memoized selected-byte forwarding, and exact finite-support visible RAM diff.

use sat_smt::{
    AddressRelation, BvVal, Config, Endian, ForwardConfig, ForwardContext, Kind, RamDiffFallback, RamDiffOutcome,
    RomTable, SolveResult, Solver, Sort, Term, Terms, UnsatCert, VisibleDiffFormula, address, array,
};
use sat_testkit::Rng;

fn engine_solver() -> Solver {
    Solver::with_config(Config { exhaustive_limit: 0, prop_steps: 0, ..Config::default() })
}

fn legacy_visible_diff(
    terms: &mut Terms,
    a: Term,
    b: Term,
    name: &str,
    mut visible: impl FnMut(&mut Terms, Term) -> Term,
) -> Term {
    if a == b {
        return terms.ff();
    }
    let Sort::Array { index, .. } = terms.sort(a) else {
        panic!("expected array sort");
    };
    let k = terms.declare_bv(name, index);
    let va = terms.select(a, k);
    let vb = terms.select(b, k);
    let eq = terms.eq(va, vb);
    let neq = terms.not(eq);
    let vis = visible(terms, k);
    terms.and2(vis, neq)
}

fn explicit_all_indices_diff(
    terms: &mut Terms,
    a: Term,
    b: Term,
    mut visible: impl FnMut(&mut Terms, Term) -> Term,
) -> Term {
    let Sort::Array { index, .. } = terms.sort(a) else {
        panic!("expected array sort");
    };
    assert!(index <= 6, "exhaustive enumeration expects small index width");
    let count = 1u64 << index;
    let mut disjuncts = Vec::with_capacity(count as usize);
    for c in 0..count {
        let k = terms.bv_u64(c, index);
        let va = terms.select(a, k);
        let vb = terms.select(b, k);
        let eq = terms.eq(va, vb);
        let neq = terms.not(eq);
        let vis = visible(terms, k);
        let both = terms.and2(vis, neq);
        disjuncts.push(both);
    }
    terms.or(&disjuncts)
}

fn store_word(terms: &mut Terms, mut mem: Term, base: Term, value: Term, endian: Endian) -> Term {
    let Sort::Array { index: aw, value: vw } = terms.sort(mem) else {
        panic!("expected byte array");
    };
    assert_eq!(vw, 8);
    let width = terms.width(value);
    assert!(width.is_multiple_of(8));
    let bytes = width / 8;
    for i in 0..bytes {
        let off = terms.bv_u64(u64::from(i), aw);
        let addr = terms.bvadd(base, off);
        let byte_idx = match endian {
            Endian::Little => i,
            Endian::Big => bytes - 1 - i,
        };
        let byte = terms.extract(value, 8 * byte_idx + 7, 8 * byte_idx);
        mem = terms.store(mem, addr, byte);
    }
    mem
}

fn load_word_via_forward(
    ctx: &mut ForwardContext,
    terms: &mut Terms,
    mem: Term,
    base: Term,
    bits: u32,
    endian: Endian,
) -> Term {
    let Sort::Array { index: aw, .. } = terms.sort(mem) else {
        panic!("expected byte array");
    };
    let bytes = bits / 8;
    let mut out = None;
    for i in 0..bytes {
        let byte_idx = match endian {
            Endian::Little => bytes - 1 - i,
            Endian::Big => i,
        };
        let off = terms.bv_u64(u64::from(byte_idx), aw);
        let addr = terms.bvadd(base, off);
        let b = ctx.select(terms, mem, addr);
        out = Some(match out {
            None => b,
            Some(acc) => terms.concat(acc, b),
        });
    }
    out.expect("non-empty word")
}

fn private_window(terms: &mut Terms, k: Term, lo: Term, size: u64) -> Term {
    let Sort::BitVec(w) = terms.sort(k) else {
        panic!("expected bv");
    };
    let into = terms.bvsub(k, lo);
    let sz = terms.bv_u64(size, w);
    terms.bvuge(into, sz)
}

fn assert_finite_eq_sat(
    mut s: Solver,
    a: Term,
    b: Term,
    cfg: &ForwardConfig,
    visible: impl FnMut(&mut Terms, Term) -> Term,
) -> SolveResult {
    let outcome = s.visible_ram_diff_with_config(a, b, cfg, visible);
    let RamDiffOutcome::Finite { diff, stats } = outcome else {
        panic!("expected Finite outcome, got {outcome:?}");
    };
    assert_eq!(stats.finite_diff_fired, 1);
    s.assert(diff);
    let res = s.check_sat();
    if let SolveResult::Sat(ref model) = res {
        assert_eq!(model.eval_bool(s.terms(), diff), Some(true));
    }
    res
}

#[test]
fn scalar_vs_split_merged_vectorized_all_widths_and_endianness() {
    for &width in &[8u32, 16, 32, 64, 128, 256] {
        for &endian in &[Endian::Little, Endian::Big] {
            let mut s = engine_solver();
            let m = s.declare_array("m", 64, 8);
            let p = s.declare_bv("p", 64);
            let val = s.declare_bv("val", width);
            let a = store_word(s.terms_mut(), m, p, val, endian);
            let mut b = m;
            let bytes = width / 8;
            for i in (0..bytes).rev() {
                let off = s.bv_u64(u64::from(i), 64);
                let addr = s.bvadd(p, off);
                let bi = if endian == Endian::Little { i } else { bytes - 1 - i };
                let byte = s.extract(val, 8 * bi + 7, 8 * bi);
                b = s.store(b, addr, byte);
            }
            if bytes > 1 {
                assert_ne!(a, b, "descending store order keeps w={width} {endian:?} distinct structurally");
            }
            let res = assert_finite_eq_sat(s, a, b, &ForwardConfig::default(), |t, _| t.tt());
            assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "w={width} {endian:?}: {res:?}");
        }
    }

    for &(total, lanes) in &[(128u32, 4u32), (256u32, 8u32)] {
        for &endian in &[Endian::Little, Endian::Big] {
            let mut s = engine_solver();
            let m = s.declare_array("m", 64, 8);
            let p = s.declare_bv("p", 64);
            let full = s.declare_bv("full", total);
            let a = store_word(s.terms_mut(), m, p, full, endian);
            let mut b = m;
            for mem_lane in (0..lanes).rev() {
                let lane = if endian == Endian::Little { mem_lane } else { lanes - 1 - mem_lane };
                let off = s.bv_u64(u64::from(mem_lane * 4), 64);
                let addr = s.bvadd(p, off);
                let word = s.extract(full, 32 * lane + 31, 32 * lane);
                b = store_word(s.terms_mut(), b, addr, word, endian);
            }
            assert_ne!(a, b, "reversed store order should keep a != b structurally");
            let outcome = s.visible_ram_diff(a, b, |t, _| t.tt());
            let RamDiffOutcome::Finite { diff, stats } = outcome else {
                panic!("expected Finite for {lanes}x32 vs {total}");
            };
            assert_eq!(stats.finite_diff_fired, 1);
            assert_eq!(stats.support_size, (total / 8) as usize);
            s.assert(diff);
            let res = s.check_sat();
            assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)), "{lanes}x32 {endian:?}: {res:?}");
            assert_eq!(s.last_check_telemetry().fresh_gates, 0, "matching split/merged should simplify cleanly");
            assert_eq!(s.last_check_telemetry().refinements_array, 0);

            let mut s2 = engine_solver();
            let m = s2.declare_array("m", 64, 8);
            let p = s2.declare_bv("p", 64);
            let full = s2.declare_bv("full", total);
            let a = store_word(s2.terms_mut(), m, p, full, endian);
            let one = s2.bv_u64(1, total);
            let flipped = s2.bvxor(full, one);
            let mut b = m;
            for lane in 0..lanes {
                let mem_lane = if endian == Endian::Little { lane } else { lanes - 1 - lane };
                let off = s2.bv_u64(u64::from(mem_lane * 4), 64);
                let addr = s2.bvadd(p, off);
                let word = s2.extract(flipped, 32 * lane + 31, 32 * lane);
                b = store_word(s2.terms_mut(), b, addr, word, endian);
            }
            let res = assert_finite_eq_sat(s2, a, b, &ForwardConfig::default(), |t, _| t.tt());
            assert!(matches!(res, SolveResult::Sat(_)), "flipped {lanes}x32 {endian:?}: {res:?}");
        }
    }

    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let v = s.declare_bv("v", 32);
    let a = store_word(s.terms_mut(), m, p, v, Endian::Little);
    let b = store_word(s.terms_mut(), m, p, v, Endian::Big);
    let res = assert_finite_eq_sat(s, a, b, &ForwardConfig::default(), |t, _| t.tt());
    assert!(matches!(res, SolveResult::Sat(_)));
}

#[test]
fn offsets_wraparound_alignment_and_zext_non_distribution() {
    for &w in &[8u32, 16, 32, 64] {
        let mut s = engine_solver();
        let m = s.declare_array("m", w, 8);
        let base = s.declare_bv("base", w);
        let v1 = s.declare_bv("v1", 8);
        let v2 = s.declare_bv("v2", 8);
        let max_t = s.bv(BvVal::ones(w));
        let one = s.bv_u64(1, w);
        let wm1 = s.bv_u64(u64::from(w - 1), w);
        let ww = s.bv_u64(u64::from(w), w);
        let zero = s.bv_zero(w);
        let offs = [zero, one, wm1, ww];
        for &off in &offs {
            let addr = s.bvadd(base, off);
            let addr_max = s.bvadd(addr, max_t);
            let wrapped = s.bvadd(addr_max, one);
            assert_eq!(address::classify_address_pair(s.terms(), addr, wrapped), AddressRelation::Same);
            if w > 1 {
                let addr_next = s.bvadd(addr, one);
                assert_eq!(address::classify_address_pair(s.terms(), addr, addr_next), AddressRelation::Different);
            }
        }
        let base_max = s.bvadd(base, max_t);
        let wrapped_base = s.bvadd(base_max, one);
        let other_idx = s.declare_bv("other_idx", w);
        let other_val = s.declare_bv("other_val", 8);
        let a0 = s.store(m, base, v1);
        let a1 = s.store(a0, other_idx, other_val);
        let a = s.store(a1, wrapped_base, v2);
        let b0 = s.store(m, other_idx, other_val);
        let b = s.store(b0, base, v2);
        assert_ne!(a, b);
        let outcome = s.visible_ram_diff(a, b, |t, _| t.tt());
        let RamDiffOutcome::Finite { diff, stats } = outcome else {
            panic!("expected Finite");
        };
        assert_eq!(stats.finite_diff_fired, 1);
        assert_eq!(stats.support_size, 2);
        s.assert(diff);
        assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    }

    // zext(x + 1) vs zext(x) + 1 must NOT be conflated.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let x = s.declare_bv("x", 8);
    let v1 = s.bv_u64(0xaa, 8);
    let one8 = s.bv_u64(1, 8);
    let one64 = s.bv_u64(1, 64);
    let x_plus_1 = s.bvadd(x, one8);
    let a1 = s.zext(x_plus_1, 56);
    let zext_x = s.zext(x, 56);
    let a2 = s.bvadd(zext_x, one64);
    assert_eq!(address::classify_address_pair(s.terms(), a1, a2), AddressRelation::MayAlias);
    let ram_a = s.store(m, a1, v1);
    let ram_b = s.store(m, a2, v1);
    let outcome = s.visible_ram_diff(ram_a, ram_b, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, stats } = outcome else {
        panic!("expected Finite");
    };
    assert_eq!(stats.support_size, 2, "must not deduplicate zext(x+1) with zext(x)+1");
    assert!(stats.alias.may_alias >= 1);
    s.push();
    s.assert(diff);
    let res = s.check_sat();
    assert!(matches!(res, SolveResult::Sat(_)), "x=0xff must distinguish zext(x+1) from zext(x)+1");
    if let SolveResult::Sat(model) = res {
        assert_eq!(model.eval_bv(s.terms(), x).and_then(|v| v.to_u64()), Some(0xff));
    }
    s.pop(1);
    let ff8 = s.bv_u64(0xff, 8);
    let is_wrap = s.eq(x, ff8);
    let not_wrap = s.not(is_wrap);
    s.assert(not_wrap);
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));

    // Symbolic alignment and canonical predicate reuse across neighboring bytes.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let q = s.declare_bv("q", 64);
    let v = s.declare_bv("v", 32);
    let align_p = s.aligned(p, 4);
    let align_q = s.aligned(q, 4);
    let a = store_word(s.terms_mut(), m, p, v, Endian::Little);
    let b = store_word(s.terms_mut(), m, q, v, Endian::Little);
    let outcome = s.visible_ram_diff(a, b, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, stats } = outcome else {
        panic!("expected Finite");
    };
    assert!(stats.alias_pred_reused > 0, "neighboring byte accesses must share alias predicates: {stats:?}");
    let same_pq = s.eq(p, q);
    s.push();
    s.assert(align_p);
    s.assert(align_q);
    s.assert(same_pq);
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    s.pop(1);
    s.assert(align_p);
    s.assert(align_q);
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
}

#[test]
fn overlapping_copies_overwritten_bytes_and_forwarding_reads() {
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let src = s.declare_bv("src", 64);
    let two = s.bv_u64(2, 64);
    let dst = s.bvadd(src, two);

    let mut fwd = m;
    for i in 0..4u64 {
        let off = s.bv_u64(i, 64);
        let raddr = s.bvadd(src, off);
        let waddr = s.bvadd(dst, off);
        let b = s.select(fwd, raddr);
        fwd = s.store(fwd, waddr, b);
    }
    let mut bwd = m;
    for i in (0..4u64).rev() {
        let off = s.bv_u64(i, 64);
        let raddr = s.bvadd(src, off);
        let waddr = s.bvadd(dst, off);
        let b = s.select(m, raddr);
        bwd = s.store(bwd, waddr, b);
    }
    let res = assert_finite_eq_sat(s, fwd, bwd, &ForwardConfig::default(), |t, _| t.tt());
    assert!(matches!(res, SolveResult::Sat(_)), "forward vs backward overlapping copy must diverge");

    // Dead overwritten byte with symbolic intervening store must NOT cause false divergence.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let q = s.declare_bv("q", 64);
    let old = s.declare_bv("old", 8);
    let other = s.declare_bv("other", 8);
    let final_v = s.declare_bv("final_v", 8);
    let a1 = s.store(m, p, old);
    let a2 = s.store(a1, q, other);
    let a = s.store(a2, p, final_v);
    let b1 = s.store(m, q, other);
    let b = s.store(b1, p, final_v);
    let outcome = s.visible_ram_diff(a, b, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, stats } = outcome else {
        panic!("expected Finite");
    };
    assert_eq!(stats.finite_diff_fired, 1);
    assert_eq!(stats.support_size, 2);
    assert!(stats.alias_pred_reused >= 1);
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    assert_eq!(s.last_check_telemetry().fresh_gates, 0);

    // Memoized forwarding round-trip on multi-byte LE read over store chain.
    let mut t = Terms::new();
    let m = t.declare_array("m", 64, 8);
    let p = t.declare_bv("p", 64);
    let v = t.declare_bv("v", 32);
    let ram = store_word(&mut t, m, p, v, Endian::Little);
    let mut ctx = ForwardContext::new(ForwardConfig::default());
    let read_le = load_word_via_forward(&mut ctx, &mut t, ram, p, 32, Endian::Little);
    let read_le_again = load_word_via_forward(&mut ctx, &mut t, ram, p, 32, Endian::Little);
    assert_eq!(read_le, v);
    assert_eq!(read_le_again, v);
    assert!(ctx.stats().forward_memo_hits >= 4);
    assert!(ctx.stats().alias.same >= 4);
    assert!(ctx.stats().alias.different >= 4);
}

#[test]
fn guarded_stores_visibility_boundaries_and_unrelated_bases() {
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let q = s.declare_bv("q", 64);
    let g = s.declare_bool("g");
    let v1 = s.bv_u64(0x42, 8);
    let v2 = s.bv_u64(0x99, 8);
    let sp = s.store(m, p, v1);
    let sq = s.store(m, q, v2);
    let a = s.ite(g, sp, sq);
    let b = sq;
    let outcome = s.visible_ram_diff(a, b, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, stats } = outcome else {
        panic!("expected Finite with guarded stores enabled");
    };
    assert_eq!(stats.finite_diff_fired, 1);
    assert_eq!(stats.support_size, 2);
    s.push();
    let not_g = s.not(g);
    s.assert(not_g);
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));
    s.pop(1);
    s.assert(g);
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));

    let no_guard = ForwardConfig { allow_guarded_stores: false, ..ForwardConfig::default() };
    let fallback = s.visible_ram_diff_with_config(a, b, &no_guard, |t, _| t.tt());
    assert!(matches!(fallback, RamDiffOutcome::Fallback { reason: RamDiffFallback::GuardedArray, .. }));
    assert_eq!(s.last_ram_diff_stats().last_fallback, Some(RamDiffFallback::GuardedArray));

    // Private visibility boundary: difference strictly inside private window => Unsat.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let sp = s.declare_bv("sp", 64);
    let four = s.bv_u64(4, 64);
    let sp4 = s.bvadd(sp, four);
    let va = s.bv_u64(0x1122_3344, 32);
    let vb = s.bv_u64(0x5566_7788, 32);
    let a = store_word(s.terms_mut(), m, sp4, va, Endian::Little);
    let b = store_word(s.terms_mut(), m, sp4, vb, Endian::Little);
    let res = assert_finite_eq_sat(s, a, b, &ForwardConfig::default(), |t, k| private_window(t, k, sp, 16));
    assert!(matches!(res, SolveResult::Unsat(UnsatCert::SmtUnsat)));

    // 1-byte difference outside private window => Sat.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let sp = s.declare_bv("sp", 64);
    let sixteen = s.bv_u64(16, 64);
    let sp16 = s.bvadd(sp, sixteen);
    let b1 = s.bv_u64(0x01, 8);
    let b2 = s.bv_u64(0x02, 8);
    let a = s.store(m, sp16, b1);
    let b = s.store(m, sp16, b2);
    let res = assert_finite_eq_sat(s, a, b, &ForwardConfig::default(), |t, k| private_window(t, k, sp, 16));
    assert!(matches!(res, SolveResult::Sat(_)));

    // Unrelated array bases must decline and never return false Unsat.
    let mut s = engine_solver();
    let m1 = s.declare_array("m1", 64, 8);
    let m2 = s.declare_array("m2", 64, 8);
    let p = s.declare_bv("p", 64);
    let v = s.bv_u64(0x77, 8);
    let a = s.store(m1, p, v);
    let b = s.store(m2, p, v);
    let out = s.visible_ram_diff(a, b, |t, _| t.tt());
    assert!(matches!(out, RamDiffOutcome::Fallback { reason: RamDiffFallback::UnrelatedBases, .. }));
    let wdiff = s.visible_ram_diff_or_witness(a, b, "w", &ForwardConfig::default(), |t, _| t.tt());
    assert!(matches!(wdiff, VisibleDiffFormula::PositiveWitness { .. }));
    s.assert(wdiff.term());
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
    assert_eq!(s.ram_diff_stats().fallback_count, 2);
}

#[test]
fn exhaustive_small_width_differential_against_all_indices_and_witness() {
    let mut rng = Rng::new(0x52_0001_u64);
    let mut checked = 0usize;
    for &idx_w in &[3u32, 4, 5] {
        let mask = (1u64 << idx_w) - 1;
        for case in 0..16usize {
            let mut s = engine_solver();
            let base = s.declare_array("m", idx_w, 8);
            let p = s.declare_bv("p", idx_w);
            let q = s.declare_bv("q", idx_w);
            let g = s.declare_bool("g");
            let lo = s.declare_bv("lo", idx_w);
            let win_size = (rng.below(mask) + 1).min(mask);
            let steps_a = 1 + (rng.below(4) as usize);
            let steps_b = 1 + (rng.below(4) as usize);

            let mut build_chain = |s: &mut Solver, mut arr: Term, steps: usize, guarded: bool| {
                for _ in 0..steps {
                    let src_base = if rng.bool() { p } else { q };
                    let off = s.bv_u64(rng.below(mask + 1), idx_w);
                    let addr = s.bvadd(src_base, off);
                    let val = if rng.bool() {
                        s.bv_u64(rng.below(256), 8)
                    } else {
                        let roff = s.bv_u64(rng.below(mask + 1), idx_w);
                        let raddr = s.bvadd(p, roff);
                        s.select(arr, raddr)
                    };
                    let written = s.store(arr, addr, val);
                    arr = if guarded && rng.below(3) == 0 { s.ite(g, written, arr) } else { written };
                }
                arr
            };

            let a = build_chain(&mut s, base, steps_a, case % 2 == 0);
            let b = build_chain(&mut s, base, steps_b, case % 3 == 0);
            let p_val = s.bv_u64(rng.below(mask + 1), idx_w);
            let q_val = s.bv_u64(rng.below(mask + 1), idx_w);
            let lo_val = s.bv_u64(rng.below(mask + 1), idx_w);
            let use_constraints = case % 4 != 0;

            let cfg = ForwardConfig::default();
            let outcome = s.visible_ram_diff_with_config(a, b, &cfg, |t, k| private_window(t, k, lo, win_size));
            let RamDiffOutcome::Finite { diff: finite, .. } = outcome else {
                panic!("expected Finite on small-width case w={idx_w} case={case}");
            };
            let explicit = explicit_all_indices_diff(s.terms_mut(), a, b, |t, k| private_window(t, k, lo, win_size));
            let witness = legacy_visible_diff(s.terms_mut(), a, b, "k_leg", |t, k| private_window(t, k, lo, win_size));

            if use_constraints {
                let ep = s.eq(p, p_val);
                let eq_q = s.eq(q, q_val);
                let elo = s.eq(lo, lo_val);
                s.assert(ep);
                s.assert(eq_q);
                s.assert(elo);
            }
            s.push();
            let mismatch = s.xor(finite, explicit);
            s.assert(mismatch);
            let eq_res = s.check_sat();
            assert!(
                matches!(eq_res, SolveResult::Unsat(UnsatCert::SmtUnsat)),
                "w={idx_w} case={case} finite != explicit: {eq_res:?}"
            );
            s.pop(1);

            s.push();
            s.assert(finite);
            let f_sat = s.check_sat().status();
            s.pop(1);
            s.push();
            s.assert(witness);
            let w_sat = s.check_sat().status();
            s.pop(1);
            assert_eq!(f_sat, w_sat, "w={idx_w} case={case} finite vs witness mismatch");
            checked += 1;
        }
    }
    assert_eq!(checked, 48);
}

#[test]
fn crossover_caps_and_term_limit_fall_back_soundly() {
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let v = s.declare_bv("v", 64);
    let a = store_word(s.terms_mut(), m, p, v, Endian::Little);
    let one64 = s.bv_u64(1, 64);
    let v_flip = s.bvxor(v, one64);
    let b = store_word(s.terms_mut(), m, p, v_flip, Endian::Little);
    let tiny_support = ForwardConfig { max_support: 4, ..ForwardConfig::default() };
    let out = s.visible_ram_diff_with_config(a, b, &tiny_support, |t, _| t.tt());
    assert!(matches!(out, RamDiffOutcome::Fallback { reason: RamDiffFallback::SupportLimit, .. }));
    let fallback = s.visible_ram_diff_or_witness(a, b, "w_sup", &tiny_support, |t, _| t.tt());
    assert!(matches!(fallback, VisibleDiffFormula::PositiveWitness { .. }));
    s.assert(fallback.term());
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));

    // max_support = 0 returns PositiveWitness whose negation is NOT exact forall.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let v1 = s.bv_u64(1, 8);
    let v2 = s.bv_u64(2, 8);
    let a = s.store(m, p, v1);
    let b = s.store(m, p, v2);
    let zero_support = ForwardConfig { max_support: 0, ..ForwardConfig::default() };
    let witness_formula = s.visible_ram_diff_or_witness(a, b, "w_pos", &zero_support, |t, _| t.tt());
    let VisibleDiffFormula::PositiveWitness { term: wterm, witness, stats } = witness_formula else {
        panic!("expected PositiveWitness when max_support = 0");
    };
    assert_eq!(stats.last_fallback, Some(RamDiffFallback::SupportLimit));
    s.push();
    s.assert(wterm);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));
    s.pop(1);
    // Negating a Skolem witness is satisfiable by picking witness != p, even though a != b.
    let neg_wterm = s.not(wterm);
    s.assert(neg_wterm);
    let neg_res = s.check_sat();
    assert!(matches!(neg_res, SolveResult::Sat(_)), "negated PositiveWitness must not claim Unsat");
    if let SolveResult::Sat(model) = neg_res {
        assert_ne!(model.eval_bv(s.terms(), witness), model.eval_bv(s.terms(), p));
    }

    // Exact non-identical zero-DAG-budget case: forward_nodes must stay 0 and fall back lazily.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let q = s.declare_bv("q", 64);
    let v1 = s.declare_bv("v1", 8);
    let v2 = s.declare_bv("v2", 8);
    let a0 = s.store(m, p, v1);
    let a = s.store(a0, q, v2);
    let b0 = s.store(m, q, v2);
    let b = s.store(b0, p, v1);
    assert_ne!(a, b);
    let tiny_dag = ForwardConfig { max_dag_nodes: 0, ..ForwardConfig::default() };
    let out = s.visible_ram_diff_with_config(a, b, &tiny_dag, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, stats } = out else {
        panic!("expected Finite");
    };
    assert_eq!(stats.finite_diff_fired, 1);
    assert_eq!(stats.forward_nodes, 0);
    assert!(stats.forward_fallbacks >= 1);
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)), "p == q && v1 != v2 diverges");

    // Zero-DAG-budget read of ite(g, m1, m2)[i] stays lazy (Kind::Select, forward_nodes == 0).
    let mut t = Terms::new();
    let m1 = t.declare_array("m1", 64, 8);
    let m2 = t.declare_array("m2", 64, 8);
    let idx = t.declare_bv("idx", 64);
    let g = t.declare_bool("g");
    let ite_arr = t.ite(g, m1, m2);
    let (r_ite, istats) = array::forward_select(&mut t, ite_arr, idx, &tiny_dag);
    assert_eq!(t.kind(r_ite), Kind::Select);
    assert_eq!(t.arg(r_ite, 0), ite_arr);
    assert_eq!(istats.forward_nodes, 0);
    assert_eq!(istats.forward_fallbacks, 1);

    let one8 = s.bv_u64(1, 8);
    let v2_flip = s.bvxor(v2, one8);
    let c = s.store(a0, q, v2_flip);
    let (r_cap, fstats) = array::forward_select(s.terms_mut(), c, p, &tiny_dag);
    assert_eq!(s.terms().kind(r_cap), Kind::Select);
    assert_eq!(fstats.forward_nodes, 0);
    assert_eq!(fstats.forward_fallbacks, 1);

    let tiny_depth = ForwardConfig { max_chain_depth: 1, ..ForwardConfig::default() };
    let out_d = s.visible_ram_diff_with_config(a, c, &tiny_depth, |t, _| t.tt());
    assert!(matches!(out_d, RamDiffOutcome::Fallback { reason: RamDiffFallback::DepthLimit, .. }));

    // Term limit fallback returns TermLimit cleanly.
    let mut s = Solver::with_config(Config { term_limit: 4, exhaustive_limit: 0, prop_steps: 0, ..Config::default() });
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let v1 = s.bv_u64(1, 8);
    let v2 = s.bv_u64(2, 8);
    let a = s.store(m, p, v1);
    let b = s.store(m, p, v2);
    assert!(s.terms().over_limit());
    let out_lim = s.visible_ram_diff(a, b, |t, _| t.tt());
    assert!(matches!(out_lim, RamDiffOutcome::Fallback { reason: RamDiffFallback::TermLimit, .. }));
}

#[test]
fn telemetry_table_finite_support_vs_legacy_witness() {
    type RowBuilder = fn(&mut Solver) -> (Term, Term, Option<(Term, u64)>);

    struct Row {
        label: &'static str,
        build: RowBuilder,
    }

    let rows = [
        Row {
            label: "4x32_vs_1x128_eq",
            build: |s| {
                let m = s.declare_array("m", 64, 8);
                let p = s.declare_bv("p", 64);
                let full = s.declare_bv("full", 128);
                let a = store_word(s.terms_mut(), m, p, full, Endian::Little);
                let mut b = m;
                for lane in (0..4u32).rev() {
                    let off = s.bv_u64(u64::from(lane * 4), 64);
                    let addr = s.bvadd(p, off);
                    let w = s.extract(full, 32 * lane + 31, 32 * lane);
                    b = store_word(s.terms_mut(), b, addr, w, Endian::Little);
                }
                assert_ne!(a, b);
                (a, b, None)
            },
        },
        Row {
            label: "8x32_vs_1x256_eq",
            build: |s| {
                let m = s.declare_array("m", 64, 8);
                let p = s.declare_bv("p", 64);
                let full = s.declare_bv("full", 256);
                let a = store_word(s.terms_mut(), m, p, full, Endian::Little);
                let mut b = m;
                for lane in (0..8u32).rev() {
                    let off = s.bv_u64(u64::from(lane * 4), 64);
                    let addr = s.bvadd(p, off);
                    let w = s.extract(full, 32 * lane + 31, 32 * lane);
                    b = store_word(s.terms_mut(), b, addr, w, Endian::Little);
                }
                assert_ne!(a, b);
                (a, b, None)
            },
        },
        Row {
            label: "sym_alias_8B_private",
            build: |s| {
                let m = s.declare_array("m", 64, 8);
                let sp = s.declare_bv("sp", 64);
                let v = s.declare_bv("v", 64);
                let eight = s.bv_u64(8, 64);
                let sp8 = s.bvadd(sp, eight);
                let nv = s.bvnot(v);
                let a = store_word(s.terms_mut(), m, sp8, v, Endian::Little);
                let b = store_word(s.terms_mut(), m, sp8, nv, Endian::Little);
                (a, b, Some((sp, 32)))
            },
        },
        Row {
            label: "dead_overwrite_sym",
            build: |s| {
                let m = s.declare_array("m", 64, 8);
                let p = s.declare_bv("p", 64);
                let q = s.declare_bv("q", 64);
                let old = s.declare_bv("old", 8);
                let other = s.declare_bv("other", 8);
                let fin = s.declare_bv("fin", 8);
                let a0 = s.store(m, p, old);
                let a1 = s.store(a0, q, other);
                let a = s.store(a1, p, fin);
                let b0 = s.store(m, q, other);
                let b = s.store(b0, p, fin);
                (a, b, None)
            },
        },
        Row {
            label: "overlap_4B_copy_sat",
            build: |s| {
                let m = s.declare_array("m", 64, 8);
                let src = s.declare_bv("src", 64);
                let two = s.bv_u64(2, 64);
                let dst = s.bvadd(src, two);
                let mut fwd = m;
                for i in 0..4u64 {
                    let off = s.bv_u64(i, 64);
                    let raddr = s.bvadd(src, off);
                    let waddr = s.bvadd(dst, off);
                    let b = s.select(fwd, raddr);
                    fwd = s.store(fwd, waddr, b);
                }
                let mut bwd = m;
                for i in (0..4u64).rev() {
                    let off = s.bv_u64(i, 64);
                    let raddr = s.bvadd(src, off);
                    let waddr = s.bvadd(dst, off);
                    let b = s.select(m, raddr);
                    bwd = s.store(bwd, waddr, b);
                }
                (fwd, bwd, None)
            },
        },
    ];

    eprintln!(
        "\nS2.1 table: {:<22} | {:>5} {:>5} {:>7} {:>7} | {:>6} {:>6} {:>7} {:>7}",
        "case", "supp", "reus", "f_gate", "l_gate", "f_arr", "l_arr", "f_tick", "l_tick"
    );
    for row in rows {
        let mut sf = engine_solver();
        let (a, b, win) = (row.build)(&mut sf);
        let out = sf.visible_ram_diff(a, b, |t, k| match win {
            Some((sp, sz)) => private_window(t, k, sp, sz),
            None => t.tt(),
        });
        let RamDiffOutcome::Finite { diff, stats } = out else {
            panic!("expected Finite for {}", row.label);
        };
        sf.assert(diff);
        let rf = sf.check_sat();
        let tf = sf.last_check_telemetry().clone();

        let mut sl = engine_solver();
        let (a, b, win) = (row.build)(&mut sl);
        let wdiff = legacy_visible_diff(sl.terms_mut(), a, b, "k", |t, k| match win {
            Some((sp, sz)) => private_window(t, k, sp, sz),
            None => t.tt(),
        });
        sl.assert(wdiff);
        let rl = sl.check_sat();
        let tl = sl.last_check_telemetry().clone();

        assert_eq!(rf.status(), rl.status(), "status mismatch on {}", row.label);
        eprintln!(
            "S2.1 table: {:<22} | {:>5} {:>5} {:>7} {:>7} | {:>6} {:>6} {:>7} {:>7}",
            row.label,
            stats.support_size,
            stats.alias_pred_reused,
            tf.fresh_gates,
            tl.fresh_gates,
            tf.refinements_array,
            tl.refinements_array,
            tf.cdcl_ticks,
            tl.cdcl_ticks
        );
    }
}

#[test]
#[should_panic(expected = "ForwardContext used across distinct Terms arenas")]
fn forward_context_rejects_cross_arena_terms() {
    let mut t1 = Terms::new();
    let mut t2 = Terms::new();
    let m1 = t1.declare_array("m1", 64, 8);
    let p1 = t1.declare_bv("p1", 64);
    let m2 = t2.declare_array("m2", 64, 8);
    let p2 = t2.declare_bv("p2", 64);
    let mut ctx = ForwardContext::for_terms(&t1, ForwardConfig::default());
    let _ = ctx.select(&mut t1, m1, p1);
    let _ = ctx.select(&mut t2, m2, p2);
}

#[test]
fn review_regressions_mixed_stops_guarded_tails_boundaries_and_rom_tails() {
    // Mixed `stop` values on the same ForwardContext stay isolated.
    let mut t = Terms::new();
    let m = t.declare_array("m", 64, 8);
    let p = t.declare_bv("p", 64);
    let q = t.declare_bv("q", 64);
    let v1 = t.declare_bv("v1", 8);
    let v2 = t.declare_bv("v2", 8);
    let mid = t.store(m, p, v1);
    let top = t.store(mid, q, v2);
    let mut ctx = ForwardContext::for_terms(&t, ForwardConfig::default());
    let stopped = ctx.select_with_stop(&mut t, top, p, Some(mid));
    let full = ctx.select_with_stop(&mut t, top, p, None);
    assert_ne!(stopped, full);
    assert_eq!(t.kind(stopped), Kind::Ite);
    assert_eq!(t.kind(t.arg(stopped, 2)), Kind::Select);
    assert_eq!(t.arg(t.arg(stopped, 2), 0), mid);
    assert_eq!(t.arg(full, 2), v1);

    // Nested multi-guard Ite writing different values to the same index.
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let g1 = s.declare_bool("g1");
    let g2 = s.declare_bool("g2");
    let b1 = s.bv_u64(1, 8);
    let b2 = s.bv_u64(2, 8);
    let b3 = s.bv_u64(3, 8);
    let s1 = s.store(m, p, b1);
    let s2 = s.store(m, p, b2);
    let s3 = s.store(m, p, b3);
    let inner = s.ite(g2, s1, s2);
    let nested = s.ite(g1, inner, s3);
    let out = s.visible_ram_diff(nested, s1, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, stats } = out else {
        panic!("expected Finite on nested guarded ite");
    };
    assert_eq!(stats.support_size, 1);
    let both = s.and2(g1, g2);
    let not_both = s.not(both);
    let mismatch = s.xor(diff, not_both);
    s.assert(mismatch);
    assert!(matches!(s.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));

    // allow_guarded_stores = false still succeeds when the Ite is AT the common tail.
    let mut s = engine_solver();
    let m1 = s.declare_array("m1", 64, 8);
    let m2 = s.declare_array("m2", 64, 8);
    let g = s.declare_bool("g");
    let p = s.declare_bv("p", 64);
    let b1 = s.bv_u64(0x11, 8);
    let b2 = s.bv_u64(0x22, 8);
    let tail = s.ite(g, m1, m2);
    let a = s.store(tail, p, b1);
    let b = s.store(tail, p, b2);
    let no_guard = ForwardConfig { allow_guarded_stores: false, ..ForwardConfig::default() };
    let out = s.visible_ram_diff_with_config(a, b, &no_guard, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, .. } = out else {
        panic!("expected Finite when Ite is at common tail: {out:?}");
    };
    s.assert(diff);
    assert!(matches!(s.check_sat(), SolveResult::Sat(_)));

    // Exact off-by-one boundary tests for max_support, max_chain_depth, and max_dag_nodes.
    let mut t = Terms::new();
    let m = t.declare_array("m", 64, 8);
    let p = t.declare_bv("p", 64);
    let q = t.declare_bv("q", 64);
    let v1 = t.declare_bv("v1", 8);
    let v2 = t.declare_bv("v2", 8);
    let s1 = t.store(m, p, v1);
    let s2 = t.store(s1, q, v2);
    let sup_ok = ForwardConfig { max_support: 2, ..ForwardConfig::default() };
    let sup_fail = ForwardConfig { max_support: 1, ..ForwardConfig::default() };
    assert!(matches!(
        array::visible_ram_diff_with_config(&mut t, s2, m, &sup_ok, |t, _| t.tt()),
        RamDiffOutcome::Finite { .. }
    ));
    assert!(matches!(
        array::visible_ram_diff_with_config(&mut t, s2, m, &sup_fail, |t, _| t.tt()),
        RamDiffOutcome::Fallback { reason: RamDiffFallback::SupportLimit, .. }
    ));

    let dep_ok = ForwardConfig { max_chain_depth: 2, ..ForwardConfig::default() };
    let dep_fail = ForwardConfig { max_chain_depth: 1, ..ForwardConfig::default() };
    assert!(matches!(
        array::visible_ram_diff_with_config(&mut t, s2, m, &dep_ok, |t, _| t.tt()),
        RamDiffOutcome::Finite { .. }
    ));
    assert!(matches!(
        array::visible_ram_diff_with_config(&mut t, s2, m, &dep_fail, |t, _| t.tt()),
        RamDiffOutcome::Fallback { reason: RamDiffFallback::DepthLimit, .. }
    ));

    // Fresh store so the ITE emitted by `dag_ok` is newly interned rather than reused from above.
    let mut tf = Terms::new();
    let mf = tf.declare_array("mf", 64, 8);
    let pf = tf.declare_bv("pf", 64);
    let qf = tf.declare_bv("qf", 64);
    let v1f = tf.declare_bv("v1f", 8);
    let v2f = tf.declare_bv("v2f", 8);
    let s1f = tf.store(mf, pf, v1f);
    let s2f = tf.store(s1f, qf, v2f);
    let dag_ok = ForwardConfig { max_dag_nodes: 1, ..ForwardConfig::default() };
    let dag_fail = ForwardConfig { max_dag_nodes: 0, ..ForwardConfig::default() };
    let (_, ok_stats) = array::forward_select(&mut tf, s2f, pf, &dag_ok);
    let (_, fail_stats) = array::forward_select(&mut tf, s2f, pf, &dag_fail);
    assert_eq!(ok_stats.forward_nodes, 1);
    assert_eq!(ok_stats.forward_fallbacks, 0);
    assert_eq!(fail_stats.forward_nodes, 0);
    assert_eq!(fail_stats.forward_fallbacks, 1);

    // Support dedup records non-Same alias comparisons too.
    let mut t = Terms::new();
    let m = t.declare_array("m", 64, 8);
    let p = t.declare_bv("p", 64);
    let q = t.declare_bv("q", 64);
    let one = t.bv_u64(1, 64);
    let p1 = t.bvadd(p, one);
    let v = t.bv_u64(7, 8);
    let s1 = t.store(m, p, v);
    let s2 = t.store(s1, p1, v);
    let s3 = t.store(s2, q, v);
    let out = array::visible_ram_diff(&mut t, s3, m, |t, _| t.tt());
    let RamDiffOutcome::Finite { stats, .. } = out else {
        panic!("expected Finite");
    };
    assert!(stats.alias.different >= 1);
    assert!(stats.alias.may_alias >= 1);

    // Shared vs distinct non-overlay ROM tails, and overlay RomArray => NonStoreNode.
    let mut t = Terms::new();
    let rom1 = t.add_rom(RomTable::new(0x1000, vec![1, 2, 3, 4]));
    let rom2 = t.add_rom(RomTable::new(0x2000, vec![5, 6, 7, 8]));
    let mask = t.add_rom(RomTable::new(0x1000, vec![0xff, 0, 0, 0]));
    let r1 = t.rom_array(rom1, 64, None);
    let r2 = t.rom_array(rom2, 64, None);
    let base = t.declare_array("base", 64, 8);
    let overlay = t.rom_array(rom1, 64, Some((mask, base)));
    let p = t.declare_bv("p", 64);
    let q = t.declare_bv("q", 64);
    let v1 = t.bv_u64(9, 8);
    let v2 = t.bv_u64(10, 8);
    let rs1 = t.store(r1, p, v1);
    let rs2 = t.store(r1, q, v2);
    let rs_other = t.store(r2, p, v1);
    assert!(matches!(array::visible_ram_diff(&mut t, rs1, rs2, |t, _| t.tt()), RamDiffOutcome::Finite { .. }));
    assert!(matches!(
        array::visible_ram_diff(&mut t, rs1, rs_other, |t, _| t.tt()),
        RamDiffOutcome::Fallback { reason: RamDiffFallback::UnrelatedBases, .. }
    ));
    let os = t.store(overlay, p, v1);
    let bs = t.store(base, p, v1);
    assert!(matches!(
        array::visible_ram_diff(&mut t, os, bs, |t, _| t.tt()),
        RamDiffOutcome::Fallback { reason: RamDiffFallback::NonStoreNode, .. }
    ));

    // Simplified forwarding (`store(const_array(v), j, v)[i]` -> `v`) consumes 0 forward_nodes.
    let mut t = Terms::new();
    let v = t.declare_bv("v", 8);
    let i = t.declare_bv("i", 64);
    let j = t.declare_bv("j", 64);
    let ca = t.const_array(64, v);
    let sw = t.store(ca, j, v);
    let (read, rstats) = array::forward_select(&mut t, sw, i, &ForwardConfig::default());
    assert_eq!(read, v);
    assert_eq!(rstats.forward_nodes, 0, "no-op forwarding ite must not consume forward_nodes");

    // Deep guarded Ite chain solved lazily under max_dag_nodes = 0 and via certified_cnf()
    // without overflowing the stack (200 guarded writes = 401 array nodes <= MAX_POSTDOM_NODES).
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let base_p = s.declare_bv("base_p", 64);
    let mut guarded = m;
    for step in 0..200u64 {
        let g = s.declare_bool(&format!("g_{step}"));
        let val = s.bv_u64(step & 0xff, 8);
        let wr = s.store(guarded, base_p, val);
        guarded = s.ite(g, wr, guarded);
    }
    let zero_dag = ForwardConfig { max_dag_nodes: 0, max_chain_depth: 512, ..ForwardConfig::default() };
    let out = s.visible_ram_diff_with_config(guarded, m, &zero_dag, |t, _| t.tt());
    let RamDiffOutcome::Finite { diff, stats } = out else {
        panic!("expected Finite on deep guarded chain: {out:?}");
    };
    assert_eq!(stats.forward_nodes, 0);
    s.assert(diff);
    let res = s.check_sat();
    assert!(matches!(res, SolveResult::Sat(_)), "deep guarded chain lazy solve: {res:?}");
    let cert = s.certified_cnf(16).expect("certified_cnf on deep guarded chain must not overflow");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
    cdcl.ensure_vars(cert.cnf().num_vars());
    for cl in cert.cnf().clauses() {
        cdcl.add_clause(cl);
    }
    assert_eq!(cdcl.solve(), sat_types::Status::Sat);

    // 4,000-layer guarded Ite chain read lazily under max_dag_nodes = 0: would overflow
    // recursive Terms::select, must succeed cleanly via iterative single-layer peeling.
    let mut s_deep = engine_solver();
    let m_d = s_deep.declare_array("m_d", 64, 8);
    let p_d = s_deep.declare_bv("p_d", 64);
    let mut cur = m_d;
    for step in 0..4_000u64 {
        let g = s_deep.declare_bool(&format!("gd_{step}"));
        let val = s_deep.bv_u64(step & 0xff, 8);
        let wr = s_deep.store(cur, p_d, val);
        cur = s_deep.ite(g, wr, cur);
    }
    let zero_d = ForwardConfig { max_dag_nodes: 0, max_chain_depth: 0, ..ForwardConfig::default() };
    let (raw_read, rd_stats) = array::forward_select(s_deep.terms_mut(), cur, p_d, &zero_d);
    assert_eq!(s_deep.terms().kind(raw_read), Kind::Select);
    assert_eq!(rd_stats.forward_nodes, 0);
    let m_read = s_deep.select(m_d, p_d);
    let same = s_deep.eq(raw_read, m_read);
    let neq = s_deep.not(same);
    s_deep.assert(neq);
    assert!(matches!(s_deep.check_sat(), SolveResult::Sat(_)));

    // Substituting `i = 1` into a raw read of `store(deep_4000_ite, 0, v)[i]` must stay
    // unexpanded through `Store` (no recursive `Terms::select` overflow) and solve exactly.
    let mut s_sub = engine_solver();
    let m_s = s_sub.declare_array("m_s", 64, 8);
    let zero64 = s_sub.bv_zero(64);
    let one64 = s_sub.bv_u64(1, 64);
    let sym_i = s_sub.declare_bv("sym_i", 64);
    let v_s = s_sub.bv_u64(0x5a, 8);
    let mut deep_ite = m_s;
    for step in 0..4_000u64 {
        let g = s_sub.declare_bool(&format!("gs_{step}"));
        let val = s_sub.bv_u64(step & 0xff, 8);
        let wr = s_sub.store(deep_ite, zero64, val);
        deep_ite = s_sub.ite(g, wr, deep_ite);
    }
    let wrapped = s_sub.store(deep_ite, zero64, v_s);
    let zero_sub = ForwardConfig { max_dag_nodes: 0, max_chain_depth: 0, ..ForwardConfig::default() };
    let (raw_wrapped, _) = array::forward_select(s_sub.terms_mut(), wrapped, sym_i, &zero_sub);
    assert_eq!(s_sub.terms().kind(raw_wrapped), Kind::Select);
    let substituted = s_sub.terms_mut().substitute_pairs(&[raw_wrapped], &[(sym_i, one64)])[0];
    assert_eq!(s_sub.terms().kind(substituted), Kind::Select);
    assert_eq!(s_sub.terms().arg(substituted, 0), wrapped);
    // Keep end-to-end solving fast while checking exact Unsat on a 200-layer `store(ite, 0, v)[1]`
    // (the 4,000-layer substitution above already guards against recursive `Terms::select` overflow).
    let mut s_sub_solve = engine_solver();
    let m_ss = s_sub_solve.declare_array("m_ss", 64, 8);
    let zero_ss = s_sub_solve.bv_zero(64);
    let one_ss = s_sub_solve.bv_u64(1, 64);
    let sym_i_ss = s_sub_solve.declare_bv("sym_i_ss", 64);
    let v_ss = s_sub_solve.bv_u64(0x5a, 8);
    let mut ite_ss = m_ss;
    for step in 0..200u64 {
        let g = s_sub_solve.declare_bool(&format!("gss_{step}"));
        let val = s_sub_solve.bv_u64(step & 0xff, 8);
        let wr = s_sub_solve.store(ite_ss, zero_ss, val);
        ite_ss = s_sub_solve.ite(g, wr, ite_ss);
    }
    let wrapped_ss = s_sub_solve.store(ite_ss, zero_ss, v_ss);
    let (raw_ss, _) = array::forward_select(s_sub_solve.terms_mut(), wrapped_ss, sym_i_ss, &zero_sub);
    let sub_ss = s_sub_solve.terms_mut().substitute_pairs(&[raw_ss], &[(sym_i_ss, one_ss)])[0];
    assert_eq!(s_sub_solve.terms().kind(sub_ss), Kind::Select);
    let m_ss_1 = s_sub_solve.select(m_ss, one_ss);
    let eq_ss_1 = s_sub_solve.eq(sub_ss, m_ss_1);
    let neq_ss_1 = s_sub_solve.not(eq_ss_1);
    s_sub_solve.assert(neq_ss_1);
    assert!(matches!(s_sub_solve.check_sat(), SolveResult::Unsat(UnsatCert::SmtUnsat)));

    // `ite(g, const_array(b + 3), const_array(b))[i]` with `b = x + ite(h, 1, 2)` must NOT
    // trigger `factor_ite`: at most 1 new term per forwarding reservation.
    let mut tf_dir = Terms::new();
    let x = tf_dir.declare_bv("x", 8);
    let h = tf_dir.declare_bool("h");
    let g = tf_dir.declare_bool("g");
    let idx = tf_dir.declare_bv("idx", 64);
    let c1 = tf_dir.bv_u64(1, 8);
    let c2 = tf_dir.bv_u64(2, 8);
    let c3 = tf_dir.bv_u64(3, 8);
    let delta = tf_dir.ite(h, c1, c2);
    let b = tf_dir.bvadd(x, delta);
    let b3 = tf_dir.bvadd(b, c3);
    let ca_b = tf_dir.const_array(64, b);
    let ca_b3 = tf_dir.const_array(64, b3);
    let ite_ca = tf_dir.ite(g, ca_b3, ca_b);
    let before = tf_dir.len();
    let cap1 = ForwardConfig { max_dag_nodes: 1, ..ForwardConfig::default() };
    let (res_dir, dir_stats) = array::forward_select(&mut tf_dir, ite_ca, idx, &cap1);
    assert_eq!(tf_dir.kind(res_dir), Kind::Ite);
    assert!(tf_dir.len() - before <= 1, "expected at most 1 new node, got {}", tf_dir.len() - before);
    assert!(dir_stats.forward_nodes <= cap1.max_dag_nodes as u64);
    assert_eq!(dir_stats.forward_nodes, 1);

    // Substituting `g = true` into raw `Select(ite(g, overlay(deep_4000_ite), m), i)` must
    // keep the overlay base unexpanded (no recursive `Terms::select` overflow).
    let mut t_ov = Terms::new();
    let base_ov = t_ov.declare_array("base_ov", 64, 8);
    let m_ov = t_ov.declare_array("m_ov", 64, 8);
    let g_ov = t_ov.declare_bool("g_ov");
    let idx_ov = t_ov.declare_bv("idx_ov", 64);
    let zero_ov = t_ov.bv_zero(64);
    let mut deep_ov = base_ov;
    for step in 0..4_000u64 {
        let g = t_ov.declare_bool(&format!("go_{step}"));
        let val = t_ov.bv_u64(step & 0xff, 8);
        let wr = t_ov.store(deep_ov, zero_ov, val);
        deep_ov = t_ov.ite(g, wr, deep_ov);
    }
    let rom_vals = t_ov.add_rom(RomTable::new(0x1000, vec![0xaa]));
    let rom_free = t_ov.add_rom(RomTable::new(0x1000, vec![0xff]));
    let ov_arr = t_ov.rom_array(rom_vals, 64, Some((rom_free, deep_ov)));
    let ite_ov = t_ov.ite(g_ov, ov_arr, m_ov);
    let cap0 = ForwardConfig { max_dag_nodes: 0, max_chain_depth: 0, ..ForwardConfig::default() };
    let (raw_ov, _) = array::forward_select(&mut t_ov, ite_ov, idx_ov, &cap0);
    assert_eq!(t_ov.kind(raw_ov), Kind::Select);
    let tt = t_ov.tt();
    let sub_ov = t_ov.substitute_pairs(&[raw_ov], &[(g_ov, tt)])[0];
    // Overlay read lowers to `fixed | (Select(deep_ov, idx_ov) & mask)`, keeping `deep_ov` unexpanded.
    assert_eq!(t_ov.kind(sub_ov), Kind::BvOr);
    let masked = t_ov.args(sub_ov).iter().copied().find(|&x| t_ov.kind(x) == Kind::BvAnd).expect("overlay mask");
    let inner_read =
        t_ov.args(masked).iter().copied().find(|&x| t_ov.kind(x) == Kind::Select).expect("unexpanded read");
    assert_eq!(t_ov.arg(inner_read, 0), deep_ov);
}

#[test]
fn witness_fallback_deep_guarded_chain_stays_unexpanded() {
    let mut s = engine_solver();
    let m = s.declare_array("m", 64, 8);
    let p = s.declare_bv("p", 64);
    let mut cur = m;
    for step in 0..4_000u64 {
        let g = s.declare_bool(&format!("gw_{step}"));
        let val = s.bv_u64(step & 0xff, 8);
        let wr = s.store(cur, p, val);
        cur = s.ite(g, wr, cur);
    }
    let cfg = ForwardConfig { max_chain_depth: 128, ..ForwardConfig::default() };
    let formula = s.visible_ram_diff_or_witness(cur, m, "kw_deep", &cfg, |t, _| t.tt());
    let VisibleDiffFormula::PositiveWitness { term, witness, stats } = formula else {
        panic!("expected PositiveWitness when deep chain exceeds max_chain_depth");
    };
    assert_eq!(stats.last_fallback, Some(RamDiffFallback::DepthLimit));
    assert_eq!(s.terms().kind(term), Kind::Not);
    let eq = s.terms().arg(term, 0);
    assert_eq!(s.terms().kind(eq), Kind::Eq);
    let reads = [s.terms().arg(eq, 0), s.terms().arg(eq, 1)];
    for r in reads {
        assert_eq!(s.terms().kind(r), Kind::Select, "witness read must stay unexpanded");
        assert_eq!(s.terms().arg(r, 1), witness);
    }
    assert!(reads.iter().any(|&r| s.terms().arg(r, 0) == cur));
    assert!(reads.iter().any(|&r| s.terms().arg(r, 0) == m));
}

#[test]
fn deep_nested_rom_overlay_reads_iteratively() {
    let mut t = Terms::new();
    let base = t.declare_array("base_rom_ov", 64, 8);
    let idx = t.declare_bv("idx_rom_ov", 64);
    let vals = t.add_rom(RomTable::new(0x1000, vec![0x5a]));
    let free = t.add_rom(RomTable::new(0x1000, vec![0xff]));
    let mut cur = base;
    for _ in 0..4_000 {
        cur = t.rom_array(vals, 64, Some((free, cur)));
    }
    // ForwardContext::select with max_dag_nodes = 0 delegates to iterative select_unexpanded.
    let cap0 = ForwardConfig { max_dag_nodes: 0, max_chain_depth: 128, ..ForwardConfig::default() };
    let (read, stats) = array::forward_select(&mut t, cur, idx, &cap0);
    assert_eq!(stats.forward_nodes, 0);
    // Verify the outermost overlay lowered cleanly (`BvOr`) without overflowing the stack,
    // and check the `over_limit()` path returns an unexpanded `Select` on the outermost overlay.
    assert_eq!(t.kind(read), Kind::BvOr);
    let mut t_lim = Terms::new();
    let base_l = t_lim.declare_array("base_l", 64, 8);
    let idx_l = t_lim.declare_bv("idx_l", 64);
    let vals_l = t_lim.add_rom(RomTable::new(0x1000, vec![0x5a]));
    let free_l = t_lim.add_rom(RomTable::new(0x1000, vec![0xff]));
    let mut cur_l = base_l;
    for _ in 0..4_000 {
        cur_l = t_lim.rom_array(vals_l, 64, Some((free_l, cur_l)));
    }
    t_lim.set_limit(Some(0));
    let (raw_l, _) = array::forward_select(&mut t_lim, cur_l, idx_l, &cap0);
    assert_eq!(t_lim.kind(raw_l), Kind::Select);
    assert_eq!(t_lim.arg(raw_l, 0), cur_l);
}

#[test]
#[should_panic(expected = "expected a bit-vector term")]
fn forward_select_const_array_rejects_bool_index() {
    let mut t = Terms::new();
    let v = t.declare_bv("v", 8);
    let ca = t.const_array(8, v);
    let b = t.declare_bool("b");
    let _ = array::forward_select(&mut t, ca, b, &ForwardConfig::default());
}

#[test]
#[should_panic(expected = "select index width")]
fn forward_select_const_array_rejects_mismatched_bv_index_width() {
    let mut t = Terms::new();
    let v = t.declare_bv("v", 8);
    let ca = t.const_array(8, v);
    let idx16 = t.declare_bv("idx16", 16);
    let _ = array::forward_select(&mut t, ca, idx16, &ForwardConfig::default());
}

#[test]
fn masked_rom_select_created_under_term_limit_is_unsat_after_recovery() {
    let cap0 = ForwardConfig { max_dag_nodes: 0, max_chain_depth: 128, ..ForwardConfig::default() };
    let mut s = engine_solver();
    let base = s.declare_array("base_rom_rec", 64, 8);
    let vals = s.add_rom(RomTable::new(0x1000, vec![0x5a]));
    let free = s.add_rom(RomTable::new(0x1000, vec![0x00]));
    let rom = s.rom_array(vals, 64, Some((free, base)));
    let addr = s.bv_u64(0x1000, 64);

    // Construct the masked ROM read while over the term limit so it stays a raw Kind::Select.
    s.terms_mut().set_limit(Some(0));
    let (read, _) = array::forward_select(s.terms_mut(), rom, addr, &cap0);
    assert_eq!(s.terms().kind(read), Kind::Select);
    assert_eq!(s.terms().arg(read, 0), rom);

    // Recover by raising the term limit, assert read == 0, and verify both paths prove Unsat.
    s.config_mut().term_limit = Config::default().term_limit;
    s.terms_mut().set_limit(None);
    let zero = s.bv_u64(0, 8);
    let eq_zero = s.eq(read, zero);
    s.assert(eq_zero);

    assert!(matches!(s.check_sat(), SolveResult::Unsat(_)), "solve() must not return Sat or error");
    let cert = s.certified_cnf(16).expect("certified_cnf succeeds after raising term limit");
    let mut cdcl = sat_cdcl::Solver::new(sat_cdcl::Config::default());
    cdcl.ensure_vars(cert.cnf().num_vars());
    for cl in cert.cnf().clauses() {
        cdcl.add_clause(cl);
    }
    assert_eq!(cdcl.solve(), sat_types::Status::Unsat, "certified CNF must be Unsat");
}
