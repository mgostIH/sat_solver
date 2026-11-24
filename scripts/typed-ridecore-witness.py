# /// script
# requires-python = ">=3.11"
# dependencies = ["z3-solver==4.16.0.0"]
# ///
"""Independent replay for the pinned 1.17 GB, line-oriented, one-shot RIDECORE artifact only."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import time

import z3

shared = runpy.run_path(str(Path(__file__).with_name('typed-check.py')))
SOURCE = '1dbbc193c663b0aa332dd83daec77db816e5dda3912669d7d02611c364c32968'
MODEL = '28503d0212d726b66b2b5b537f68f9a7daf53a14183a6c3dda2654e277e279b9'
DECL = re.compile(rb'\(declare-fun ([^\s()|]+) \(\) (.+)\)')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('model', type=Path)
    args = parser.parse_args()
    started = time.monotonic()
    raw_model = args.model.read_bytes()
    if hashlib.sha256(raw_model).hexdigest() != MODEL:
        raise ValueError('expected captured RIDECORE model')
    # The pin fixes the source envelope. It has only simple one-line declarations and assertions,
    # no macros or scoped terms at the command level and one check at the end (checked below).
    with args.source.open('rb') as source:
        if hashlib.file_digest(source, 'sha256').hexdigest() != SOURCE:
            raise ValueError('expected archived RIDECORE input')
        source.seek(0)
        decls, definitions = {}, {}
        for line in source:
            if match := DECL.fullmatch(line.strip()):
                name = match[1].decode()
                if name in decls:
                    raise ValueError(f'duplicate declaration: {name}')
                decls[name] = match[2].decode()
        model = raw_model.decode()
        envelope = list(shared['forms'](model))
        if len(envelope) != 2 or envelope[0] != 'sat':
            raise ValueError('expected one complete SAT model')
        vals, sorts = [], {}
        def sort_of(text):
            if text not in sorts:
                sorts[text] = shared['source_sort'](text)
            return sorts[text]
        for definition in shared['items'](envelope[1]):
            entry = shared['items'](definition)
            if len(entry) != 5 or entry[0] != 'define-fun' or entry[2] != '()' or entry[1] in definitions:
                raise ValueError('unsupported or duplicate model binding')
            name, sort, value = entry[1], entry[3], entry[4]
            if name not in decls or not sort_of(sort).eq(sort_of(decls[name])):
                raise ValueError(f'wrong model binding: {name}')
            definitions[name] = definition
            vals.append((name, sort, value))
        if definitions.keys() != decls.keys():
            raise ValueError('model is not total on declarations')
        # Parse each value in an empty environment. No source symbols, inter-binding dependencies or model completion.
        for start in range(0, len(vals), 512):
            batch = vals[start:start + 512]
            node_values = z3.parse_smt2_string('\n'.join(f'(assert (= {v} {v}))' for _, _, v in batch))
            if len(node_values) != len(batch):
                raise ValueError('missing model value')
            for (name, sort, _), wrapper in zip(batch, node_values):
                if not z3.is_eq(wrapper) or not sort_of(sort).eq(wrapper.arg(0).sort()):
                    raise ValueError('ill-sorted ground model value')
                shared['model_value'](wrapper.arg(0))
        parsed_model = time.monotonic()
        # Use a persistent SMT-LIB parser context with *definitions* for the exact ground values. This avoids
        # per-assertion substitution of 118,700 symbols. The assertion batches introduce no new symbols.
        ctx = z3.ParserContext()
        for start in range(0, len(vals), 512):
            cmds = '\n'.join(definitions[name] for name, _, _ in vals[start:start + 512])
            if len(ctx.from_string(cmds)):
                raise ValueError('unexpected assertion while installing ground definitions')
        source.seek(0)
        total = ndecl = ncheck = 0
        buffer, nbytes = [], 0
        in_info = False
        replay_sha = hashlib.sha256()
        def flush():
            if not buffer:
                return
            assertions = ctx.from_string(b'\n'.join(buffer).decode())
            if len(assertions) != len(buffer):
                raise ValueError('assertion envelope mismatch')
            # Z3 simplification alone need not decide extensional equality between ground arrays.
            # Independent negation-validity check has no source constants left to complete.
            shared['evaluate'](assertions, [], 10)
            buffer.clear()
        for line in source:
            replay_sha.update(line)
            line = line.strip()
            if not line or line.startswith(b';'):
                continue
            if in_info:
                if line == b'|)':
                    in_info = False
            elif line == b'(set-info :source |':
                in_info = True
            elif line.startswith((b'(set-info ', b'(set-logic ')) and ndecl == total == ncheck == 0:
                continue
            elif DECL.fullmatch(line) and ncheck == 0:
                ndecl += 1
            elif line.startswith(b'(assert ') and ncheck == 0:
                buffer.append(line)
                nbytes += len(line)
                total += 1
                if nbytes >= 1 << 20 or len(buffer) == 512:
                    flush()
                    nbytes = 0
            elif line == b'(check-sat)' and ncheck == 0:
                flush()
                ncheck += 1
            elif line == b'(exit)' and ncheck == 1:
                continue
            else:
                raise ValueError('unsupported command in pinned source: ' + str(line[:100]))
        if replay_sha.hexdigest() != SOURCE or in_info or ndecl != 118700 or total != 118686 or ncheck != 1:
            raise ValueError('RIDECORE envelope differs from archive')
        print(json.dumps(dict(status='source_sat_verified', source_sha256=SOURCE, model_sha256=MODEL, assertions=total,
                              values=len(vals), model_s=parsed_model-started, total_s=time.monotonic()-started,
                              z3=z3.get_version_string())))


if __name__ == '__main__':
    main()
