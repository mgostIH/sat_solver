use super::*;
use crate::{Program, Solver};
use sat_types::Status;

fn assert_exhaustively_false(terms: &Terms, bad: Term, w: u32) {
    let program = Program::compile(terms, &[bad]).expect("predicate is in the word fragment");
    let mut regs = vec![0; program.instrs.len()];
    let mut inputs = vec![0; program.num_inputs()];
    assert!(inputs.len() <= 2);
    for value in 0..(1u64 << (w * inputs.len() as u32)) {
        for (i, input) in inputs.iter_mut().enumerate() {
            *input = (value >> (w * i as u32)) & ((1 << w) - 1);
        }
        assert!(!program.run(&inputs, &mut regs), "unsound implication, {w}-bit inputs {inputs:?}");
    }
}

/// Check every ordered pair of expressions, in both comparison polarities,
/// against all 16^2 and 256^2 assignments, not just one satisfying witness.
#[test]
fn every_proved_order_and_alias_excludes_all_small_counterexamples() {
    for w in [4, 8] {
        let mut t = Terms::new();
        let x = t.declare_bv("x", w);
        let y = t.declare_bv("y", w);
        let zero = t.bv_zero(w);
        let one = t.bv_u64(1, w);
        let max = t.bv_ones(w);
        let half = t.bv_u64((1 << (w - 1)) - 1, w);
        let sum = t.bvadd(x, y);
        let diff = t.bvsub(x, y);
        let decrement = t.bvsub(x, one);
        let twice_x = t.bvadd(x, x);
        let twice_y = t.bvadd(y, y);
        let next = t.bvadd(twice_x, one);
        let xx = t.zext(x, 1);
        let yy = t.zext(y, 1);
        let widened_sum = t.bvadd(xx, yy);
        let wrapped_sum = t.zext(sum, 1);
        let different = t.eq(x, y);
        let different = t.not(different);
        let positive = t.bvult(zero, x);
        let weak = t.bvule(x, y);
        let lt = t.bvult(x, y);
        let ge = t.bvuge(x, y);
        let small = t.bvule(y, half);
        let carry = t.bvult(sum, x);
        let no_carry = t.not(carry);
        let x_zero = t.eq(x, zero);
        let x_max = t.eq(x, max);
        let all =
            [x, y, zero, one, max, sum, diff, decrement, twice_x, twice_y, next, xx, yy, widened_sum, wrapped_sum];
        for assumptions in [
            vec![weak, different],
            vec![weak],
            vec![different],
            vec![positive],
            vec![x_zero],
            vec![x_max],
            vec![carry],
            vec![no_carry],
            vec![lt],
            vec![ge],
            vec![lt, small],
            vec![carry, positive, ge],
        ] {
            let meter = Meter { limit: Some(MAX_WORK), ..Meter::default() };
            let mut graph = Graph::new(&meter);
            for &a in &assumptions {
                let fact = Comparison::parse(&t, a).expect("supported comparison");
                graph.assume(&t, fact).expect("small graph");
            }
            for &word in &all {
                graph.demand_address(&t, word).expect("small word");
            }
            graph.propagate().expect("affordable propagation");
            let mut counterexamples = Vec::new();
            for &a in &all {
                for &b in &all {
                    if a == b || t.width(a) != t.width(b) {
                        continue;
                    }
                    let eq = t.eq(a, b);
                    if graph.prove_disequal(a, b) {
                        counterexamples.push(eq);
                    }
                    for atom in [eq, t.not(eq), t.bvult(a, b), t.bvule(a, b)] {
                        if let Some(value) = graph.prove_comparison(&t, atom) {
                            counterexamples.push(if value { t.not(atom) } else { atom });
                        }
                    }
                }
            }
            assert!(!meter.exhausted.get());
            let premise = t.and(&assumptions);
            let violation = t.or(&counterexamples);
            let bad = t.and2(premise, violation);
            assert_exhaustively_false(&t, bad, w);
            let derived = if assumptions == [weak, different] {
                Some(lt)
            } else if assumptions == [positive] {
                Some(t.bvult(decrement, x))
            } else if assumptions == [lt, small] {
                Some(t.bvult(next, twice_y))
            } else if assumptions == [carry] {
                Some(t.bvult(wrapped_sum, widened_sum))
            } else if assumptions == [no_carry] {
                Some(t.eq(wrapped_sum, widened_sum))
            } else {
                None
            };
            if let Some(goal) = derived {
                assert_eq!(graph.prove_comparison(&t, goal), Some(true), "{assumptions:?}");
            }
            if assumptions == [different] {
                assert_eq!(graph.prove_comparison(&t, lt), None, "no guessed order from !=");
            }
        }
    }
}

