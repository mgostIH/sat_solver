use super::*;
use crate::{Format, Sort};

fn assert_closed(t: &Terms, roots: &[Term], result: &BridgeResult) {
    let BridgeOutcome::ClosedSat(model) = &result.outcome else { panic!("expected a closed model: {result:?}") };
    assert!(roots.iter().all(|&root| model.eval_bool(t, root) == Some(true)));
}

fn check_fact(t: &Terms, model: &Model, fact: &WordFact) {
    let (a, b, value, bits) = fact.parts();
    let lhs = model.eval_bv(t, a).unwrap().resize(bits);
    let rhs = match b {
        Some(term) => model.eval_bv(t, term).unwrap().resize(bits),
        None => value.unwrap().clone(),
    };
    assert_eq!(lhs, rhs, "unsound fact: {fact:?}");
}

fn assigned(values: &[(Term, u64)], w: u32) -> Model {
    let mut model = Model::default();
    for &(t, value) in values {
        model.vars.insert(t, Value::Bv(BvVal::from_u64(value, w)));
    }
    model
}

#[test]
fn modular_to_xor_to_modular_requires_three_rounds() {
    // 3*x=9 fixes x=3. GF(2) then fixes y=6 and z=7. Neither the XOR
    // relaxation nor the ring relaxation alone knows 3*y+z must be 25.
    let mut t = Terms::new();
    let [x, y, z] = ["x", "y", "z"].map(|s| t.declare_bv(s, 5));
    let [three, four, five, nine, good, bad] = [3, 4, 5, 9, 25, 27].map(|v| t.bv_u64(v, 5));
    let tx = t.bvmul(x, three);
    let ty = t.bvmul(y, three);
    let xy = t.bvxor(x, y);
    let xz = t.bvxor(x, z);
    let sum = t.bvadd(ty, z);
    let mut roots = [t.eq(tx, nine), t.eq(xy, five), t.eq(xz, four), t.eq(sum, bad)];
    let opts = BridgeOptions::default();
    let before = t.len();
    for rounds in [1, 2] {
        let short = solve_assertions(&t, &roots, BridgeOptions { max_rounds: rounds, ..opts });
        assert!(matches!(short.outcome, BridgeOutcome::Simplified));
    }
    let result = solve_assertions(&t, &roots, opts);
    assert_eq!(result.stats.rounds, 3);
    let BridgeOutcome::Unsat(BridgeWitness::Modular(block)) = &result.outcome else { panic!("{result:?}") };
    assert!(block.verified_contradiction());
    for (round, direction, term, v) in
        [(1, Direction::ModToGf2, x, 3), (2, Direction::Gf2ToMod, y, 6), (2, Direction::Gf2ToMod, z, 7)]
    {
        assert!(result.exchanges.contains(&Exchange {
            round,
            direction,
            fact: WordFact::Constant { term, value: BvVal::from_u64(v, 5) }
        }));
    }
    let again = solve_assertions(&t, &roots, opts);
    assert_eq!(again.stats, result.stats);
    assert_eq!(again.exchanges, result.exchanges);
    assert_eq!(t.len(), before);
    roots[3] = t.eq(sum, good);
    let result = solve_assertions(&t, &roots, opts);
    assert_eq!(result.stats.rounds, 3);
    assert_closed(&t, &roots, &result);
    let model = result.recovery.unwrap().checked_model(&t, Model::default()).unwrap();
    for e in &result.exchanges {
        check_fact(&t, &model, &e.fact);
    }
}

