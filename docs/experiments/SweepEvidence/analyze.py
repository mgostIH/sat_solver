import csv
import itertools
import json
import re
import sys
from pathlib import Path

from run import ARCHIVES, LEADS, MISSES

NATIVE = ('conflict sub units_total offered work candidates visited env stale sat unsat unknown '
          'unknown_ticks vars clauses eq depth used extraction rewrite').split()
REFERENCE_NUMBERS = ('round conflict offered used candidates visited env sat unsat unknown eq units '
                     'depth').split()
ROUND_FIELDS = ('conflict depth candidates visited stale env vars clauses sat unsat unknown offered used work '
                'extraction rewrite eq units').split()
STAT = re.compile(r'^c (conflicts|sweep_rounds|sweep|sweep_units|sweep_equivalences|sweep_ticks|'
                  r'sweep_seconds|total_seconds|work-ticks):?\s+(\d+(?:\.\d+)?)\b')
REF_TIME = re.compile(r'^c\s+(\d+\.\d+)\s+\d+\.\d+ %\s+(sweep|total)\s*$')
TERMINAL = {10: 'SATISFIABLE', 20: 'UNSATISFIABLE'}


def nqueries(r):
    return r['sat'] + r['unsat'] + r['unknown']


def tsv(path, rows):
    if not rows:
        raise ValueError(f'no records for {path}')
    with path.open('w') as f:
        writer = csv.DictWriter(f, fieldnames=rows[0], delimiter='\t', restval='-', lineterminator='\n')
        writer.writeheader()
        writer.writerows(rows)


def read_log(path, reference=False):
    rounds, stats = [], {}
    cumulative_units = 0
    with path.open() as f:
        for line in f:
            if reference and line.startswith('sp round='):
                keys = dict(item.split('=', 1) for item in line.split()[1:])
                if keys['skip'] == '-':
                    rounds.append({key: int(keys[key]) for key in REFERENCE_NUMBERS})
            elif not reference and line.startswith('c sweep_timeline '):
                row = dict(zip(NATIVE, map(int, line.split()[2:]), strict=True))
                row['units'] = row['units_total'] - cumulative_units
                cumulative_units = row['units_total']
                rounds.append(row)
            elif line.startswith('s '):
                if 'status' in stats:
                    raise ValueError(f'multiple statuses in {path}')
                stats['status'] = line.strip()[2:]
            elif match := STAT.match(line):
                key, value = match.groups()
                stats[key] = float(value) if '.' in value else int(value)
            elif reference and (match := REF_TIME.match(line)):
                seconds, kind = match.groups()
                stats[f'{kind}_seconds'] = float(seconds)
    return rounds, stats


def stats_match(path, rounds, stats):
    observed = (len(rounds), sum(r['units'] for r in rounds), sum(r['eq'] for r in rounds))
    printed = (stats.get('sweep_rounds', stats.get('sweep', 0)), stats.get('sweep_units', 0),
               stats.get('sweep_equivalences', 0))
    if observed != printed:
        print(f'partial timeline {path}: {observed} != {printed}', file=sys.stderr)
        return False
    return True


def finish(rc, stats, cap):
    if rc in TERMINAL and stats.get('status') == TERMINAL[rc] and 'conflicts' in stats:
        return 'terminal'
    if rc == 0 and stats.get('status') == 'UNKNOWN' and stats.get('conflicts', -1) >= cap:
        return 'cap'
    return 'censored'


def total(rows, key):
    if key == 'queries':
        return sum(map(nqueries, rows))
    return sum(row[key] for row in rows)


def first(rows, predicate):
    return next((r['conflict'] for r in rows if predicate(r)), '-')


def rule(rounds, kind):
    if kind == 'p0':
        if not rounds or rounds[0]['conflict'] != 0:
            return None, 'no-startup'
        checkpoint = 0
        enough = nqueries(rounds[0]) > 0
        insufficient = 'startup-empty'
    else:
        opportunities = [i for i, r in enumerate(rounds) if r['conflict'] <= 10000 and nqueries(r)]
        if len(opportunities) < 2:
            return None, 'no-early-second-query-pass'
        checkpoint = opportunities[1]
        enough = sum(rounds[i]['used'] for i in opportunities[:2]) >= 100000
        insufficient = 'insufficient-early-mini-work'
    if any(r['units'] or r['eq'] for r in rounds[:checkpoint + 1]):
        return checkpoint, 'hit'
    return checkpoint, 'stop' if enough else insufficient


