"""Small VeriPB 3.0 text writer for original-CNF counting certificates."""

from cnf_evidence import Miss, PROOF_BYTES, PROOF_STEPS


def pb_lit(x):
    return ('~' if x < 0 else '') + 'x' + str(abs(x))


class CuttingProof:
    def __init__(self, stream, count):
        self.stream = stream
        self.bytes = self.lines = 0
        self.line('pseudo-Boolean proof version 3.0')
        self.line(f'f {count};')

    def line(self, text):
        record = (text + '\n').encode('ascii')
        self.bytes += len(record)
        self.lines += 1
        if self.bytes > PROOF_BYTES or self.lines > PROOF_STEPS:
            raise Miss('pb-proof-cap')
        self.stream.write(record)

    def upper(self, atoms, i, pair):
        if len(atoms) == 1:
            label = f'@u{i}'
            self.line(f'{label} rup 1 {pb_lit(-atoms[0])} >= 0;')
            return label
        label = pair(atoms[0], atoms[1])
        for k, new in enumerate(atoms[2:], 2):
            # (k-1)*AMO(k) + k explicit/certified pair exclusions, divided by k.
            pairs = ''.join(' ' + pair(x, new) + ' +' for x in atoms[:k])
            tag = f'@a{i}_{k}'
            self.line(f'{tag} pol {label} {k - 1} *{pairs} {k} d;')
            label = tag
        return label

    def finish(self, bad):
        self.line('output NONE;')
        self.line(f'conclusion UNSAT : {bad};')
        self.line('end pseudo-Boolean proof;')
        return self.lines, self.bytes
