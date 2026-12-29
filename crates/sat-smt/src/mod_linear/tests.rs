use super::*;
use crate::Terms;
use sat_testkit::Rng;

fn small(w: u32, cols: usize, rows: &[(Vec<u64>, u64)]) -> ModSystem {
    let mut system = ModSystem::new(w, cols);
    for (a, b) in rows {
        system.add_row(a.iter().map(|&v| BvVal::from_u64(v, w)).collect(), BvVal::from_u64(*b, w));
    }
    system
}

// Independently replay the two chronological logs on [A|b]. The elementary
// maps below use neither the reduction's optimized zeroing nor dual replay.
fn check_logs(system: &ModSystem, factor: &ModFactorization) {
    let mut a = system.matrix().to_vec();
    let mut d = system.rhs().to_vec();
    for op in factor.row_ops() {
        match op {
            ModOp::Swap(i, j) => {
                a.swap(*i, *j);
                d.swap(*i, *j);
            }
            ModOp::Scale { index, unit } => {
                assert!(unit.bit(0));
                for x in &mut a[*index] {
                    *x = x.mul(unit);
                }
                d[*index] = d[*index].mul(unit);
            }
            ModOp::Sub { target, source, factor } => {
                assert_ne!(target, source);
                for j in 0..system.columns() {
                    a[*target][j] = a[*target][j].sub(&a[*source][j].mul(factor));
                }
                d[*target] = d[*target].sub(&d[*source].mul(factor));
            }
        }
    }
    assert_eq!(factor.reduced_rhs(), d);
    for op in factor.col_ops() {
        for row in &mut a {
            match op {
                ModOp::Swap(i, j) => row.swap(*i, *j),
                ModOp::Scale { index, unit } => {
                    assert!(unit.bit(0));
                    row[*index] = row[*index].mul(unit);
                }
                ModOp::Sub { target, source, factor } => {
                    assert_ne!(target, source);
                    row[*target] = row[*target].sub(&row[*source].mul(factor));
                }
            }
        }
    }
    assert!(factor.diagonal().is_sorted());
    for (i, row) in a.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            if i == j && i < factor.diagonal().len() {
                assert_eq!(v.power_of_two(), Some(factor.diagonal()[i]));
            } else {
                assert!(v.is_zero());
            }
        }
    }
}

fn enumerate(w: u32, cols: usize, rows: &[(Vec<u64>, u64)]) {
    let m = 1u64 << w;
    let count = m.pow(cols as u32);
    // Native unsigned arithmetic is independent of the solver's BvVal path.
    let mut matches: Vec<bool> = (0..count)
        .map(|x| {
            rows.iter().all(|(a, b)| {
                let sum: u64 = a.iter().enumerate().map(|(i, k)| k * ((x >> (w as usize * i)) % m)).sum();
                sum % m == b % m
            })
        })
        .collect();
    let expected = matches.iter().filter(|&&b| b).count();
    let system = small(w, cols, rows);
    let factor = system.solve(ModOptions::default()).unwrap();
    check_logs(&system, &factor);
    match &factor.status {
        ModStatus::Inconsistent { witness } => {
            assert_eq!(expected, 0);
            assert!(verify_mod_contradiction(system.matrix(), system.rhs(), witness));
            assert!(factor.solution(&vec![BvVal::zero(w); cols]).is_none());
        }
        ModStatus::Consistent { particular } => {
            assert!(verify_mod_solution(system.matrix(), system.rhs(), particular));
            assert_eq!(1usize << factor.free_bits().sum::<u32>(), expected);
            for mut n in 0..expected {
                let parameters = factor
                    .free_bits()
                    .map(|bits| {
                        let h = n & ((1 << bits) - 1);
                        n >>= bits;
                        BvVal::from_u64(h as u64, w)
                    })
                    .collect::<Vec<_>>();
                let x = factor.solution(&parameters).unwrap();
                let point = x.iter().rev().fold(0, |p, v| p * m + v.to_u64().unwrap());
                assert!(std::mem::take(&mut matches[point as usize]), "duplicate or spurious solution");
            }
            assert!(!matches.contains(&true));
        }
    }
}