def reports(rounds, observed):
    result = dict(rounds=len(rounds), first_query=first(rounds, nqueries),
                  first_unit=first(rounds, lambda r: r['units']),
                  first_eq=first(rounds, lambda r: r['eq']),
                  first_hit=first(rounds, lambda r: r['units'] or r['eq']))
    result.update({f'all_{key}': total(rounds, key) for key in ('units', 'eq', 'queries', 'env', 'used')})
    result['through_10k_query_rounds'] = sum(bool(nqueries(r)) for r in rounds if r['conflict'] <= 10000)
    for k in ('candidates', 'offered', 'used', 'work', 'queries', 'env', 'units', 'eq'):
        startup = rounds[:1] if rounds and rounds[0]['conflict'] == 0 else []
        result[f'start_{k}'] = total(startup, k) if startup and (k != 'work' or 'work' in startup[0]) else '-'
    if not observed:
        result['yield_class'] = 'censored'
    elif result['start_units'] not in ('-', 0) or result['start_eq'] not in ('-', 0):
        result['yield_class'] = 'startup-hit'
    elif result['first_hit'] != '-':
        result['yield_class'] = 'late-only'
    elif result['all_queries'] == 0:
        result['yield_class'] = 'never-tested'
    else:
        result['yield_class'] = 'observed-zero'
    for kind in ('p0', 'p2'):
        checkpoint, reason = rule(rounds, kind)
        early, late = ([], []) if checkpoint is None else (rounds[:checkpoint + 1], rounds[checkpoint + 1:])
        support = any('work' in row for row in rounds)
        result.update({f'{kind}_{name}': value for name, value in dict(
            decision=reason, cutoff='-' if checkpoint is None else rounds[checkpoint]['conflict'],
            early_mini=total(early, 'used') if early else '-',
            early_work=total(early, 'work') if early and support else '-',
            early_queries=total(early, 'queries') if early else '-',
            late_rounds=len(late) if early else '-',
            late_units=total(late, 'units') if early else '-',
            late_eq=total(late, 'eq') if early else '-',
            late_work=total(late, 'work') if early and support else '-',
        ).items()})
    return result


def numeric(rounds, stats):
    return dict(conflicts=stats.get('conflicts', '-'), status=stats.get('status', '-'),
                sweep_s=stats.get('sweep_seconds', '-'), solver_reported_s=stats.get('total_seconds', '-'),
                sweep_work=stats.get('sweep_ticks', '-'), overall_work=stats.get('work-ticks', '-'),
                traced_work=total(rounds, 'work') if rounds and 'work' in rounds[0] else '-')


def fresh(root, out, prefix, expected):
    cells, all_rounds = [], []
    with (root / 'fresh.jsonl').open() as f:
        for line in f:
            meta = json.loads(line)
            path = root / meta['log']
            rounds, stats = read_log(path)
            ended = finish(meta['rc'], stats, 40000)
            if not stats_match(path, rounds, stats):
                ended = 'partial-timeline'
            ident = {k: meta[k] for k in ('group', 'hash', 'family', 'seed')}
            cells.append(dict(**ident, expected=meta['result'], input_sha256=meta['input_sha256'],
                              rc=meta['rc'], ended=ended, wall_s=meta['wall_s'], solver_cpu_s=meta['solver_cpu_s'],
                              **numeric(rounds, stats), **reports(rounds, ended in ('cap', 'terminal'))))
            for ordinal, row in enumerate(rounds, 1):
                all_rounds.append(dict(**ident, ordinal=ordinal, **{k: row[k] for k in ROUND_FIELDS}))
    if len(cells) != expected or len({(r['hash'], r['seed']) for r in cells}) != len(cells):
        raise ValueError(f'missing or duplicate {prefix} cells')
    tsv(out / f'{prefix}-cells.tsv', cells)
    tsv(out / f'{prefix}-rounds.tsv', all_rounds)
    return cells


def archive(parity, units, out):
    cells = []
    for family, seed, arm in itertools.product('xfb', range(1, 6), ('on', 'ref')):
        copy = family + str(seed)
        cap = 100000 if family == 'x' else 5000
        gid = dict(x=LEADS[1], f=ARCHIVES[0], b=ARCHIVES[1])[family]
        reference = arm == 'ref'
        path = parity / 'logs' / f'h-{arm}-{copy}'
        rounds, stats = read_log(path, reference)
        rc = int(Path(str(path) + '.exit').read_text())
        ended = finish(rc, stats, cap)
        if not stats_match(path, rounds, stats):
            ended = 'partial-timeline'
        cells.append(archive_row('Parity', arm, gid, copy, path, rounds, stats, ended))
    for family, seed, arm in itertools.product('ab', range(1, 6), ('native', 'intervention-long', 'ref')):
        copy = family + str(seed)
        gid = ARCHIVES[2 if family == 'a' else 3]
        terminal = units / 'logs' / f'{arm}-{copy}.solve'
        reference = arm == 'ref'
        end_rounds, end = read_log(terminal, reference)
        if end_rounds:
            end['first_hit'] = first(end_rounds, lambda r: r['units'] or r['eq'])
        if reference:
            path = units / 'logs' / f'trace-ref-{copy}.120000'
            rounds, stats = read_log(path, True)
            rc = int(Path(str(path) + '.exit').read_text())
            ended = finish(rc, stats, 120000)
            if not stats_match(path, rounds, stats):
                ended = 'partial-timeline'
        else:
            path = terminal
            ended = 'trace-prefix' if stats_match(path, end_rounds, end) else 'partial-timeline'
            rounds = [r for r in end_rounds if r['conflict'] <= 120000]
            stats = dict(conflicts=120000, status='NONTERMINAL-TRACE-PREFIX',
                         sweep_ticks=total(rounds, 'work'))
        cells.append(archive_row('Units', arm, gid, copy, path, rounds, stats, ended, end))
    tsv(out / 'archive-cells.tsv', cells)
    return cells


