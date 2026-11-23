/* Build: cc -O3 -c scripts/ipasir-reference.c -o /tmp/ipasir-reference.o
   c++ /tmp/ipasir-reference.o tools/src/cadical/build/libcadical.a -lpthread -o /tmp/cadical-replay */
#include "../crates/sat-ipasir/ipasir.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    FILE *input = fopen(argv[1], "r");
    if (!input) return 1;
    void *solver = ipasir_init();
    char *line = NULL;
    size_t cap = 0;
    int query = 0;
    while (getline(&line, &cap, input) >= 0) {
        if (line[0] == 'c' || line[0] == 'p' || line[0] == '\n') continue;
        int assume = line[0] == 'a';
        char *p = line + assume;
        for (;;) {
            char *end;
            long lit = strtol(p, &end, 10);
            if (end == p) return 1;
            p = end;
            if (!lit) break;
            if (assume) ipasir_assume(solver, (int)lit);
            else ipasir_add(solver, (int)lit);
        }
        if (assume) {
            struct timespec start, end;
            clock_gettime(CLOCK_MONOTONIC, &start);
            int status = ipasir_solve(solver);
            clock_gettime(CLOCK_MONOTONIC, &end);
            double seconds = (end.tv_sec - start.tv_sec) + (end.tv_nsec - start.tv_nsec) * 1e-9;
            printf("%d %d %.9f\n", ++query, status, seconds);
        } else ipasir_add(solver, 0);
    }
    free(line);
    fclose(input);
    ipasir_release(solver);
    return 0;
}
