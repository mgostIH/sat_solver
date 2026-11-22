# Improving SAT Solvers by Exploiting Empirical Characteristics of CDCL

## Citation

Chanseok Oh, PhD dissertation, New York University, January 2016. This note covers §§2.2–2.3 on LBD and core learnt clauses only.

## Problem

How much of practical CDCL's learnt database needs long-term retention, and which clauses predict useful global lemmas?

## Method

The Glucose-based experiment designates clauses with LBD at or below a chosen limit as permanent core clauses, except when satisfied at root; other clauses are local. It caps local clauses at 20,000 and removes half by clause activity when full. Dynamic LBD reduction can promote local clauses into the core (§2.3.1).

## Claims

Low-LBD clauses collectively form useful lemmas for the real-world instances studied; the dissertation treats this as empirical, not a proof that higher-LBD clauses are unnecessary in general.

## Evidence & setup

Section 2.3 compares core LBD limits 0–10 and Glucose variants on competition-derived benchmarks. The dissertation notes that its Glucose base incorrectly included level zero when computing dynamic LBD; this affects interpretation of small limits.

## Limitations

The hard local-clause bound theoretically sacrifices termination guarantees (§2.3.1). This experiment has two classes, not the exact three-tier recently-used-counter policy used by later solvers. Results are not a validation of any specific tier-2 threshold.

## Relevance

LBD reduction during conflict analysis can safely promote clauses; permanent low-LBD retention and local recency provide testable retention policies without changing inference.

## Reproduction idea

Hold the reduction schedule and all other search settings fixed, compare tier limits with deterministic seeds, and measure both search effort and live-database costs.