#[test]
fn full_small_solution_sets_match_brute_force() {
    let mut rng = Rng::new(0x91c);
    for w in [1, 4, 8] {
        let m = 1u64 << w;
        enumerate(w, 0, &[]);
        enumerate(w, 0, &[(vec![], 1)]);
        enumerate(w, 2, &[]);
        enumerate(w, 2, &[(vec![0, 0], 0), (vec![0, 0], 1)]);
        enumerate(w, 2, &[(vec![0, 2], 4), (vec![0, 4], 8)]);
        enumerate(w, 2, &[(vec![2, 4], 2), (vec![6, 12], 7)]);
        enumerate(w, 2, &[(vec![0, 2], 2), (vec![3, 5], 4)]);
        enumerate(w, 2, &[(vec![2, 3], 7), (vec![3, 6], 1)]);
        for case in 0..64 {
            let cols = if w == 4 && case % 3 == 0 { 3 } else { 2 };
            let x = (0..cols).map(|_| rng.below(m)).collect::<Vec<_>>();
            let mut rows = Vec::new();
            for _ in 0..1 + case % 4 {
                let a: Vec<_> = (0..cols).map(|_| (rng.below(m) << (case % 3)) % m).collect();
                let b = if case % 5 < 3 { a.iter().zip(&x).map(|(a, x)| a * x).sum::<u64>() % m } else { rng.below(m) };
                rows.push((a, b));
            }
            enumerate(w, cols, &rows);
        }
    }
}

#[test]
fn even_pivot_keeps_free_sign_and_proves_nondivisibility() {
    let b = |v| BvVal::from_u64(v, 3);
    let options = ModOptions::default();
    let a = [vec![b(2)]];
    let soluble = solve_mod(&a, &[b(2)], options).unwrap();
    assert_eq!(soluble.diagonal(), &[1]);
    assert_eq!(soluble.solution(&[b(0)]), Some(vec![b(1)]));
    assert_eq!(soluble.solution(&[b(1)]), Some(vec![b(5)]));
    assert!(soluble.solution(&[b(2)]).is_none());
    assert!(soluble.solution(&[]).is_none());
    assert!(soluble.solution(&[BvVal::zero(4)]).is_none());
    let impossible = solve_mod(&a, &[b(1)], options).unwrap();
    let ModStatus::Inconsistent { mut witness } = impossible.status else { panic!("expected contradiction") };
    assert_eq!(witness, ModContradiction { lambda: vec![b(1)], valuation: 1 });
    let scaled = witness.lambda[0].shl_const(3 - witness.valuation);
    assert!(scaled.mul(&b(2)).is_zero());
    assert_eq!(scaled.mul(&b(1)), b(4));
    assert!(verify_mod_contradiction(&a, &[b(1)], &witness));
    assert!(!verify_mod_contradiction(&a, &[b(2)], &witness));
    assert!(!verify_mod_contradiction(&[vec![b(3)]], &[b(1)], &witness));
    witness.valuation = 2;
    assert!(!verify_mod_contradiction(&a, &[b(1)], &witness));
    witness.valuation = 1;
    witness.lambda[0] = b(0);
    assert!(!verify_mod_contradiction(&a, &[b(1)], &witness));
}

#[test]
fn odd_widths_and_multilimb_products_with_high_valuations() {
    for w in [1, 3, 5, 13, 64, 128, 256, 257] {
        let one = BvVal::from_u64(1, w);
        let odd = BvVal::ones(w).sub(&one.shl_const(1)); // -3, not just a small limb
        let x = BvVal::ones(w).sub(&one.shl_const(w / 2));
        for t in [0, 1, 7, 63, 127].into_iter().filter(|&t| t < w) {
            let a = odd.shl_const(t);
            let rhs = a.mul(&x);
            let system = [vec![a]];
            let factor = solve_mod(&system, std::slice::from_ref(&rhs), ModOptions::default()).unwrap();
            assert_eq!(factor.diagonal(), &[t]);
            let ModStatus::Consistent { particular } = &factor.status else { panic!("expected solution") };
            assert!(verify_mod_solution(&system, std::slice::from_ref(&rhs), particular));
            let full = factor.solution(&[x.lshr_const(w - t)]).unwrap();
            assert_eq!(full, std::slice::from_ref(&x));
            assert!(verify_mod_solution(&system, std::slice::from_ref(&rhs), &full));
            if t > 0 {
                let bad = [rhs.add(&one.shl_const(t - 1))];
                let factor = solve_mod(&system, &bad, ModOptions::default()).unwrap();
                let ModStatus::Inconsistent { witness } = factor.status else { panic!("missing witness") };
                assert_eq!(witness.valuation, t);
                assert!(verify_mod_contradiction(&system, &bad, &witness));
            }
        }
        let mut system = ModSystem::new(w, 2);
        let y = one.shl_const(w - 1);
        system.add_row(vec![odd.shl_const(1), odd.clone()], odd.mul(&x.shl_const(1).add(&y)));
        system.add_row(vec![one.clone(), odd.clone()], x.add(&odd.mul(&y)));
        let factor = system.solve(ModOptions::default()).unwrap();
        check_logs(&system, &factor);
        assert_eq!(factor.solution(&[BvVal::zero(w), BvVal::zero(w)]), Some(vec![x, y]));
        system.add_row(system.matrix()[0].clone(), system.rhs()[0].add(&one));
        let factor = system.solve(ModOptions::default()).unwrap();
        check_logs(&system, &factor);
        let ModStatus::Inconsistent { witness } = factor.status else { panic!("missing zero-row witness") };
        assert_eq!(witness.valuation, w);
        assert!(system.verify_contradiction(&witness));
    }
}

