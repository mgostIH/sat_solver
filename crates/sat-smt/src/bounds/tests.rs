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
            assert_eq!(graph.propagate(), GraphStatus::Ok, "affordable propagation");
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
fn select_values_are_opaque_vertices_not_a_monotone_array() {
    for w in [4, 64, 72, 73] {
        let mut s = Solver::new();
        let p = s.declare_array("P", 4, w);
        let j = s.declare_bv("j", 4);
        let one = s.bv_u64(1, 4);
        let next = s.bvadd(j, one);
        let a = s.select(p, j);
        let b = s.select(p, next);
        let z = s.declare_bv("z", w);
        let inc = s.bvult(a, b);
        let upper = s.bvule(b, z);
        let backwards = s.bvule(z, a);
        let mut stats = CheckTelemetry::default();
        let out = simplify(&mut s, &[], &[inc, upper, backwards], MAX_WORK, None, &mut stats).unwrap();
        if w <= 72 {
            assert_eq!(out, Some(vec![s.ff()]));
            assert!(stats.bounds_discharged > 0);
        } else {
            assert_eq!(out, None);
        }
        let idx_order = s.bvult(j, next);
        let reverse = s.bvult(b, a);
        let result = s.check_sat_assuming(&[idx_order, reverse]);
        let model = result.model().expect("index order cannot order the contents");
        assert_eq!(model.eval_bool(&s, reverse), Some(true));
    }
}

#[test]
fn inherited_signed_guards_need_more_than_unsigned_endpoints() {
    let mut t = Terms::new();
    let [a, b] = ["a", "b"].map(|n| t.declare_bv(n, 8));
    let one = t.bv_u64(1, 8);
    let lt = t.bvult(a, b);
    let slt = t.bvslt(a, b);
    let unsigned = Comparison::parse(&t, lt).unwrap();
    let signed = Comparison::parse(&t, slt).unwrap();
    let meter = Meter::default();
    for ite in [true, false] {
        let mut guards = InheritedGuards::default();
        if ite {
            guards.ite.push((signed, unsigned));
        } else {
            guards.disjoint.push(DisjointGuard { cond: Some(signed), a, b, len_a: one, len_b: one });
        }
        let mut graph = Graph::new(&meter);
        graph.demand(&t, unsigned).unwrap();
        assert!(scan_demands(&t, &[], &guards, &graph, &meter).unwrap().2);
        demand_guards(&t, &guards, &mut graph).unwrap();
        assert!(!scan_demands(&t, &[], &guards, &graph, &meter).unwrap().2);
    }
}

#[test]
fn extended_store_reads_are_forwarding_targets_but_order_premises_are_barriers() {
    let mut t = Terms::new();
    let [i, j, v] = ["i", "j", "v"].map(|n| t.declare_bv(n, 8));
    let limit = t.declare_bv("limit", 9);
    let p = t.declare_bool("p");
    let a = t.declare_array("a", 8, 8);
    let store = t.store(a, i, v);
    let read = t.select_unexpanded(store, j);
    let wide = t.zext(read, 1);
    let eq = t.eq_plain(wide, limit);
    for root in [eq, t.not(eq)] {
        assert!(Comparison::premise(&t, root).is_none());
    }
    let order = t.bvult(wide, limit);
    let nested = t.xor(order, p);
    let mut stats = CheckTelemetry::default();
    assert_eq!(simplify(&mut t, &[], &[order, nested], MAX_WORK, None, &mut stats), Ok(None));
    assert_eq!((stats.bounds_discharged, stats.solve_forward.rewritten), (0, 0));

    let zero = t.bv_zero(8);
    let guard = t.eq(read, zero);
    let hit = t.eq(i, j);
    let source = t.or2(guard, hit);
    let facts = equality::Equalities::build(&mut t, &[], &[source], &Meter::default()).unwrap();
    assert!(matches!(facts.index(i, j), IndexRelation::Unknown));
}