#[test]
fn even_coefficients_export_only_the_true_prefix() {
    let mut t = Terms::new();
    let [a, b, d] = ["a", "b", "d"].map(|s| t.declare_bv(s, 5));
    let aa = t.bvadd(a, a);
    let bb = t.bvadd(b, b);
    let eq = t.eq(aa, bb);
    let result = solve_assertions(&t, &[eq], BridgeOptions::default());
    assert_closed(&t, &[eq], &result);
    assert!(
        result
            .exchanges
            .iter()
            .any(|e| e.direction == Direction::ModToGf2 && e.fact == WordFact::Equal { left: a, right: b, bits: 4 })
    );
    for x in 0..32 {
        for y in [x, x ^ 16] {
            let model = assigned(&[(a, x), (b, y)], 5);
            assert_eq!(model.eval_bool(&t, eq), Some(true));
            for e in &result.exchanges {
                check_fact(&t, &model, &e.fact);
            }
        }
    }
    let ah = t.extract(a, 4, 4);
    let bh = t.extract(b, 4, 4);
    let one = t.bv_u64(1, 1);
    let zero = t.bv_zero(1);
    let roots = [eq, t.eq(ah, one), t.eq(bh, zero)];
    let distinct = solve_assertions(&t, &roots, BridgeOptions::default());
    assert_closed(&t, &roots, &distinct);
    let relation = t.eq(aa, d);
    let result = solve_assertions(&t, &[relation], BridgeOptions::default());
    assert!(result.exchanges.iter().any(|e| e.fact == WordFact::Constant { term: d, value: BvVal::zero(1) }));
    let two = t.bv_u64(2, 5);
    let d2 = t.eq(d, two);
    let result = solve_assertions(&t, &[relation, d2], BridgeOptions::default());
    assert!(result.exchanges.iter().any(|e| e.fact == WordFact::Constant { term: a, value: BvVal::from_u64(1, 4) }));
    // Public multiplication canonicalizes to a concat and equality can split it.
    let shifted_a = t.bvmul(a, two);
    let shifted_b = t.bvmul(b, two);
    let canonical = t.eq(shifted_a, shifted_b);
    let roots = [canonical, roots[1], roots[2]];
    assert_closed(&t, &roots, &solve_assertions(&t, &roots, BridgeOptions::default()));
}

#[test]
fn gf2_slice_constant_and_lsb_feed_word_equations() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 8);
    let hi = t.extract(x, 7, 4);
    let y = t.declare_bv("y", 4);
    let mask = t.bv_u64(0xf0, 8);
    let masked = t.bvand(x, mask);
    let a0 = t.bv_u64(0xa0, 8);
    let three = t.bv_u64(3, 4);
    let product = t.bvmul(hi, three);
    let sum = t.bvadd(product, y);
    let roots = [t.eq(masked, a0), t.eq(sum, three)];
    let result = solve_assertions(&t, &roots, BridgeOptions::default());
    assert!(result.exchanges.iter().any(|e| e.direction == Direction::Gf2ToMod
        && e.fact == WordFact::Constant { term: hi, value: BvVal::from_u64(10, 4) }));
    assert!(result.exchanges.iter().any(|e| e.direction == Direction::ModToGf2
        && e.fact == WordFact::Constant { term: y, value: BvVal::from_u64(5, 4) }));
    let low = t.extract(y, 0, 0);
    let one = t.bv_u64(1, 1);
    let odd = t.eq(low, one);
    let result = solve_assertions(&t, &[odd, roots[1]], BridgeOptions::default());
    assert!(result.exchanges.iter().any(|e| e.direction == Direction::Gf2ToMod
        && e.fact == WordFact::Constant { term: y, value: BvVal::from_bool(true) }));
    let even_hi = WordFact::Constant { term: hi, value: BvVal::from_bool(false) };
    assert!(result.exchanges.iter().any(|e| e.direction == Direction::ModToGf2 && e.fact == even_hi));
}

#[test]
fn mixed_mba_carry_identity_and_near_miss() {
    let mut t = Terms::new();
    let [x, y, z] = ["x", "y", "z"].map(|s| t.declare_bv(s, 5));
    let xor = t.bvxor(x, y);
    let both = t.bvand(x, y);
    let two = t.bv_u64(2, 5);
    let carry = t.bvmul(both, two);
    let mba = t.bvadd(xor, carry);
    let plain = t.bvadd(x, y);
    let composed = t.bvadd(mba, z);
    let delta = t.bvsub(composed, plain);
    let five = t.bv_u64(5, 5);
    let eq = t.eq(delta, five);
    let result = solve_assertions(&t, &[eq], BridgeOptions::default());
    assert_closed(&t, &[eq], &result);
    let zero = t.bv_zero(5);
    let z0 = t.eq(z, zero);
    let bad = solve_assertions(&t, &[eq, z0], BridgeOptions::default());
    assert!(matches!(&bad.outcome, BridgeOutcome::Unsat(w) if w.verify()));
    // A different pair is not a carry for this XOR. Check a concrete model
    // where it gives a different result, as does XOR alone.
    let wrong = t.bvand(x, z);
    let carry = t.bvmul(wrong, two);
    let wrong_sum = t.bvadd(xor, carry);
    let one = t.bv_u64(1, 5);
    let roots = [t.eq(x, one), t.eq(y, one), z0, t.eq(plain, two), t.eq(xor, zero), t.eq(wrong_sum, zero)];
    let known = assigned(&[(x, 1), (y, 1), (z, 0)], 5);
    assert!(roots.iter().all(|&root| known.eval_bool(&t, root) == Some(true)));
    let result = solve_assertions(&t, &roots, BridgeOptions::default());
    assert!(matches!(result.outcome, BridgeOutcome::Simplified));
    for e in &result.exchanges {
        check_fact(&t, &known, &e.fact);
    }
}