#[test]
fn malformed_operands_and_limits_are_atomic() {
    let options = ModOptions::default();
    let b = |v| BvVal::from_u64(v, 5);
    let system = small(5, 2, &[(vec![2, 4], 6), (vec![7, 3], 10)]);
    let before = system.solve(options).unwrap();
    for (opt, reason) in [
        (ModOptions { max_rows: 1, ..options }, ModLimit::Rows),
        (ModOptions { max_cols: 1, ..options }, ModLimit::Columns),
        (ModOptions { max_width: 4, ..options }, ModLimit::Width),
        (ModOptions { max_row_ops: 0, ..options }, ModLimit::RowOps),
        (ModOptions { max_col_ops: 0, ..options }, ModLimit::ColOps),
        (ModOptions { max_limbs: 1, ..options }, ModLimit::Limbs),
        (ModOptions { max_limb_work: 3, ..options }, ModLimit::LimbWork),
    ] {
        let err = system.solve(opt).unwrap_err();
        assert_eq!(err.reason, reason);
        assert_eq!(system.solve(opt), Err(err));
    }
    assert_eq!(system.solve(options).unwrap(), before);
    let invalid = BvVal::zero(4);
    let witness = ModContradiction { lambda: vec![b(1), b(1)], valuation: 5 };
    for rows in [vec![vec![b(0)], vec![]], vec![vec![invalid.clone()], vec![b(0)]], vec![vec![b(0)]]] {
        let rhs = [b(1), b(0)];
        assert_eq!(solve_mod(&rows, &rhs, options).unwrap_err().reason, ModLimit::InvalidShape);
        assert!(!verify_mod_solution(&rows, &rhs, &[b(0)]));
        assert!(!verify_mod_contradiction(&rows, &rhs, &witness));
    }
    assert!(!system.verify_solution(&[invalid, b(1)]));
    assert_eq!(ModSystem::new(0, 1).solve(options).unwrap_err().reason, ModLimit::InvalidShape);
    let huge = ModSystem::new(3, usize::MAX);
    assert_eq!(huge.solve(ModOptions { max_cols: usize::MAX, ..options }).unwrap_err().reason, ModLimit::Limbs);
}

#[test]
fn typed_extraction_groups_widths_shifts_and_respects_scope() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 13);
    let y = t.declare_bv("y", 13);
    let z = t.declare_bv("z", 5);
    let c = t.bv_u64(3, 13);
    let neg = t.bvneg(y);
    let triple = t.bvmul(x, c);
    let shifted = t.bvshl(y, c);
    let sub = t.bvsub(triple, shifted);
    let total = t.bvadd(sub, neg);
    let rhs = t.bv_u64(12, 13);
    let y2 = t.bv_u64(2, 13);
    let z5 = t.bv_u64(5, 5);
    let a = t.eq(total, rhs);
    let b = t.eq(y, y2);
    let c = t.eq(z, z5);
    let root = t.and(&[a, b, c]);
    let options = ModOptions::default();
    let block = solve_assertions(&t, &[root, a], options).unwrap();
    assert_eq!(block.groups().keys().copied().collect::<Vec<_>>(), [5, 13]);
    assert_eq!(block.groups()[&13].columns(), &[x, y]);
    assert_eq!(block.groups()[&13].sources().len(), 2);
    let model = block.closed_model(&t).unwrap();
    assert_eq!(model.eval_bv(&t, x), Some(BvVal::from_u64(10, 13)));
    assert_eq!(model.eval_bool(&t, root), Some(true));
    assert!(block.closed_model(&Terms::new()).is_none());
    assert_eq!(
        solve_assertions(&t, &[root], ModOptions { max_visits: 1, ..options }).unwrap_err().reason,
        ModLimit::Visits
    );
    assert_eq!(
        solve_assertions(&t, &[root], ModOptions { max_rows: 2, ..options }).unwrap_err().reason,
        ModLimit::Rows
    );
    let x2 = t.eq(x, y2);
    assert!(solve_assertions(&t, &[root, x2], options).unwrap().verified_contradiction());
    assert_eq!(solve_assertions(&t, &[root, a], options).unwrap(), block);
}