/// Pure eager CDCL checks the XOR of original and rewritten formulas. This
/// covers all four independent words (2^32 assignments at w=8) including
/// wrapping addresses, shared reads, opposite directions and satisfiable arms.
#[test]
fn disjunctive_pointer_rewrites_are_equivalent_in_the_eager_encoding() {
    for w in [4, 8] {
        for shared_base in [false, true] {
            let mut s = Solver::new();
            let [src, dst, i, j] = ["src", "dst", "i", "j"].map(|n| s.declare_bv(n, w));
            let dst = if shared_base { src } else { dst };
            let write = s.bvadd(dst, i);
            let read = s.bvadd(src, j);
            let order = s.bvule(dst, src);
            let before = s.bvult(i, j);
            let after = s.bvult(j, i);
            let no_write_wrap = s.bvuge(write, dst);
            let no_read_wrap = s.bvuge(read, src);
            let ram = s.declare_array("ram", w, w);
            let store = s.store(ram, write, j);
            let lhs = s.select(store, read);
            let rhs = s.select(ram, read);
            let same = s.eq(lhs, rhs);
            let bad = s.not(same);
            let impossible = s.and(&[order, before, no_write_wrap, no_read_wrap, bad]);
            let opposite = s.and2(after, bad);
            let possible_wrap = s.and(&[order, before, bad]);
            let same_index = s.eq(i, j);
            let possible_hit = s.and2(same_index, bad);
            for arms in [vec![impossible], vec![impossible, opposite, possible_wrap, possible_hit]] {
                let root = s.or(&arms);
                let mut stats = CheckTelemetry::default();
                let roots = simplify(&mut s, &[], &[root], MAX_WORK, None, &mut stats)
                    .expect("funded")
                    .expect("contextual rewrite");
                assert!(stats.bounds_alias_collapsed > 0);
                let rewritten = s.and(&roots);
                let violation = s.xor(root, rewritten);
                let cnf = s.certified_cnf_assuming(&[violation], 0).expect("eager word and array encoding");
                let mut cdcl = sat_cdcl::Solver::default();
                cdcl.add_cnf(cnf.cnf());
                assert_eq!(cdcl.solve(), Status::Unsat, "w={w}, shared={shared_base}, arms={arms:?}");
            }
        }
    }
}

#[test]
fn a_late_overlay_cap_rolls_back_the_earlier_rebuilt_or() {
    let mut terms = Terms::new();
    let [i, j, k] = ["i", "j", "k"].map(|n| terms.declare_bv(n, 8));
    let ij = terms.bvult(i, j);
    let jk = terms.bvult(j, k);
    let ki = terms.bvule(k, i);
    let impossible = terms.and(&[ij, jk, ki]);
    let p = terms.declare_bool("p");
    let q = terms.declare_bool("q");
    let first = terms.or(&[impossible, p, q]);
    let many: Vec<_> = (0..=MAX_OVERLAYS).map(|i| terms.declare_bool(&format!("choice{i}"))).collect();
    let second = terms.or(&many);
    let start = terms.len();
    let mut stats = CheckTelemetry::default();
    let capped = simplify(&mut terms, &[], &[first, second], MAX_WORK, None, &mut stats).expect("optional stop");
    assert_eq!(capped, None);
    assert_eq!((stats.bounds_cap_exits, stats.bounds_discharged), (1, 0));
    assert_eq!(terms.len(), start);
    let recycled = terms.declare_bool("fresh");
    assert_eq!(recycled.index(), start);
    let retry = simplify(&mut terms, &[], &[first], MAX_WORK, None, &mut stats).expect("funded");
    assert_eq!(retry, Some(vec![terms.or2(p, q)]));
}

