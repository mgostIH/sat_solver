# Simulation-based Parallel Sweeping: A New Perspective on Combinational Equivalence Checking

## Citation
Tianji Liu and Evangeline F. Y. Young (CUHK), DAC 2025, 7 pages. `papers/2025-liu-simulation-sweeping.pdf` (author's copy). Built on the open GPU synthesis tool CULS; the engine's code was not public at publication [unverified].

## Problem
SAT sweeping is sequential. Can equivalences of AIG nodes be proved by exhaustive simulation, which parallelises on a GPU?

## Method
Cut sweeping with simulation classes instead of a hash table, and a GPU for the truth tables. The paper does not cite Eén's report.

- Candidate pairs come from random-simulation equivalence classes (representative against each member), as in SAT sweeping.
- *Global* check: full truth table over the union of the two supports when it has at most 16 inputs (32 for outputs).
- *Local* check: common cuts of the pair with at most `k_l = 8` leaves, from priority-cut enumeration with `C = 8` cuts per node; equal local truth tables prove the pair. Unequal tables prove nothing, because the differing patterns may be satisfiability don't-cares.
- Cut quality is the main lever. Three passes use different priorities (leaf fanout, small level, large level; ties by cut size), and a non-representative node prefers cuts similar (Jaccard) to its representative's cuts, so that usable common cuts exist.
- Local checking is repeated after the miter is reduced, since merges change the available cuts.
- Parallelism over truth-table words, over nodes of one level, and over windows.

## Claims
The engine alone proves 4 of 9 large miters, up to 88 times faster than ABC `&cec`; engine plus ABC is 4.9 times faster than ABC alone and than a commercial checker on 16 threads (geometric means).

## Evidence & setup
Nine EPFL/IWLS-2005 designs enlarged with ABC `double` (6 to 62 million nodes), original against `resyn2`-optimised. Xeon Gold 6326 and an RTX A6000 with 48 GB. Reduction by the GPU engine ranges from 0.7% (sqrt) to 100%; on sqrt and voter almost all the time remains in ABC.

## Limitations / caveats
- The benchmarks are copies of small designs against their own light optimisation; `resyn2` makes local changes, which favours local cuts.
- A 48 GB professional GPU and circuits of tens of millions of nodes: outside this project's 8 GB consumer-GPU rule and far from CNF sizes we see (10^4 to 10^5 gates).
- Needs the AIG. Nothing on CNF, proofs or satisfiable (non-equivalent) cases beyond counter-example simulation.

## Relevance to this project
For the cut-sweeping idea: three algorithmic points transfer to a CPU pass and are untested here: several enumeration passes with different priorities, partner-similar cut selection, and repetition after merges. For the GPU track: at our instance sizes the whole truth-table work for `k=8` is a few million 256-bit operations, which the Python census does in seconds on one core, so this is not a GPU workload for us [INFERENCE]. The census also shows cuts reaching 83 to 99% of the simulation bound on four families, which removes most of the candidates a GPU simulator was meant to supply (research-directions, status of 2026-11-22).

## Reproduction idea
In `census.py`, replace the hash-collision rule by simulation-class pairs with common-cut search and the three priority orders, and measure the gain on miter `8fa68e4a`, where plain cut hashing reaches only 26% of the simulation bound.