def archive_row(study, arm, gid, copy, path, rounds, stats, ended, end=None):
    end = end or {}
    return dict(study=study, arm=arm, hash=gid, copy=copy, source=str(path), ended=ended,
                **numeric(rounds, stats), **reports(rounds, ended in ('cap', 'terminal', 'trace-prefix')),
                through_20k_queries=total([r for r in rounds if r['conflict'] <= 20000], 'queries'),
                terminal_conflicts=end.get('conflicts', '-'), terminal_units=end.get('sweep_units', '-'),
                terminal_eq=end.get('sweep_equivalences', '-'), terminal_sweep_s=end.get('sweep_seconds', '-'),
                terminal_trace_first_hit=end.get('first_hit', '-'),
                terminal_sweep_work=end.get('sweep_ticks', '-'))


def display(rows, group):
    good = [r for r in rows if r['ended'] in ('cap', 'terminal', 'trace-prefix')]
    work_samples = [r['sweep_work'] for r in good if isinstance(r['sweep_work'], int)]
    costs = sum(work_samples) if work_samples else None
    print(group, f'observed {len(good)}/{len(rows)}', f'sweep_work={costs if costs is not None else "-"}',
          'yield class:', {k: sum(r['yield_class'] == k for r in rows) for k in sorted({r['yield_class'] for r in rows})})
    for kind in ('p0', 'p2'):
        decision, units, eq, work, suffix = [f'{kind}_{k}' for k in ('decision', 'late_units', 'late_eq', 'late_work', 'late_rounds')]
        checkpoints = [r for r in good if isinstance(r[units], int)]
        positive = [r for r in checkpoints if r[units] >= 1 or r[eq] >= 10]
        stopped = [r for r in checkpoints if r[decision] == 'stop']
        missed = [r for r in positive if r[decision] == 'stop']
        severe = [r for r in missed if r[units] >= 10 or r[eq] >= 100]
        any_hit = [r for r in stopped if r[units] or r[eq]]
        saved = sum(r[work] for r in stopped if isinstance(r[work], int))
        suffix_paid = [r for r in stopped if isinstance(r[work], int) and r[work] > 0]
        saved_display = f'{saved}/{costs}' if costs is not None else '-'
        print(f'  {kind} checkpoints={len(checkpoints)} positives={len(positive)} stopped={len(stopped)} '
              f'stopped-with-priced-suffix={len(suffix_paid)} missed={len(missed)} any={len(any_hit)} '
              f'severe={len(severe)} saved={saved_display}', 'decisions:',
              {k: sum(r[decision] == k for r in rows) for k in sorted({r[decision] for r in rows})})
        if costs is None:
            print('    stopped-with-suffix (cost unavailable):', sum(r[suffix] > 0 for r in stopped))
        print('    misses:', [(r['hash'][:8], r.get('seed', r.get('copy')), r[units], r[eq]) for r in missed])
    for key in ('wall_s', 'solver_cpu_s', 'solver_reported_s', 'sweep_s'):
        samples = [r[key] for r in rows if isinstance(r.get(key), (int, float))]
        if samples:
            print(f'  {key} ({len(samples)}): {sum(samples):.6f}')


def main(root, parity, units, out, replication=None):
    out.mkdir(parents=True, exist_ok=True)
    old = archive(parity, units, out)
    for key in dict.fromkeys((r['study'], r['arm'], r['hash']) for r in old):
        display([r for r in old if (r['study'], r['arm'], r['hash']) == key], (*key[:2], key[2][:8]))
    new = fresh(root, out, 'fresh', 37)
    display([r for r in new if r['group'] == 'panel'], 'fresh-panel')
    for gid in LEADS:
        display([r for r in new if r['hash'] == gid], ('fresh-lead', gid[:8]))
    if replication is not None:
        extra = fresh(replication, out, 'replication', 8)
        for gid in MISSES:
            display([r for r in new + extra if r['hash'] == gid], ('miss-renamings', gid[:8]))


if __name__ == '__main__':
    main(*(Path(arg) for arg in sys.argv[1:]))