#[test]
fn signed_lifts_need_their_own_no_overflow_proof() {
    let mut t = Terms::new();
    let x = t.declare_bv("x", 4);
    let y = t.declare_bv("y", 4);
    let one = t.bv_u64(1, 4);
    let max = t.bv_u64(7, 4);
    let zero = t.bv_zero(4);
    let next = t.bvadd(x, one);
    let diff = t.bvsub(x, y);
    let signed = t.bvslt(x, next);
    let unsigned = t.bvult(x, next);
    let safe = t.bvslt(x, max);
    let neg = t.bvslt(x, zero);
    let pos = t.bvslt(zero, y);
    let sub_less = t.bvslt(diff, x);
    let unsigned_safe = t.bvult(x, max);
    let queries = [signed, unsigned, sub_less, t.bvsle(y, diff), t.bvule(y, diff)];
    for assumptions in [vec![], vec![safe], vec![neg], vec![pos], vec![unsigned_safe], vec![neg, pos]] {
        let meter = Meter { limit: Some(MAX_WORK), ..Meter::default() };
        let mut g = Graph::new(&meter);
        for &root in &assumptions {
            g.assume(&t, Comparison::parse(&t, root).unwrap()).unwrap();
        }
        for &query in &queries {
            g.demand(&t, Comparison::parse(&t, query).unwrap()).unwrap();
        }
        assert_eq!(g.propagate(), GraphStatus::Ok);
        if assumptions.is_empty() {
            assert_eq!(g.prove_comparison(&t, signed), None);
            assert_eq!(g.prove_comparison(&t, unsigned), None);
        }
        if assumptions == [safe] {
            assert_eq!(g.prove_comparison(&t, signed), Some(true));
            assert_eq!(g.prove_comparison(&t, unsigned), None, "-1 + 1 wraps as unsigned");
        }
        let premise = t.and(&assumptions);
        for query in queries {
            if let Some(value) = g.prove_comparison(&t, query) {
                let violation = if value { t.not(query) } else { query };
                let bad = t.and2(premise, violation);
                assert_exhaustively_false(&t, bad, 4);
            }
        }
    }
}