#[test]
fn wrapping_addition_does_not_distribute_through_zero_extension() {
    let mut t = Terms::new();
    let a = t.declare_bv("a", 3);
    let b = t.declare_bv("b", 3);
    let sum = t.bvadd(a, b);
    let wrapped = t.zext(sum, 2);
    let aw = t.zext(a, 2);
    let bw = t.zext(b, 2);
    let wide = t.bvadd(aw, bw);
    let eight = t.bv_u64(8, 5);
    let diff = t.bvsub(wide, wrapped);
    let different = t.eq(diff, eight);
    let seven = t.bv_u64(7, 3);
    let one = t.bv_u64(1, 3);
    let roots = [different, t.eq(a, seven), t.eq(b, one)];
    let known = assigned(&[(a, 7), (b, 1)], 3);
    assert!(roots.iter().all(|&r| known.eval_bool(&t, r) == Some(true)));
    let result = solve_assertions(&t, &roots, BridgeOptions::default());
    assert!(matches!(result.outcome, BridgeOutcome::Simplified));
    for e in &result.exchanges {
        check_fact(&t, &known, &e.fact);
    }
}

#[test]
fn opaque_and_nonconjunctive_boundaries() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 5);
    let y = t.declare_bv("y", 5);
    let product = t.bvmul(x, y);
    let zero = t.bv_zero(5);
    let one = t.bv_u64(1, 5);
    let p0 = t.eq(product, zero);
    let p1 = t.eq(product, one);
    let options = BridgeOptions::default();
    let open = mod_linear::solve_assertions(&t, &[p0], options.modular).unwrap();
    assert!(!open.is_closed());
    assert!(open.closed_model(&t).is_none());
    assert!(matches!(solve_assertions(&t, &[p0], options).outcome, BridgeOutcome::Simplified));
    let conflicting = solve_assertions(&t, &[p0, p1], options);
    assert!(matches!(&conflicting.outcome, BridgeOutcome::Unsat(witness) if witness.verify()));
    let guard = t.declare_bool("g");
    let x0 = t.eq(x, zero);
    let x1 = t.eq(x, one);
    for outside in [t.or2(guard, x0), t.not(x0), t.ite(guard, x0, x1)] {
        let root = t.and2(x1, outside);
        let scope = mod_linear::solve_assertions(&t, &[root], options.modular).unwrap();
        assert_eq!(scope.unextracted(), &[outside]);
        assert_eq!(scope.groups()[&5].sources(), &[x1]);
        let result = solve_assertions(&t, &[root], options);
        assert!(matches!(result.outcome, BridgeOutcome::Simplified));
    }
}