#[test]
fn distributed_low_slice_recognizes_canonicalized_multiplier_one() {
    let mut t = Terms::new();
    let u = t.declare_bv("u", 8);
    let v = t.declare_bv("v", 8);
    let c129 = t.bv_u64(129, 8);
    let x = t.bvmul(u, c129);
    let xor = t.bvxor(x, v);
    let lo_x = t.extract(x, 6, 0);
    let lo_v = t.extract(v, 6, 0);
    let lo_and = t.bvand(lo_x, lo_v);
    let z1 = t.bv_zero(1);
    let carry = t.concat(lo_and, z1);
    let mba = t.bvadd(xor, carry);
    let sum = t.bvadd(x, v);
    let six = t.bv_u64(6, 8);
    let seven = t.bv_u64(7, 8);
    let a = t.eq(mba, six);
    let b = t.eq(sum, seven);
    let block = solve_assertions(&t, &[a, b], ModOptions::default()).expect("direct modular extraction");
    assert!(block.verified_contradiction(), "x+v==6 and x+v==7 must refute directly");

    // Power-of-two truncated multiplier: `low7(130 * u) == concat(low6(u), 0)`.
    let mut t2 = Terms::new();
    let u = t2.declare_bv("u", 8);
    let v = t2.declare_bv("v", 8);
    let c130 = t2.bv_u64(130, 8);
    let x = t2.bvmul(u, c130);
    let xor = t2.bvxor(x, v);
    let lo_x = t2.extract(x, 6, 0);
    let lo_v = t2.extract(v, 6, 0);
    let lo_and = t2.bvand(lo_x, lo_v);
    let z1 = t2.bv_zero(1);
    let carry = t2.concat(lo_and, z1);
    let mba = t2.bvadd(xor, carry);
    let sum = t2.bvadd(x, v);
    let six = t2.bv_u64(6, 8);
    let seven = t2.bv_u64(7, 8);
    let a = t2.eq(mba, six);
    let b = t2.eq(sum, seven);
    let block = solve_assertions(&t2, &[a, b], ModOptions::default()).expect("direct modular extraction");
    assert!(block.verified_contradiction(), "130*u carry must refute directly");

    // Commutative operand ordering: declare `a` before `b`, intern `low7(b)` before `low7(a)`.
    let mut t3 = Terms::new();
    let p = t3.declare_bv("a", 8);
    let q = t3.declare_bv("b", 8);
    let c = t3.declare_bv("c", 8);
    let _lo_q_first = t3.extract(q, 6, 0);
    let _lo_p_second = t3.extract(p, 6, 0);
    let x = t3.bvadd(p, q);
    let xor = t3.bvxor(x, c);
    let lo_x = t3.extract(x, 6, 0);
    let lo_c = t3.extract(c, 6, 0);
    let lo_and = t3.bvand(lo_x, lo_c);
    let z1 = t3.bv_zero(1);
    let carry = t3.concat(lo_and, z1);
    let mba = t3.bvadd(xor, carry);
    let sum = t3.bvadd(x, c);
    let six = t3.bv_u64(6, 8);
    let seven = t3.bv_u64(7, 8);
    let a3 = t3.eq(mba, six);
    let b3 = t3.eq(sum, seven);
    let block = solve_assertions(&t3, &[a3, b3], ModOptions::default()).expect("direct modular extraction");
    assert!(block.verified_contradiction(), "commuted truncated sum must refute directly");
}