#[test]
fn contextual_select_charges_every_masked_rom_layer_in_both_directions() {
    // All reads share the same 7000-node array DAG. Traversing the DAG
    // once is cheap; lowering 100 distinct indices is 1.4M overlay steps.
    let mut t = Terms::new();
    let [x, y, j, v] = ["x", "y", "j", "v"].map(|name| t.declare_bv(name, 8));
    let order = t.bvult(x, y);
    let count = t.bv_u64(100, 8);
    let beyond = t.bvuge(j, count);
    let b = t.declare_array("b", 8, 8);
    let mut a = t.declare_array("a", 8, 8);
    // Identity masks keep the allocated term count small throughout.
    let fixed = t.add_rom(crate::RomTable::new(0, vec![0; 100]));
    let free = t.add_rom(crate::RomTable::new(0, vec![255; 100]));
    for _ in 0..7000 {
        a = t.rom_array(fixed, 8, Some((free, a)));
    }
    let choice = t.ite(order, a, b);
    let stored = t.store(choice, j, v);
    let zero = t.bv_zero(8);
    let mut acc = zero;
    for i in 0..100 {
        let index = t.bv_u64(i, 8);
        let read = t.select(stored, index);
        acc = t.bvxor(acc, read);
    }
    let eq = t.eq(acc, zero);
    let start = t.len();
    let roots = [order, beyond, eq];
    for ticks in [u64::MAX, MAX_WORK / 2] {
        let mut stats = CheckTelemetry::default();
        let result = simplify(&mut t, &[], &roots, ticks, None, &mut stats);
        if ticks < MAX_WORK {
            assert_eq!(result, Err(HardStop::TickLimit));
            assert_eq!(stats.bounds_cap_exits, 0);
        } else {
            assert_eq!(result, Ok(None));
            assert_eq!(stats.bounds_cap_exits, 1);
        }
        assert_eq!(stats.bounds_work, ticks.min(MAX_WORK));
        assert_eq!(stats.solve_forward.alias.different, 100, "forwarding got as far as the shared ITE");
        assert_eq!(stats.solve_forward.cap_exits, 0, "the bounds meter, not forwarding, must stop lowering");
        assert_eq!(stats.solve_forward.rewritten, 0);
        assert_eq!(stats.bounds_alias_collapsed, 0);
        assert_eq!(t.len(), start);
    }
}

#[test]
fn rollback_preserves_forwarding_effort_and_the_shared_alias_cap() {
    let mut t = Terms::new();
    let ram = t.declare_array("ram", 8, 8);
    let [x, y, j, value] = ["x", "y", "j", "value"].map(|name| t.declare_bv(name, 8));
    let mut stats = CheckTelemetry::default();
    // Spend 63 * 65 = 4095 of the check's 4096 alias checks in a prior
    // committed pass. These static misses need no forwarding ITEs.
    let mut stores = ram;
    for k in 0..63 {
        let index = t.bv_u64(k, 8);
        stores = t.store(stores, index, value);
    }
    let reads: Vec<_> = (64..129)
        .map(|k| {
            let index = t.bv_u64(k, 8);
            t.select_unexpanded(stores, index)
        })
        .collect();
    array::forward_roots(&mut t, &reads, None, &mut stats.solve_forward).expect("committed earlier reads");
    let prior = stats.solve_forward;
    assert_eq!((prior.alias.different, prior.rewritten), (4095, 65));

    let stored = t.store(ram, j, value);
    let read = t.select(stored, y);
    let hit = t.eq(read, value);
    let lt = t.bvult(x, y);
    let gt = t.bvult(y, x);
    let mut choices = vec![t.and2(lt, hit), t.and2(gt, hit)];
    choices.extend((2..MAX_OVERLAYS).map(|i| t.declare_bool(&format!("choice{i}"))));
    let full = t.or(&choices[..MAX_OVERLAYS - 1]);
    let exceeded = t.or(&choices);
    let start = t.len();
    // First branch consumes the last alias and emits an ITE; the second
    // hits the alias cap. The final branch overflows the outer scope cap.
    assert_eq!(simplify(&mut t, &[], &[exceeded], u64::MAX, None, &mut stats), Ok(None));
    let spent = stats.solve_forward;
    assert_eq!(stats.bounds_cap_exits, 1);
    assert_eq!((spent.selects, spent.alias.different, spent.alias.may_alias), (67, 4095, 1));
    assert_eq!(spent.cap_exits, 1);
    assert!(spent.visits > prior.visits);
    assert_eq!(spent.nodes, prior.nodes + 1);
    assert_eq!((spent.rewritten, spent.new_terms), (prior.rewritten, prior.new_terms));
    assert_eq!(t.len(), start);
    assert_eq!(array::forward_roots(&mut t, &[read], None, &mut stats.solve_forward), None);
    assert_eq!(stats.solve_forward.cap_exits, 2);
    assert_eq!(stats.solve_forward.alias, spent.alias);
    assert_eq!(t.len(), start);

    // Isolate the last ITE slot with ample alias checks left.
    let mut ites = CheckTelemetry::default();
    ites.solve_forward.nodes = 511;
    assert_eq!(simplify(&mut t, &[], &[exceeded], u64::MAX, None, &mut ites), Ok(None));
    assert_eq!(array::forward_roots(&mut t, &[read], None, &mut ites.solve_forward), None);
    assert_eq!((ites.solve_forward.nodes, ites.solve_forward.fallbacks), (512, 2));

    // One fewer disjunct fits exactly when counting the root. A new
    // check has a new allowance and must be able to publish those ITEs.
    let mut fresh = CheckTelemetry::default();
    let rewritten = simplify(&mut t, &[], &[full], u64::MAX, None, &mut fresh).expect("funded");
    assert!(rewritten.is_some());
    assert_eq!((fresh.bounds_cap_exits, fresh.solve_forward.rewritten, fresh.solve_forward.nodes), (0, 2, 1));
}

