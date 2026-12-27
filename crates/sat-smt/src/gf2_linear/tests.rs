use super::*;
use crate::Solver;

fn integer(v: &Gf2Vector) -> usize {
    v.ones().fold(0, |acc, bit| acc | (1 << bit))
}

fn span(start: &Gf2Vector, basis: &[Gf2Vector]) -> Vec<Gf2Vector> {
    let mut points = vec![start.clone()];
    for vector in basis {
        for i in 0..points.len() {
            let mut next = points[i].clone();
            next.xor_assign(vector);
            points.push(next);
        }
    }
    points
}

#[test]
fn exhaustive_augmented_matrices_match_enumeration() {
    // Every m-by-n matrix AND RHS through 3-by-3, including 0-dimensional,
    // zero, redundant, overdetermined and inconsistent systems. The oracle
    // operates on the original integer encoding, not the packed solver rows.
    for cols in 0..=3 {
        for rows in 0..=3 {
            for code in 0usize..1 << (rows * (cols + 1)) {
                let mut system = Gf2System::new(cols);
                for i in (0..cols).step_by(2) {
                    system.mark_boundary(i);
                }
                let row = |r: usize| code >> (r * (cols + 1));
                let rhs = |r| row(r) >> cols & 1 != 0;
                for r in 0..rows {
                    system.add_equation((0..cols).filter(|i| row(r) >> i & 1 != 0), rhs(r));
                }
                let enumerate = |homogeneous: bool| -> BTreeSet<usize> {
                    (0..1 << cols)
                        .filter(|&x| {
                            (0..rows).all(|r| ((row(r) & x).count_ones() & 1 != 0) == (!homogeneous && rhs(r)))
                        })
                        .collect()
                };
                let factor = system.solve(Gf2Options::default()).unwrap();
                let again = system.solve(Gf2Options::default()).unwrap();
                assert_eq!(factor, again);
                for (i, p) in factor.pivots().iter().enumerate() {
                    assert_eq!(factor.pivot_row(p.column), Some(i));
                    assert_eq!(p.boundary, system.is_boundary(p.column));
                    assert!(p.rhs.ones().all(|col| factor.pivot_row(col).is_none()));
                }
                let basis: Vec<_> = factor.kernel_basis().collect();
                assert_eq!(basis, again.kernel_basis().collect::<Vec<_>>());
                assert_eq!(basis.len() + factor.rank(), cols);
                let kernel = span(&Gf2Vector::zero(cols), &basis);
                let expected_kernel = enumerate(true);
                assert_eq!(kernel.len(), expected_kernel.len());
                assert_eq!(kernel.iter().map(integer).collect::<BTreeSet<_>>(), expected_kernel);
                let expected = enumerate(false);
                match &factor.status {
                    Gf2Status::Consistent { particular } => {
                        let actual = span(particular, &basis);
                        assert_eq!(actual.iter().map(integer).collect::<BTreeSet<_>>(), expected);
                        assert!(actual.iter().all(|x| system.verify_solution(x)));
                    }
                    Gf2Status::Inconsistent { lambda } => {
                        assert!(expected.is_empty());
                        assert!(system.verify_contradiction(lambda));
                        let sum = lambda.ones().fold(0, |acc, r| acc ^ row(r));
                        assert_eq!(sum & ((1 << (cols + 1)) - 1), 1 << cols);
                    }
                }
            }
        }
    }
}