#[test]
fn recovery_keeps_modular_columns_when_a_deeper_slice_replaces_the_cached_carry() {
    let mut t = Terms::new();
    let [u, w, v, a, b, pad] = ["u", "w", "v", "a", "b", "pad"].map(|name| t.declare_bv(name, 8));
    let [one, three, four, six] = [1, 3, 4, 6].map(|n| t.bv_u64(n, 8));
    let uw = t.bvadd(u, w);
    let f = t.bvmul(three, uw);
    // At depth 31, low(f) distributes through the product but not u+w.
    let padded = (0..31).fold(f, |sum, _| t.bvadd(sum, pad));
    t.extract(padded, 6, 0);
    let cut = t.cached_extract(f, 6, 0).unwrap();
    let low_v = t.extract(v, 6, 0);
    let and = t.bvand(cut, low_v);
    let zero = t.bv_zero(1);
    let carry = t.concat(and, zero);
    let xor = t.bvxor(f, v);
    let sum = t.bvadd(xor, carry);
    let ab = t.bvxor(a, b);
    let abv = t.bvxor(ab, v);
    let roots = [t.eq(sum, six), t.eq(ab, one), t.eq(abv, four)];
    let opts = BridgeOptions::default();
    let meter = Meter::default();
    let mut basis = None;
    solve_metered(&t, &roots, opts, Scope::Base(&mut basis), &meter);
    let base = basis.as_deref().unwrap();
    let fixed = WordFact::Constant { term: v, value: BvVal::from_u64(5, 8) };
    let imports = base.closure.iter().filter(|e| e.direction == Direction::Gf2ToMod);
    assert!(imports.clone().any(|e| e.fact == fixed));

    // The full-depth slice now distributes through u+w. The original carry
    // is still exact, but fresh modular extraction no longer exposes v.
    assert_ne!(t.extract(f, 6, 0), cut);
    let probe = solve_metered(&t, &roots, opts, Scope::Probe(Some(base)), &meter);
    let rows: Vec<_> = probe.stats.modular.iter().map(|m| m.rows).collect();
    assert_eq!(rows, [roots.len(), roots.len() + imports.count()]);
    // 3*171 = 1 mod 256; the plan must supply v=5, not the raw candidate 6.
    let seed = assigned(&[(u, 171), (a, 1)], 8);
    let model = probe.recovery.unwrap().checked_model(&t, seed).unwrap();
    assert_eq!(model.eval_bv(&t, v), Some(BvVal::from_u64(5, 8)));
    assert!(roots.iter().all(|&root| model.eval_bool(&t, root) == Some(true)));

    // Even after a deeper slice replaces the cached extract entry, structural
    // carry matching keeps column `v` exposed in ordinary solving, while a
    // caller lacking the width group or a referenced column still declines cleanly.
    let links = Links { facts: std::slice::from_ref(&fixed), trace: None };
    let block = mod_linear::solve_linked(&t, &roots[..], opts.modular, links, None, &meter).expect("column v retained");
    assert!(block.groups()[&8].columns().contains(&v));
    let missing = t.declare_bv("missing", 8);
    let equal = WordFact::Equal { left: ab, right: missing, bits: 8 };
    for (input, fact) in [(&[][..], &fixed), (&roots[..], &equal)] {
        let links = Links { facts: std::slice::from_ref(fact), trace: None };
        let err = mod_linear::solve_linked(&t, input, opts.modular, links, None, &meter).unwrap_err();
        assert_eq!(err.reason, ModLimit::Verification);
    }
}

#[test]
fn inactive_cached_constants_do_not_enter_a_probe_recovery_plan() {
    let mut t = Terms::new();
    let [x, y] = ["x", "y"].map(|name| t.declare_bv(name, 8));
    let [one, three, nine] = [1, 3, 9].map(|v| t.bv_u64(v, 8));
    let triple = t.bvmul(x, three);
    let roots = [t.eq(triple, nine), t.eq(y, one)];
    let opts = BridgeOptions::default();
    let mut basis = None;
    solve_metered(&t, &roots[..1], opts, Scope::Base(&mut basis), &Meter::default());
    let base = basis.as_deref().unwrap();
    let constant = WordFact::Constant { term: x, value: BvVal::from_u64(3, 8) };
    assert!(base.closure.iter().any(|e| e.fact == constant));

    // The full modular model is valid independently of optional imports.
    // The probe plan alone must neither pin x nor validate a wrong x.
    let probe = solve_metered(&t, &roots, opts, Scope::Probe(Some(base)), &Meter::default());
    assert_closed(&t, &roots, &probe);
    let plan = probe.recovery.unwrap();
    assert!(plan.words().iter().all(|word| word.target != x));
    assert!(plan.checked_model(&t, assigned(&[(x, 0)], 8)).is_none());
    let recovered = plan.checked_model(&t, assigned(&[(x, 3)], 8)).unwrap();
    assert!(roots.iter().all(|&root| recovered.eval_bool(&t, root) == Some(true)));
}

