// Measurement only, linked against Bitwuzla's pinned static CaDiCaL 3.1.0
// on x86-64 Linux with --wrap=_ZN7CaDiCaL6Solver5solveEv (see study note).
#include <cadical/cadical.hpp>
#include <cinttypes>
#include <cstdio>

extern "C" int real_solve(CaDiCaL::Solver *) asm("__real__ZN7CaDiCaL6Solver5solveEv");
extern "C" int counted_solve(CaDiCaL::Solver *) asm("__wrap__ZN7CaDiCaL6Solver5solveEv");

int counted_solve(CaDiCaL::Solver *solver) {
    const char *names[] = {"conflicts", "decisions", "propagations", "ticks"};
    int64_t before[4];
    for (unsigned i = 0; i < 4; ++i) {
        before[i] = solver->get_statistic_value(names[i]);
    }
    const int result = real_solve(solver);
    std::fprintf(stderr, "typed-sat %d", result);
    for (unsigned i = 0; i < 4; ++i) {
        std::fprintf(stderr, " %" PRId64, solver->get_statistic_value(names[i]) - before[i]);
    }
    std::fputc('\n', stderr);
    return result;
}