#[test]
fn direct_packed_api_checks_shapes_padding_and_certificates() {
    let row = Gf2Vector::from_words(65, vec![1, u64::MAX]);
    assert_eq!(row.ones().collect::<Vec<_>>(), [0, 64]);
    assert_eq!(row, Gf2Vector::from_indices(65, [64, 13, 0, 13]));
    let matrix = [row.clone(), Gf2Vector::from_indices(65, [0])];
    let rhs = [true, true];
    let opts = Gf2Options::default();
    let factor = solve_gf2(&matrix, &rhs, opts).unwrap();
    let Gf2Status::Consistent { ref particular } = factor.status else { panic!("expected a solution") };
    assert_eq!(particular.ones().collect::<Vec<_>>(), [0]);
    assert!(verify_solution(&matrix, &rhs, particular));
    assert!(!verify_solution(&matrix, &rhs, &row));
    assert!(!verify_solution(&matrix, &rhs, &Gf2Vector::zero(64)));
    let basis = nullspace(&matrix, opts).unwrap().collect::<Vec<_>>();
    assert_eq!(basis, factor.kernel_basis().collect::<Vec<_>>());
    assert_eq!(basis.len(), 63);
    assert!(basis.iter().all(|x| verify_solution(&matrix, &[false, false], x)));
    assert_eq!(solve_gf2(&matrix, &[], opts).unwrap_err().reason, Gf2Limit::InvalidShape);
    let ragged = [row, Gf2Vector::zero(66)];
    assert_eq!(solve_gf2(&ragged, &rhs, opts).unwrap_err().reason, Gf2Limit::InvalidShape);
    assert!(!verify_contradiction(&ragged, &rhs, &Gf2Vector::zero(2)));

    // Reverse the pivots to force row swaps. The certificate is in input order,
    // including across several packed provenance limbs.
    let mut system = Gf2System::new(130);
    for col in (0..130).rev() {
        system.add_equation([col], false);
    }
    system.add_equation([0], true);
    let result = system.solve(opts).unwrap();
    assert_eq!(result.rank(), 130);
    let Gf2Status::Inconsistent { lambda } = result.status else { panic!("expected a contradiction") };
    assert_eq!(lambda.ones().collect::<Vec<_>>(), [129, 130]);
    assert!(verify_contradiction(system.matrix(), system.rhs(), &lambda));
    assert!(!system.verify_contradiction(&Gf2Vector::from_indices(131, [130])));
    assert!(!system.verify_contradiction(&Gf2Vector::zero(131)));
    assert!(!system.verify_contradiction(&Gf2Vector::from_indices(132, [129, 130])));
    assert!(!verify_contradiction(system.matrix(), &[false; 131], &lambda));
}

#[test]
fn each_cap_falls_back_atomically_and_deterministically() {
    let mut system = Gf2System::new(3);
    system.add_equation([0, 2], true);
    system.add_equation([0, 1], false);
    let full = Gf2Options::default();
    let before = system.solve(full).unwrap();
    for (opts, expected) in [
        (Gf2Options { max_rows: 1, ..full }, Gf2Limit::Rows),
        (Gf2Options { max_cols: 2, ..full }, Gf2Limit::Columns),
        (Gf2Options { max_row_ops: 0, ..full }, Gf2Limit::RowOps),
        (Gf2Options { max_fill_in: 0, ..full }, Gf2Limit::FillIn),
        (Gf2Options { max_words: 6, ..full }, Gf2Limit::Words),
    ] {
        let error = system.solve(opts).unwrap_err();
        assert_eq!(error.reason, expected);
        assert_eq!(system.solve(opts), Err(error));
        assert_eq!(system.solve(full).unwrap(), before);
    }
    let mut terms = Terms::new();
    let x = terms.declare_bv("x", 4);
    let y = terms.declare_bv("y", 4);
    let eq = terms.eq(x, y);
    let zero = terms.bv_zero(4);
    let extra = terms.eq(x, zero);
    let root = terms.and2(eq, extra);
    let reference = solve_assertions(&terms, &[root], full).unwrap();
    for (opts, expected) in [
        (Gf2Options { max_nodes: 1, ..full }, Gf2Limit::Normalization),
        (Gf2Options { max_visits: 2, ..full }, Gf2Limit::Visits),
        (Gf2Options { max_rows: 4, ..full }, Gf2Limit::Rows),
        (Gf2Options { max_cols: 3, ..full }, Gf2Limit::Columns),
        (Gf2Options { max_words: 1, ..full }, Gf2Limit::Words),
    ] {
        let error = solve_assertions(&terms, &[root], opts).unwrap_err();
        assert_eq!(error.reason, expected);
        assert_eq!(solve_assertions(&terms, &[root], opts), Err(error));
        assert_eq!(solve_assertions(&terms, &[root], full).unwrap(), reference);
    }
}