#[test]
fn recovery_excludes_private_witnesses_and_checks_every_root() {
    let mut t = Terms::new();
    let nan = t.fp_nan(Format::new(8, 24).unwrap());
    let encoded = t.fp_to_ieee(nan);
    let private = t.nan_encodings().next().unwrap();
    let pattern = BvVal::from_u64(0x7fc0_0001, 32);
    let target = t.bv(pattern.clone());
    let root = t.eq(private, target);
    let aux = t.auxiliary(Sort::BitVec(32));
    let aux_root = t.eq(aux, target);
    for assertion in [root, aux_root] {
        let result = solve_assertions(&t, &[assertion], BridgeOptions::default());
        assert!(matches!(result.outcome, BridgeOutcome::Simplified));
        let plan = result.recovery.unwrap();
        assert!(plan.bits().substitutions().is_empty() && plan.words().is_empty());
        assert!(plan.checked_model(&t, Model::default()).is_none());
        assert!(
            mod_linear::solve_assertions(&t, &[assertion], ModOptions::default()).unwrap().closed_model(&t).is_none()
        );
    }
    let x = t.declare_bv("x", 32);
    let set = t.eq(x, target);
    let result = solve_assertions(&t, &[root, set], BridgeOptions::default());
    let mut model = Model::default();
    model.vars.insert(private, Value::Bv(pattern.clone()));
    model.discard_auxiliaries(&t);
    let plan = result.recovery.unwrap();
    assert!(plan.checked_model(&Terms::new(), model.clone()).is_none());
    let model = plan.checked_model(&t, model).unwrap();
    assert!(model.var_value(private).is_none());
    assert_eq!(model.eval_bv(&t, encoded), Some(pattern));
    assert_eq!(model.eval_bool(&t, set), Some(true));
}

#[test]
fn word_and_bit_recovery_are_disjoint_and_acyclic() {
    let mut t = Terms::new();
    let [x, y, z, w] = ["x", "y", "z", "w"].map(|s| t.declare_bv(s, 5));
    let sum = t.bvadd(x, y);
    let parity = t.bvxor(z, w);
    let seven = t.bv_u64(7, 5);
    let two = t.bv_u64(2, 5);
    let roots = [t.eq(sum, seven), t.eq(parity, two)];
    let result = solve_assertions(&t, &roots, BridgeOptions::default());
    assert_closed(&t, &roots, &result);
    let plan = result.recovery.unwrap();
    assert!(plan.words().iter().any(|s| s.target == x));
    assert!(plan.bits().substitutions().iter().any(|s| s.target.term == z));
    for s in plan.bits().substitutions() {
        assert_ne!(s.target.term, x);
        assert_ne!(s.target.term, y);
    }
    let model = plan.checked_model(&t, assigned(&[(y, 10), (w, 19)], 5)).unwrap();
    assert_eq!(model.eval_bv(&t, x), Some(BvVal::from_u64(29, 5)));
    assert_eq!(model.eval_bv(&t, z), Some(BvVal::from_u64(17, 5)));
    let guard = t.bvult(y, x);
    let result = solve_assertions(&t, &[roots[0], guard], BridgeOptions::default());
    assert!(result.recovery.unwrap().checked_model(&t, assigned(&[(y, 5)], 5)).is_none());
}

#[test]
fn gf2_refutation_checks_imported_prefix_rows() {
    let mut t = Terms::new();
    let [x, y] = ["x", "y"].map(|s| t.declare_bv(s, 5));
    let three = t.bv_u64(3, 5);
    let nine = t.bv_u64(9, 5);
    let tx = t.bvmul(x, three);
    let ty = t.bvmul(y, three);
    let xor = t.bvxor(x, y);
    let roots = [t.eq(tx, nine), t.eq(ty, nine), t.eq(xor, three)];
    let result = solve_assertions(&t, &roots, BridgeOptions::default());
    assert_eq!(result.stats.rounds, 2);
    let BridgeOutcome::Unsat(BridgeWitness::Gf2(block)) = result.outcome else {
        panic!("expected GF(2) contradiction")
    };
    assert!(block.verified_contradiction());
    let Gf2Status::Inconsistent { lambda } = &block.factorization().status else { panic!("missing witness") };
    assert!(lambda.ones().any(|i| i >= block.sources().len()));
}