#[test]
fn skipped_store_values_do_not_contribute_stale_discharges() {
    let mut t = Terms::new();
    let [i, j, a, b] = ["i", "j", "a", "b"].map(|name| t.declare_bv(name, 8));
    let order = t.bvult(i, j);
    let implied = t.bvule(i, j);
    let value = t.ite(implied, a, b);
    let ram = t.declare_array("ram", 8, 8);
    let store = t.store(ram, i, value);
    let read = t.select(store, j);
    let old = t.select(ram, j);
    let preserved = t.eq(read, old);
    let mut stats = CheckTelemetry::default();
    let rewritten = simplify(&mut t, &[], &[order, preserved], u64::MAX, None, &mut stats).expect("funded");
    assert_eq!(rewritten, Some(vec![order, t.tt()]));
    assert_eq!((stats.bounds_alias_collapsed, stats.bounds_discharged), (1, 0));
}

#[test]
fn bounds_respects_both_configured_and_nested_term_ceilings() {
    let mut s = Solver::new();
    let [i, j, k] = ["i", "j", "k"].map(|n| s.declare_bv(n, 8));
    let [p, q, r] = ["p", "q", "r"].map(|n| s.declare_bool(n));
    let cycle = [s.bvult(i, j), s.bvult(j, k), s.bvule(k, i)];
    let bad = s.and(&cycle);
    let roots = [s.or(&[bad, p, q]), s.or(&[bad, p, r])];
    s.ff();
    let start = s.len();
    // Removing the impossible disjunct needs exactly two new OR nodes.
    let attempt = |terms: &mut Terms| {
        let mut stats = CheckTelemetry::default();
        assert_eq!(simplify(terms, &[], &roots, u64::MAX, None, &mut stats), Ok(None));
        assert_eq!((stats.bounds_cap_exits, stats.bounds_discharged), (1, 0));
        assert_eq!(terms.len(), start);
    };
    s.set_term_limit(Some((start + 1) as u64));
    attempt(&mut s);
    s.set_term_limit(None);
    s.try_rewrite_bounded(start + 1, None, |terms| {
        attempt(terms);
        Some(())
    })
    .expect("outer transaction is intact");
    s.set_term_limit(Some((start + 2) as u64));
    let mut stats = CheckTelemetry::default();
    let rewritten = simplify(&mut s, &[], &roots, u64::MAX, None, &mut stats).expect("funded");
    assert_eq!(rewritten, Some(vec![s.or2(p, q), s.or2(p, r)]));
    assert_eq!(s.len(), start + 2);
}