#[test]
fn exhaustive_two_bit_scopes_match_concrete_models() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 2);
    let y = t.declare_bv("y", 2);
    let xy = t.bvxor(x, y);
    let one = t.bv_u64(1, 2);
    let shift = t.bvshl(y, one);
    let mixed = t.bvxor(shift, x);
    for mask in 0..4 {
        let m = t.bv_u64(mask, 2);
        let masked = t.bvand(mixed, m);
        for c in 0..4 {
            let left = t.bv_u64(c, 2);
            let eq1 = t.eq(xy, left);
            for d in 0..4 {
                let right = t.bv_u64(d, 2);
                let eq2 = t.eq(masked, right);
                let roots = [eq1, eq2];
                let block = solve_assertions(&t, &roots, Gf2Options::default()).unwrap();
                assert!(block.is_closed());
                let expected: BTreeSet<_> = (0..4)
                    .flat_map(|a| (0..4).map(move |b| (a, b)))
                    .filter(|&(a, b)| a ^ b == c && ((b << 1) ^ a) & mask == d)
                    .collect();
                let mut models = BTreeSet::new();
                let factor = block.factorization();
                match &factor.status {
                    Gf2Status::Consistent { particular } => {
                        let basis = factor.kernel_basis().collect::<Vec<_>>();
                        for point in span(particular, &basis) {
                            let model = block.checked_model(&t, &point).unwrap();
                            models.insert((value(&model, &t, x), value(&model, &t, y)));
                        }
                    }
                    Gf2Status::Inconsistent { .. } => assert!(block.verified_contradiction()),
                }
                assert_eq!(models, expected);
            }
        }
    }
}

fn value(model: &Model, terms: &Terms, term: Term) -> u64 {
    model.eval_bv(terms, term).unwrap().to_u64().unwrap()
}

#[test]
fn only_positive_conjuncts_contribute_rows() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 3);
    let guard = t.declare_bool("g");
    let zero = t.bv_zero(3);
    let one = t.bv_u64(1, 3);
    let eq0 = t.eq(x, zero);
    let eq1 = t.eq(x, one);
    let disjunction = t.or2(eq0, guard);
    let negation = t.not(eq0);
    let conditional = t.ite(guard, eq0, eq1);
    let opts = Gf2Options::default();
    for other in [disjunction, negation, conditional] {
        let root = t.and2(eq1, other);
        let block = solve_assertions(&t, &[root, eq1], opts).unwrap();
        assert_eq!(block.sources(), &[(eq1, 0), (eq1, 1), (eq1, 2)]);
        assert_eq!(block.unextracted(), &[other]);
        assert!(!block.is_closed());
        assert!(!block.verified_contradiction());
        assert!(block.closed_model(&t).is_none());
    }
    // No equations survive a scope change. Positive siblings do refute one another.
    assert!(solve_assertions(&t, &[eq1, eq0], opts).unwrap().verified_contradiction());
    let block = solve_assertions(&t, &[eq0], opts).unwrap();
    assert_eq!(value(&block.closed_model(&t).unwrap(), &t, x), 0);
    assert!(block.checked_model(&t, &Gf2Vector::from_indices(3, [0])).is_none());
    assert!(block.closed_model(&Terms::new()).is_none());

    let b = t.declare_bool("b");
    let same = t.eq(guard, b);
    let bool_scope = solve_assertions(&t, &[same, guard], opts).unwrap();
    assert_eq!(bool_scope.closed_model(&t).unwrap().eval_bool(&t, b), Some(true));
    let mut recovered = Model::default();
    bool_scope.into_recovery().apply(&t, &mut recovered);
    assert_eq!(recovered.eval_bool(&t, b), Some(true));
}