#[test]
fn conditional_index_hits_and_misses_preserve_the_other_branch() {
    for equal in [true, false] {
        let mut s = Solver::new();
        let [i, j, v] = ["i", "j", "v"].map(|n| s.declare_bv(n, 4));
        let g = s.declare_bool("g");
        let zero = s.bv_zero(4);
        let base = s.const_array(4, zero);
        let store = s.store(base, i, v);
        let read = s.select_unexpanded(store, j);
        let hit = s.eq(i, j);
        let condition = if equal { hit } else { s.not(hit) };
        let source = s.implies(g, condition);
        let goal = s.eq(read, v);
        let before = s.and2(source, goal);
        let mut stats = CheckTelemetry::default();
        let roots = simplify(&mut s, &[], &[source, goal], MAX_WORK, None, &mut stats).unwrap().unwrap();
        assert!(roots.contains(&source));
        assert_eq!(stats.solve_forward.rewritten, 1);
        let guarded = if equal {
            s.or2(g, hit)
        } else {
            let ng = s.not(g);
            s.and2(ng, hit)
        };
        let expected = s.ite_direct(guarded, v, zero);
        let expected = s.eq(expected, v);
        assert!(roots.contains(&expected), "{equal}: guarded predicate missing");
        let after = s.and(&roots);
        let mismatch = s.xor(before, after);
        let cnf = s.certified_cnf_assuming(&[mismatch], 0).unwrap();
        let mut solver = sat_cdcl::Solver::default();
        solver.add_cnf(cnf.cnf());
        assert_eq!(solver.solve(), Status::Unsat);
        let mut hit_stats = CheckTelemetry::default();
        let forced = simplify(&mut s, &[hit], &[goal], MAX_WORK, None, &mut hit_stats).unwrap().unwrap();
        assert_eq!(forced, vec![s.tt()]);
        assert_eq!(hit_stats.bounds_alias_collapsed, 1);
        let miss = s.not(hit);
        let not_goal = s.not(goal);
        assert!(s.check_sat_assuming(&[miss, not_goal]).model().is_some(), "no probe-local hit escapes");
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
    let mut roots = vec![first];
    for chunk in many.chunks(MAX_ROOTS / 2) {
        roots.push(terms.or(chunk));
    }
    let start = terms.len();
    let mut stats = CheckTelemetry::default();
    let capped = simplify(&mut terms, &[], &roots, MAX_WORK, None, &mut stats).expect("optional stop");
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
    let local_budget = 1u64 << 20;
    let prior_work = MAX_WORK - local_budget;
    for ticks in [u64::MAX, local_budget / 2] {
        let mut stats = CheckTelemetry { bounds_work: prior_work, ..CheckTelemetry::default() };
        let result = simplify(&mut t, &[], &roots, ticks, None, &mut stats);
        if ticks < local_budget {
            assert_eq!(result, Err(HardStop::TickLimit));
            assert_eq!(stats.bounds_cap_exits, 0);
        } else {
            assert_eq!(result, Ok(None));
            assert_eq!(stats.bounds_cap_exits, 1);
        }
        assert_eq!(stats.bounds_work, prior_work + ticks.min(local_budget));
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
    let group = |terms: &mut Terms, items: &[Term]| -> Vec<Term> {
        items.chunks(MAX_ROOTS / 2).map(|chunk| terms.or(chunk)).collect()
    };
    let full = group(&mut t, &choices[..MAX_OVERLAYS - 1]);
    let exceeded = group(&mut t, &choices);
    let start = t.len();
    // First branch consumes the last alias and emits an ITE; the second
    // hits the alias cap. The final branch overflows the outer scope cap.
    assert_eq!(simplify(&mut t, &[], &exceeded, u64::MAX, None, &mut stats), Ok(None));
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
    assert_eq!(simplify(&mut t, &[], &exceeded, u64::MAX, None, &mut ites), Ok(None));
    assert_eq!(array::forward_roots(&mut t, &[read], None, &mut ites.solve_forward), None);
    assert_eq!((ites.solve_forward.nodes, ites.solve_forward.fallbacks), (512, 2));

    // One fewer disjunct fits exactly when counting the root. A new
    // check has a new allowance and must be able to publish those ITEs.
    let mut fresh = CheckTelemetry::default();
    let rewritten = simplify(&mut t, &[], &full, u64::MAX, None, &mut fresh).expect("funded");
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

#[test]
fn bounds_tick_boundary_conserves_forward_effort_and_outcomes() {
    let build = || {
        let mut t = Terms::new();
        let [x, y, j, v] = ["x", "y", "j", "v"].map(|n| t.declare_bv(n, 8));
        let order = t.bvult(x, y);
        let count = t.bv_u64(4, 8);
        let beyond = t.bvuge(j, count);
        let ram = t.declare_array("ram", 8, 8);
        let store = t.store(ram, j, v);
        let zero = t.bv_zero(8);
        let read = t.select(store, zero);
        let base_read = t.select(ram, zero);
        let eq = t.eq(read, base_read);
        let start = t.len();
        (t, [order, beyond, eq], start)
    };
    let (mut t, roots, _) = build();
    let mut exact_stats = CheckTelemetry::default();
    let ok = simplify(&mut t, &[], &roots, MAX_WORK, None, &mut exact_stats).expect("funded");
    assert!(ok.is_some());
    let cost = exact_stats.bounds_work;
    assert!(cost > 1);
    for (ticks, expects_err) in [(cost - 1, true), (cost, false), (cost + 1, false)] {
        let (mut s_t, roots, start) = build();
        let mut st = CheckTelemetry::default();
        let res = simplify(&mut s_t, &[], &roots, ticks, None, &mut st);
        if expects_err {
            assert_eq!(res, Err(HardStop::TickLimit), "ticks={ticks} cost={cost}");
        } else {
            assert!(res.is_ok(), "ticks={ticks} cost={cost}: {res:?}");
        }
        assert_eq!(st.bounds_work, ticks.min(cost));
        if expects_err {
            assert_eq!(s_t.len(), start);
            assert!(st.solve_forward.visits > 0, "forwarding effort must be retained on TickLimit");
            assert_eq!(st.solve_forward.selects, 1);
            assert_eq!(st.solve_forward.alias.different, 1);
            assert_eq!(st.solve_forward.rewritten, 0);
            assert_eq!(st.solve_forward.new_terms, 0);
        } else {
            assert_eq!(st.solve_forward.rewritten, 1);
        }
    }
}

#[test]
fn collect_facts_protects_extracted_premises_from_self_discharge() {
    let assert_equiv = |s: &mut Solver, roots: &[Term], label: &str| {
        let before = s.and(roots);
        let mut stats = CheckTelemetry::default();
        let rewritten = simplify(s, &[], roots, MAX_WORK, None, &mut stats).expect("funded");
        assert!(rewritten.is_some(), "{label}: expected observable rewrite so protection is exercised");
        let after = s.and(&rewritten.expect("checked Some"));
        let mismatch = s.xor(before, after);
        let cnf = s.certified_cnf_assuming(&[mismatch], 0).expect("eager encoding");
        let mut cdcl = sat_cdcl::Solver::default();
        cdcl.add_cnf(cnf.cnf());
        assert_eq!(cdcl.solve(), Status::Unsat, "{label}: protection failed equivalence");
    };

    // Scalar-only: `C = (y < x)`, `T = ite(C, v, w) + 1`, roots
    // `[y < T, !(x < T || p), C xor q, (x & y) == x]`.
    // Substitution must rewrite `C` in `C xor q` without rewriting `C` inside protected `x < T`.
    {
        let mut s = Solver::new();
        let [x, y, v, w] = ["x", "y", "v", "w"].map(|n| s.declare_bv(n, 8));
        let [p, q] = ["p", "q"].map(|n| s.declare_bool(n));
        let c = s.bvult(y, x);
        let one = s.bv_u64(1, 8);
        let ite = s.ite(c, v, w);
        let t = s.bvadd(ite, one);
        let r0 = s.bvult(y, t);
        let x_lt_t = s.bvult(x, t);
        let x_lt_t_or_p = s.or2(x_lt_t, p);
        let r1 = s.not(x_lt_t_or_p);
        let r2 = s.xor(c, q);
        let mask = s.bvand(x, y);
        let r3 = s.eq(mask, x);
        assert_equiv(&mut s, &[r0, r1, r2, r3], "scalar-ite-barrier");
    }

    // Forwarding-only: `T = select(store(const_array(0), x, 1), y) + 1`,
    // roots `[y < T, !(x < T || p), (x & y) == x, y < x xor q]`.
    {
        let mut s = Solver::new();
        let [x, y] = ["x", "y"].map(|n| s.declare_bv(n, 8));
        let [p, q] = ["p", "q"].map(|n| s.declare_bool(n));
        let zero = s.bv_zero(8);
        let one = s.bv_u64(1, 8);
        let empty = s.const_array(8, zero);
        let arr = s.store(empty, x, one);
        let rd = s.select(arr, y);
        let t = s.bvadd(rd, one);
        let r0 = s.bvult(y, t);
        let x_lt_t = s.bvult(x, t);
        let x_lt_t_or_p = s.or2(x_lt_t, p);
        let r1 = s.not(x_lt_t_or_p);
        let mask = s.bvand(x, y);
        let r2 = s.eq(mask, x);
        let y_lt_x = s.bvult(y, x);
        let r3 = s.xor(y_lt_x, q);
        assert_equiv(&mut s, &[r0, r1, r2, r3], "forwarding-store-barrier");
    }

    // Forwarding-only without XOR: `y < x` is derived from `y < T && T <= x`,
    // and forwarding must not skip the store inside the protected premise `x < T`.
    // Include an independent non-aliasing read so forwarding must actually run.
    {
        let mut s = Solver::new();
        let [x, y, z] = ["x", "y", "z"].map(|n| s.declare_bv(n, 8));
        let p = s.declare_bool("p");
        let zero = s.bv_zero(8);
        let one = s.bv_u64(1, 8);
        let empty = s.const_array(8, zero);
        let arr = s.store(empty, x, one);
        let rd = s.select(arr, y);
        let t = s.bvadd(rd, one);
        let r0 = s.bvult(y, t);
        let x_lt_t = s.bvult(x, t);
        let x_lt_t_or_p = s.or2(x_lt_t, p);
        let r1 = s.not(x_lt_t_or_p);
        let mask = s.bvand(x, y);
        let r2 = s.eq(mask, x);
        let z_eq_x = s.eq(z, x);
        let z_ne_x = s.not(z_eq_x);
        let z_rd = s.select(arr, z);
        let r3 = s.eq(z_rd, zero);
        let roots = [r0, r1, r2, z_ne_x, r3];
        let before = s.and(&roots);
        let mut stats = CheckTelemetry::default();
        let rewritten = simplify(&mut s, &[], &roots, MAX_WORK, None, &mut stats).expect("funded");
        assert!(rewritten.is_some(), "expected forced forwarding rewrite");
        assert!(stats.solve_forward.rewritten >= 1, "expected forwarding to run");
        let after = s.and(&rewritten.expect("checked Some"));
        let mismatch = s.xor(before, after);
        let cnf = s.certified_cnf_assuming(&[mismatch], 0).expect("eager encoding");
        let mut cdcl = sat_cdcl::Solver::default();
        cdcl.add_cnf(cnf.cnf());
        assert_eq!(cdcl.solve(), Status::Unsat, "forwarding-no-xor: protection failed equivalence");
    }
}

#[test]
fn protected_descendant_is_not_counted_as_discharged() {
    // Both `reads == false` and `reads == true` with no-op forwarding must
    // exclude protected descendants from discharge counting.
    for with_nested_read in [false, true] {
        let mut s = Solver::new();
        let [x, y, v0, w] = ["x", "y", "v", "w"].map(|n| s.declare_bv(n, 8));
        let p = s.declare_bool("p");
        let one = s.bv_u64(1, 8);
        let v = if with_nested_read {
            let ram = s.declare_array("ram", 8, 8);
            let st = s.store(ram, x, one);
            s.select(st, y)
        } else {
            v0
        };
        let c = s.bvult(y, x);
        let ite = s.ite(c, v, w);
        let t = s.bvadd(ite, one);
        let r0 = s.bvult(y, t);
        let x_lt_t = s.bvult(x, t);
        let x_lt_t_or_p = s.or2(x_lt_t, p);
        let r1 = s.not(x_lt_t_or_p);
        let mut stats = CheckTelemetry::default();
        let out = simplify(&mut s, &[], &[r0, r1], MAX_WORK, None, &mut stats).expect("funded");
        assert_eq!(out, None, "with_nested_read={with_nested_read}");
        assert_eq!(stats.bounds_discharged, 0, "with_nested_read={with_nested_read}");
        if with_nested_read {
            assert!(stats.solve_forward.visits > 0, "expected forwarding attempt on nested read");
        }
    }
}

#[test]
fn ite_activation_vertex_cap_records_bounds_cap_exit() {
    let mut s = Solver::new();
    let mut roots = Vec::new();
    for i in 0..126 {
        let a = s.declare_bv(&format!("a{i}"), 8);
        let b = s.declare_bv(&format!("b{i}"), 8);
        roots.push(s.bvult(a, b));
    }
    let [r, u, a] = ["r", "u", "a"].map(|n| s.declare_bv(n, 8));
    roots.push(s.bvult(r, u));
    let cond = s.eq(u, r);
    let zero = s.bv_zero(8);
    let picked = s.ite(cond, a, zero);
    let lt = s.bvult(picked, u);
    roots.push(s.not(lt));
    let mut stats = CheckTelemetry::default();
    let _ = simplify(&mut s, &[], &roots, MAX_WORK, None, &mut stats).expect("optional stop");
    assert!(stats.bounds_cap_exits >= 1, "expected vertex-cap exit during ITE activation");
}

#[test]
fn pre_cancelled_stop_returns_cancelled_not_cap_exit() {
    let mut s = Solver::new();
    let [x, y, j, v] = ["x", "y", "j", "v"].map(|n| s.declare_bv(n, 8));
    let order = s.bvult(x, y);
    let ram = s.declare_array("ram", 8, 8);
    let st = s.store(ram, j, v);
    let rd = s.select(st, x);
    let zero = s.bv_zero(8);
    let eq = s.eq(rd, zero);
    let stop = Arc::new(AtomicBool::new(true));
    let mut stats = CheckTelemetry::default();
    let res = simplify(&mut s, &[], &[order, eq], MAX_WORK, Some(&stop), &mut stats);
    assert_eq!(res, Err(HardStop::Cancelled));
    assert_eq!(stats.bounds_cap_exits, 0);
}

#[test]
fn ite_implied_edge_invalidates_cached_spfa_rows() {
    // Satisfiable transitive query: `x < z && x != z` caches row `x`;
    // refuting `x == z` adds `x <= y` between existing vertices; with `y < w`,
    // proving `x < w` requires invalidating cached row `x` (there is no contradiction).
    let mut s = Solver::new();
    let [x, y, z, w, a] = ["x", "y", "z", "w", "a"].map(|n| s.declare_bv(n, 8));
    let q = s.declare_bool("q");
    let r0 = s.bvult(x, z);
    let x_eq_z = s.eq(x, z);
    let r1 = s.not(x_eq_z);
    let r2 = s.bvult(y, w);
    let picked = s.ite(x_eq_z, a, y);
    let picked_lt_x = s.bvult(picked, x);
    let r3 = s.not(picked_lt_x);
    let x_lt_w = s.bvult(x, w);
    let r4 = s.xor(q, x_lt_w);
    let mut stats = CheckTelemetry::default();
    let out = simplify(&mut s, &[], &[r0, r1, r2, r3, r4], MAX_WORK, None, &mut stats).expect("funded");
    let rewritten = out.expect("expected transitive rewrite via invalidated row x");
    let not_q = s.not(q);
    assert!(rewritten.contains(&not_q), "expected x < w discharged to true, got {rewritten:?}");
}

#[test]
fn negative_diagonal_refutes_before_prefix_overflow() {
    let mut s = Solver::new();
    let [x, y] = ["x", "y"].map(|n| s.declare_bv(n, 64));
    let zero = s.bv_zero(64);
    let max = s.bv_ones(64);
    let r0 = s.eq(x, zero);
    let r1 = s.eq(x, max);
    let r2 = s.bvult(x, y);
    let x_hi = s.extract(x, 63, 63);
    let y_hi = s.extract(y, 63, 63);
    let r3 = s.eq(x_hi, y_hi);
    let mut stats = CheckTelemetry::default();
    let out = simplify(&mut s, &[], &[r0, r1, r2, r3], MAX_WORK, None, &mut stats).expect("funded");
    assert_eq!(out, Some(vec![s.ff()]));
}

#[test]
fn disjoint_interval_guard_collapses_stack_return_alias() {
    // SysV stack separation: `n == 0 || (!(dst - sp < 8) && !(sp - dst < n))`
    // with `dst_ok`, `rcx != 0`, `rcx <= n`, read `sp + 7`, write `dst + (n - rcx)`.
    let mut s = Solver::new();
    let [dst, n, rcx, sp] = ["dst", "n", "rcx", "sp"].map(|k| s.declare_bv(k, 64));
    let v = s.declare_bv("v", 8);
    let zero = s.bv_zero(64);
    let neg1 = s.bv_ones(64);
    let seven = s.bv_u64(7, 64);
    let eight = s.bv_u64(8, 64);
    let n_zero = s.eq(n, zero);
    let nm1 = s.bvadd(n, neg1);
    let dst_end = s.bvadd(dst, nm1);
    let dst_last = s.ite(n_zero, dst, dst_end);
    let dst_wrap = s.bvult(dst_last, dst);
    let dst_ok = s.not(dst_wrap);
    let d_sp = s.bvsub(dst, sp);
    let sp_d = s.bvsub(sp, dst);
    let sep_a_lt = s.bvult(d_sp, eight);
    let sep_a = s.not(sep_a_lt);
    let sep_b_lt = s.bvult(sp_d, n);
    let sep_b = s.not(sep_b_lt);
    let sep_and = s.and2(sep_a, sep_b);
    let sep = s.or2(n_zero, sep_and);
    let rcx_zero = s.eq(rcx, zero);
    let rcx_nz = s.not(rcx_zero);
    let n_lt_rcx = s.bvult(n, rcx);
    let rcx_le_n = s.not(n_lt_rcx);
    let sp7 = s.bvadd(sp, seven);
    let sp_wrap = s.bvult(sp7, sp);
    let sp_ok = s.not(sp_wrap);
    let off = s.bvsub(n, rcx);
    let w = s.bvadd(dst, off);
    let ram = s.declare_array("ram", 64, 8);
    let st = s.store(ram, w, v);
    let rd_st = s.select(st, sp7);
    let rd_ram = s.select(ram, sp7);
    let same = s.eq(rd_st, rd_ram);
    let bad = s.not(same);
    let roots = [dst_ok, sep, rcx_nz, rcx_le_n, sp_ok, bad];
    let mut stats = CheckTelemetry::default();
    let out = simplify(&mut s, &[], &roots, MAX_WORK, None, &mut stats).expect("funded");
    assert!(out.is_some(), "expected rewrite");
    assert!(stats.bounds_alias_collapsed > 0, "expected stack return alias collapse, stats={stats:?}");
}

#[test]
fn memmove_overlap_guard_collapses_unread_source_alias() {
    // Forward memmove unread-source: `!(src < dst && zext(dst) < zext(n) + zext(src))`
    // with `i < n`, `!(ite(n==0, src, src+n-1) < src)`, `!(ite(n==0, dst, dst+n-1) < dst)`,
    // `!(eq(ram[j], store(ram, dst+i, v)[j]) || !(j-src < n && !(j-src < i+1)))`.
    let mut s = Solver::new();
    let [src, dst, n, i, j] = ["src", "dst", "n", "i", "j"].map(|k| s.declare_bv(k, 64));
    let v = s.declare_bv("v", 8);
    let zero = s.bv_zero(64);
    let one = s.bv_u64(1, 64);
    let neg1 = s.bv_ones(64);
    let n_zero = s.eq(n, zero);
    let nm1 = s.bvadd(n, neg1);
    let src_end = s.bvadd(src, nm1);
    let src_last = s.ite(n_zero, src, src_end);
    let src_wrap = s.bvult(src_last, src);
    let src_ok = s.not(src_wrap);
    let dst_end = s.bvadd(dst, nm1);
    let dst_last = s.ite(n_zero, dst, dst_end);
    let dst_wrap = s.bvult(dst_last, dst);
    let dst_ok = s.not(dst_wrap);
    let src_lt_dst = s.bvult(src, dst);
    let z_src = s.zext(src, 1);
    let z_dst = s.zext(dst, 1);
    let z_n = s.zext(n, 1);
    let z_sum = s.bvadd(z_n, z_src);
    let z_lt = s.bvult(z_dst, z_sum);
    let overlap = s.and2(src_lt_dst, z_lt);
    let not_fwd_overlap = s.not(overlap);
    let i_lt_n = s.bvult(i, n);
    let jm_src = s.bvsub(j, src);
    let j_in_n = s.bvult(jm_src, n);
    let ip1 = s.bvadd(i, one);
    let j_lt_ip1 = s.bvult(jm_src, ip1);
    let j_after_i = s.not(j_lt_ip1);
    let ram = s.declare_array("ram", 64, 8);
    let dst_i = s.bvadd(dst, i);
    let st = s.store(ram, dst_i, v);
    let rd_ram = s.select(ram, j);
    let rd_st = s.select(st, j);
    let same = s.eq(rd_ram, rd_st);
    let guard_j = s.and2(j_in_n, j_after_i);
    let not_guard_j = s.not(guard_j);
    let imp = s.or2(same, not_guard_j);
    let bad = s.not(imp);
    let roots = [src_ok, dst_ok, not_fwd_overlap, i_lt_n, bad];
    let mut stats = CheckTelemetry::default();
    let out = simplify(&mut s, &[], &roots, MAX_WORK, None, &mut stats).expect("funded");
    assert!(out.is_some(), "expected rewrite");
    assert!(stats.bounds_alias_collapsed > 0, "expected memmove OB[29] alias collapse, stats={stats:?}");
}
