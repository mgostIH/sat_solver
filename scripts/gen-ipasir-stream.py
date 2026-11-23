#!/usr/bin/env -S uv run python
"""Generate an incremental AND circuit and sibling path-condition queries."""
import random
import sys

rng = random.Random(13)
print('p inccnf')
# Each output is an AND gate over two inputs.
for gate in range(1, 65):
    a, b, out = 2 * gate - 1, 2 * gate, 128 + gate
    print(-out, a, 0)
    print(-out, b, 0)
    print(out, -a, -b, 0)
for _ in range(1000):
    gates = rng.sample(range(1, 65), 12)
    prefix = [128 + gate for gate in gates]
    forced_input = 2 * gates[-1] - 1
    print('a', *prefix, forced_input, 0)
    print('a', *prefix, -forced_input, 0)