#[test]
fn opaque_relaxation_can_refute_but_never_certify_sat() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 3);
    let y = t.declare_bv("y", 3);
    let opaque = t.bvand(x, y);
    let zero = t.bv_zero(3);
    let one = t.bv_u64(1, 3);
    let a = t.eq(opaque, zero);
    let b = t.eq(opaque, one);
    let outside = t.bvult(x, y);
    let opts = Gf2Options::default();
    let bad = solve_assertions(&t, &[a, b, outside], opts).unwrap();
    assert!(!bad.is_closed());
    assert!(bad.verified_contradiction());
    let Gf2Status::Inconsistent { lambda } = &bad.factorization().status else { panic!("missing witness") };
    assert!(bad.system().verify_contradiction(lambda));
    assert!(bad.recovery().substitutions().is_empty());
    // The opaque bit can be assigned independently in the matrix, even though
    // `(0 & y) == 1` is impossible. A realizable open block is not closed either.
    let x_zero = t.eq(x, zero);
    for roots in [vec![b, x_zero], vec![b]] {
        let open = solve_assertions(&t, &roots, opts).unwrap();
        let Gf2Status::Consistent { particular } = &open.factorization().status else { panic!("expected relaxation") };
        assert!(open.system().verify_solution(particular));
        assert!(!open.is_closed());
        assert!(open.checked_model(&t, particular).is_none());
        assert!(open.closed_model(&t).is_none());
    }
}

#[test]
fn opaque_cycles_are_retained_but_independent_atoms_can_be_recovered() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 4);
    let y = t.declare_bv("y", 4);
    let z = t.declare_bv("z", 4);
    let xz = t.bvor(x, z);
    let yz = t.bvand(y, z);
    let direct = t.eq(x, xz);
    let x_def = t.eq(x, yz);
    let y_def = t.eq(y, xz);
    for roots in [vec![direct], vec![x_def, y_def]] {
        let block = solve_assertions(&t, &roots, Gf2Options::default()).unwrap();
        assert_eq!(block.factorization().rank(), 4 * roots.len());
        assert_eq!(block.factorization().work.skipped_dependent, 4 * roots.len());
        assert!(block.recovery().substitutions().is_empty());
    }
    let block = solve_assertions(&t, &[x_def], Gf2Options::default()).unwrap();
    assert_eq!(block.recovery().substitutions().len(), 4);
    assert!(block.recovery().substitutions().iter().all(|s| s.target.term == x && s.inputs[0].term == yz));
    let mut model = Model::default();
    model.vars.insert(y, Value::Bv(BvVal::from_u64(11, 4)));
    model.vars.insert(z, Value::Bv(BvVal::from_u64(6, 4)));
    block.recovery().apply(&t, &mut model);
    assert_eq!(value(&model, &t, x), 2);
    assert_eq!(model.eval_bool(&t, x_def), Some(true));
}

#[test]
fn recovery_never_shadows_a_saved_nan_witness() {
    let mut t = Terms::new();
    let nan = t.fp_nan(crate::Format::new(8, 24).unwrap());
    let encoded = t.fp_to_ieee(nan);
    let w = t.nan_encodings().next().unwrap();
    let sign = t.extract(w, 31, 31);
    let low = t.extract(w, 0, 0);
    let one = t.bv_u64(1, 1);
    let zero = t.bv_zero(1);
    let sign_set = t.eq(sign, one);
    let low_zero = t.eq(low, zero);
    let low_set = t.not(low_zero);

    let opts = Gf2Options::default();
    let block = solve_assertions(&t, &[sign_set, low_set], opts).unwrap();
    assert_eq!(block.unextracted(), &[low_set]);
    assert_eq!(block.sources(), &[(sign_set, 0)]);
    let mut model = Model::default();
    model.vars.insert(w, Value::Bv(BvVal::from_u64(0x7fc0_0001, 32)));
    model.discard_auxiliaries(&t);
    block.recovery().apply(&t, &mut model);
    assert_eq!(value(&model, &t, w), 0x7fc0_0001);
    assert_eq!(value(&model, &t, encoded), 0x7fc0_0001);
    assert_eq!(model.eval_bool(&t, low_set), Some(true));
    assert!(model.var_value(w).is_none());
    // The sign equation remains a constraint for the solver, not a model edit.
    assert!(block.recovery().substitutions().is_empty());
    assert!(block.factorization().pivots()[0].boundary);

    let aux = t.auxiliary(Sort::Bool);
    for root in [sign_set, aux] {
        let isolated = solve_assertions(&t, &[root], opts).unwrap();
        assert!(!isolated.is_closed());
        assert!(isolated.closed_model(&t).is_none());
        assert!(isolated.recovery().substitutions().is_empty());
    }
}