#[test]
fn all_three_bit_models_respect_every_published_fact() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 3);
    let y = t.declare_bv("y", 3);
    let c = t.bv_u64(3, 3);
    let triple = t.bvmul(c, x);
    let sum = t.bvadd(triple, y);
    let diff = t.bvsub(x, y);
    let xor = t.bvxor(x, y);
    let neg = t.bvneg(y);
    let doubled = t.bvadd(x, x);
    let and = t.bvand(x, y);
    let product = t.bvmul(x, y);
    for a in [sum, diff, doubled, product] {
        for b in [xor, neg, and] {
            for k in 0..8 {
                let left = t.bv_u64(k, 3);
                let right = t.bv_u64(k ^ 5, 3);
                let roots = [t.eq(a, left), t.eq(b, right)];
                let result = solve_assertions(&t, &roots, BridgeOptions::default());
                assert!(!matches!(result.outcome, BridgeOutcome::Fallback(_)));
                for u in 0..8 {
                    for v in 0..8 {
                        let model = assigned(&[(x, u), (y, v)], 3);
                        if roots.iter().all(|&r| model.eval_bool(&t, r) == Some(true)) {
                            assert!(!matches!(result.outcome, BridgeOutcome::Unsat(_)));
                            for e in &result.exchanges {
                                check_fact(&t, &model, &e.fact);
                            }
                        }
                    }
                }
                if let BridgeOutcome::ClosedSat(_) = result.outcome {
                    assert_closed(&t, &roots, &result);
                }
            }
        }
    }
}

#[test]
fn modular_prefix_budget_precedes_gf2_refutation() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 5);
    let three = t.bv_u64(3, 5);
    let roots = [t.eq(x, three), t.ff()];
    let opts = BridgeOptions::default();
    let capped = solve_assertions(&t, &roots, BridgeOptions { max_work: 0, ..opts });
    assert!(matches!(capped.outcome, BridgeOutcome::Fallback(BridgeLimit::Work)));
    assert!(capped.stats.work > 0 && capped.stats.gf2.is_empty());
    assert!(capped.exchanges.is_empty() && capped.recovery.is_none());

    let full = solve_assertions(&t, &roots, opts);
    assert!(matches!(&full.outcome, BridgeOutcome::Unsat(w) if w.verify()));
    // With only x = 3, the same allowance pays for the prefix, but not the
    // subsequent GF query. Even the already published fact must disappear.
    let opt = BridgeOptions { max_work: full.stats.work, ..opts };
    let capped = solve_assertions(&t, &roots[..1], opt);
    assert!(matches!(capped.outcome, BridgeOutcome::Fallback(BridgeLimit::Work)));
    assert!(capped.stats.mod_to_gf2 > 0);
    assert!(capped.exchanges.is_empty() && capped.recovery.is_none());
}

#[test]
fn aggregate_work_interrupts_proofs_within_one_width_group() {
    let mut t = Terms::new();
    let three = t.bv_u64(3, 5);
    let mut roots = vec![t.ff()];
    for i in 0..16 {
        let x = t.declare_bv(&format!("x{i}"), 5);
        roots.push(t.eq(x, three));
    }
    let opts = BridgeOptions::default();
    let base = mod_linear::solve_assertions(&t, &roots, opts.modular).unwrap().work.limb_work;
    let full = solve_assertions(&t, &roots, opts);
    assert!(matches!(&full.outcome, BridgeOutcome::Unsat(w) if w.verify()));
    let proof_work = full.stats.modular[0].limb_work - base;
    assert_eq!(full.stats.work, proof_work);
    let max_work = proof_work / 2;
    let capped = solve_assertions(&t, &roots, BridgeOptions { max_work, ..opts });
    assert!(matches!(capped.outcome, BridgeOutcome::Fallback(BridgeLimit::Work)));
    assert!(capped.stats.work > max_work && capped.stats.work < proof_work);
    assert_eq!(capped.stats.modular[0].limb_work, base + capped.stats.work);
    assert!(capped.stats.gf2.is_empty() && capped.exchanges.is_empty() && capped.recovery.is_none());
}