#[test]
fn private_bits_precede_boundary_and_recovery_preserves_free_bits() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 4);
    let y = t.declare_bv("y", 4);
    let eq = t.eq(x, y);
    let x0 = t.extract(x, 0, 0);
    let zero = t.bv_zero(1);
    let even = t.eq(x0, zero);
    let odd = t.not(even);
    let block = solve_assertions(&t, &[eq, odd], Gf2Options::default()).unwrap();
    assert!(block.system().is_boundary(0));
    assert!(!block.system().is_boundary(1));
    assert_eq!(block.factorization().pivot_row(0), None);
    assert!(block.factorization().pivots().iter().all(|p| !p.boundary));
    let mut model = Model::default();
    model.vars.insert(x, Value::Bv(BvVal::from_u64(1, 4)));
    model.vars.insert(y, Value::Bv(BvVal::from_u64(10, 4)));
    block.recovery().apply(&t, &mut model);
    assert_eq!(value(&model, &t, x), 11);
    assert_eq!(value(&model, &t, y), 11);
    assert_eq!(model.eval_bool(&t, eq), Some(true));
    assert_eq!(model.eval_bool(&t, odd), Some(true));
}

#[test]
fn wide_boundary_pivots_do_not_expand_nonlinear_cones() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 4);
    let y = t.declare_bv("y", 4);
    let z = t.declare_bv("z", 4);
    let w = t.declare_bv("w", 4);
    let xy = t.bvmul(x, y);
    let zw = t.bvmul(z, w);
    let nonlinear = t.bvult(xy, zw);
    let two = t.bvxor(y, z);
    let three = t.bvxor(two, w);
    let narrow = t.eq(x, two);
    let wide = t.eq(x, three);
    let opts = Gf2Options::default();
    let blocked = solve_assertions(&t, &[wide, nonlinear], opts).unwrap();
    assert!(blocked.factorization().pivots().iter().all(|p| p.boundary && p.rhs.weight() == 3));
    assert_eq!(blocked.factorization().work.skipped_wide, 4);
    assert!(blocked.recovery().substitutions().is_empty());
    let allowed = solve_assertions(&t, &[narrow, nonlinear], opts).unwrap();
    assert_eq!(allowed.recovery().substitutions().len(), 4);
    assert!(allowed.recovery().substitutions().iter().all(|s| s.target.term == x && s.inputs.len() == 2));
    let private = solve_assertions(&t, &[wide], opts).unwrap();
    assert_eq!(private.recovery().substitutions().len(), 4);
}

#[test]
fn linear_mba_and_crc32_preimages_use_no_sat_gates() {
    let mut solver = Solver::new();
    let t = solver.terms_mut();
    let x = t.declare_bv("x", 64);
    let mask = 0x5555_aaaa_5555_aaaa;
    let m = t.bv_u64(mask, 64);
    let nm = t.bvnot(m);
    let nx = t.bvnot(x);
    let first = t.bvand(x, m);
    let second = t.bvand(nx, nm);
    let combined = t.bvxor(first, second);
    let one = t.bv_u64(1, 64);
    let shifted = t.bvshl(x, one);
    let mba = t.bvxor(combined, shifted);
    let message = 0xfeed_face_1234_5678u64;
    let target = t.bv_u64((message & mask) ^ (!message & !mask) ^ (message << 1), 64);
    let eq = t.eq(mba, target);
    let block = solve_assertions(t, &[eq], Gf2Options::default()).unwrap();
    assert_eq!(block.factorization().rank(), 64);
    assert_eq!(value(&block.closed_model(t).unwrap(), t, x), message);
    solver.assert(eq);
    let result = solver.check_sat();
    let model = result.model().expect("closed MBA");
    assert_eq!(model.eval_bool(&solver, eq), Some(true));
    assert_eq!(value(model, &solver, x), message);
    assert_eq!(solver.stats().linear_sat, 1);

    let t = solver.terms_mut();
    let input = t.declare_bv("input", 32);
    let poly = t.bv_u64(0xedb8_8320, 32);
    let one = t.bv_u64(1, 32);
    let mut crc = t.bvnot(input);
    for _ in 0..32 {
        let low = t.bvand(crc, one);
        let feedback = t.bvneg(low);
        let mask = t.bvand(feedback, poly);
        let high = t.bvlshr(crc, one);
        crc = t.bvxor(high, mask);
    }
    let digest = t.bvnot(crc);
    // Independent byte-at-a-time reference, reflected CRC-32/ISO-HDLC.
    let message = 0xdead_beefu32;
    let mut expected = u32::MAX;
    for byte in message.to_le_bytes() {
        expected ^= u32::from(byte);
        for _ in 0..8 {
            expected = (expected >> 1) ^ if expected & 1 != 0 { 0xedb8_8320 } else { 0 };
        }
    }
    let target = t.bv_u64(u64::from(!expected), 32);
    let eq = t.eq(digest, target);
    let block = solve_assertions(t, &[eq], Gf2Options::default()).unwrap();
    assert_eq!(block.factorization().rank(), 32);
    assert_eq!(value(&block.closed_model(t).unwrap(), t, input), u64::from(message));
    let result = solver.check_sat_assuming(&[eq]);
    let model = result.model().expect("closed CRC-32 preimage");
    assert_eq!(value(model, &solver, input), u64::from(message));
    assert_eq!(model.eval_bool(&solver, solver.assertions()[0]), Some(true));
    assert_eq!(model.eval_bool(&solver, eq), Some(true));
    assert_eq!(solver.stats().linear_sat, 2);
    assert_eq!(solver.stats().gates, 0);
    assert_eq!(solver.stats().sat_calls, 0);
}

/// Reflected CRC32C with zero initial state and no final complement: linear.
fn crc32c(words: &[u64; 8]) -> u32 {
    let mut state = 0u32;
    for &word in words {
        for bit in 0..64 {
            let feedback = (state ^ (word >> bit) as u32) & 1;
            state = (state >> 1) ^ if feedback == 1 { 0x82f6_3b78 } else { 0 };
        }
    }
    state
}

#[test]
fn four_way_crc32c_fold_spans_512_columns_and_dense_normalized_bits() {
    let mut solver = Solver::new();
    let t = solver.terms_mut();
    let lanes = ["a", "b", "c", "d"].map(|name| t.declare_bv(name, 128));
    let mut folded = t.bv_zero(32);
    for (lane, &state) in lanes.iter().enumerate() {
        let mut partial = t.bv_zero(32);
        for i in 0..128 {
            let mut unit = [0; 8];
            unit[2 * lane + i / 64] = 1 << (i % 64);
            let coefficient = t.bv_u64(u64::from(crc32c(&unit)), 32);
            let bit = t.extract(state, i as u32, i as u32);
            let mask = t.sext(bit, 31);
            let contribution = t.bvand(mask, coefficient);
            partial = t.bvxor(partial, contribution);
        }
        folded = t.bvxor(folded, partial);
    }
    let target = crc32c(&[0x1234_5678_89ab_cdef; 8]);
    let constant = t.bv_u64(u64::from(target), 32);
    let eq = t.eq(folded, constant);
    let block = solve_assertions(t, &[eq], Gf2Options::default()).unwrap();
    assert!(block.is_closed());
    assert_eq!(block.system().columns(), 512);
    assert!(block.system().matrix().iter().any(|r| r.weight() > 256));
    assert_eq!(block.factorization().rank(), 32);
    assert_eq!(block.factorization().kernel_basis().count(), 480);
    let model = block.closed_model(t).unwrap();
    let mut actual = [0; 8];
    for (words, state) in actual.as_chunks_mut::<2>().0.iter_mut().zip(lanes) {
        words.copy_from_slice(model.eval_bv(t, state).unwrap().limbs());
    }
    assert_eq!(crc32c(&actual), target);
    assert_eq!(solver.stats().gates, 0);
    assert_eq!(solver.stats().sat_calls, 0);
}