#[test]
fn aggregate_work_interrupts_cancelling_xor_queries_before_the_final_atom() {
    let mut t = Terms::new();
    let xs: Vec<_> = (0..800).map(|i| t.declare_bv(&format!("x{i}"), 3)).collect();
    let left = xs.iter().copied().reduce(|a, b| t.bvxor(a, b)).unwrap();
    let right = xs.iter().rev().copied().reduce(|a, b| t.bvxor(a, b)).unwrap();
    let cancelled = t.bvxor(left, right);
    let z = t.declare_bv("z", 3);
    let p = t.bvxor(cancelled, z);
    let three = t.bv_u64(3, 3);
    let triple = t.bvmul(p, three);
    let zero = t.bv_zero(3);
    let roots = [t.eq(triple, zero)];
    let opts = BridgeOptions { max_rounds: 1, ..BridgeOptions::default() };
    let full = solve_assertions(&t, &roots, opts);
    let gf = &full.stats.gf2[0];
    assert!(gf.atom_entries > 640_000);
    assert!(full.stats.work >= gf.atom_entries + gf.xor_work);

    // Cut off first during traversal, then in intermediate merges. The two
    // runs do identical domain work, so only query charges differ in ticks.
    let mut domain_ticks = None;
    for max_work in [100, 100_000] {
        let opts = BridgeOptions { max_work, ..opts };
        let capped = solve_assertions(&t, &roots, opts);
        assert!(matches!(capped.outcome, BridgeOutcome::Fallback(BridgeLimit::Work)));
        assert!(capped.exchanges.is_empty() && capped.recovery.is_none());
        assert!(capped.stats.work > max_work);
        let gf = &capped.stats.gf2[0];
        assert!(gf.normalized_nodes + gf.atom_entries + gf.xor_work < 2 * max_work);
        let meter = Meter { limit: Some(u64::MAX), ..Meter::default() };
        let pass = solve_metered(&t, &roots, opts, Scope::Single, &meter);
        assert_eq!(pass.stats, capped.stats);
        let non_query = meter.spent.get() - pass.stats.work as u64;
        assert_eq!(*domain_ticks.get_or_insert(non_query), non_query);
    }
}

#[test]
fn coverage_checks_also_require_work_on_an_open_scope() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 5);
    let y = t.declare_bv("y", 5);
    let roots = [t.bvult(x, y)];
    let opts = BridgeOptions::default();
    let capped = solve_assertions(&t, &roots, BridgeOptions { max_work: 0, ..opts });
    assert!(matches!(capped.outcome, BridgeOutcome::Fallback(BridgeLimit::Work)));
    assert!(capped.exchanges.is_empty() && capped.recovery.is_none());
    assert!(matches!(solve_assertions(&t, &roots, opts).outcome, BridgeOutcome::Simplified));
}

#[test]
fn bridge_caps_fail_closed() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 5);
    let three = t.bv_u64(3, 5);
    let x3 = t.eq(x, three);
    let opts = BridgeOptions::default();
    for (opt, expected) in [
        (BridgeOptions { max_rounds: 0, ..opts }, BridgeLimit::Rounds),
        (BridgeOptions { max_work: 0, ..opts }, BridgeLimit::Work),
        (BridgeOptions { max_facts: 0, ..opts }, BridgeLimit::Facts),
        (
            BridgeOptions { gf2: Gf2Options { max_nodes: 0, ..opts.gf2 }, ..opts },
            BridgeLimit::Gf2(Gf2Limit::Normalization),
        ),
        (
            BridgeOptions { modular: ModOptions { max_width: 4, ..opts.modular }, ..opts },
            BridgeLimit::Modular(ModLimit::Width),
        ),
    ] {
        let result = solve_assertions(&t, &[x3], opt);
        assert!(matches!(result.outcome, BridgeOutcome::Fallback(reason) if reason == expected));
        assert!(result.exchanges.is_empty() && result.recovery.is_none());
        assert_eq!(result.stats, solve_assertions(&t, &[x3], opt).stats);
    }
}
