/* Build: cc -O3 -c scripts/ipasir-reference.c -o /tmp/ipasir-reference.o
   c++ /tmp/ipasir-reference.o tools/src/cadical/build/libcadical.a -lpthread -o /tmp/cadical-replay */
#include "../crates/sat-ipasir/ipasir.h"
#include <ctype.h>
#include <errno.h>
#include <limits.h>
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
    int query = 0, header = 0, assume = 0, clause_pending = 0;
    size_t clauses = 0, assumptions = 0;
    double add_seconds = 0, solve_seconds = 0;
    ssize_t length;
    while ((length = getline(&line, &cap, input)) >= 0) {
        if (memchr(line, '\0', (size_t)length)) return 1;
        for (ssize_t i = 0; i < length; i++) {
            unsigned char ch = (unsigned char)line[i];
            if (ch < 32 && ch != '\t' && ch != '\r' && ch != '\n') return 1;
        }
        char *p = line;
        while (*p && strchr(" \t\r\n", *p)) p++;
        if (!*p || *p == 'c') continue;
        if (!header) {
            char *end = p + strlen(p);
            while (end > p && strchr(" \t\r\n", end[-1])) *--end = '\0';
            if (strcmp(p, "p inccnf")) return 1;
            header = 1;
            continue;
        }
        char *save = NULL;
        for (char *token = strtok_r(p, " \t\r\n", &save); token;
             token = strtok_r(NULL, " \t\r\n", &save)) {
            if (!strcmp(token, "a")) {
                if (assume || clause_pending) return 1;
                assume = 1;
                continue;
            }
            char *end;
            errno = 0;
            long lit = strtol(token, &end, 10);
            if (errno || *end || end == token || lit <= INT_MIN || lit > INT_MAX) return 1;
            if (assume && !lit) {
                struct timespec start, end_time;
                clock_gettime(CLOCK_MONOTONIC, &start);
                int status = ipasir_solve(solver);
                clock_gettime(CLOCK_MONOTONIC, &end_time);
                double seconds = (end_time.tv_sec - start.tv_sec) + (end_time.tv_nsec - start.tv_nsec) * 1e-9;
                solve_seconds += seconds;
                printf("%d %d %.9f\n", ++query, status, seconds);
                assume = 0;
            } else if (assume) {
                assumptions++;
                ipasir_assume(solver, (int)lit);
            } else {
                struct timespec start, end_time;
                clock_gettime(CLOCK_MONOTONIC, &start);
                ipasir_add(solver, (int)lit);
                clock_gettime(CLOCK_MONOTONIC, &end_time);
                add_seconds += (end_time.tv_sec - start.tv_sec) + (end_time.tv_nsec - start.tv_nsec) * 1e-9;
                clauses += lit == 0;
                clause_pending = lit != 0;
            }
        }
    }
    if (!header || assume || clause_pending) return 1;
    fprintf(stderr, "clauses=%zu assumptions=%zu add_seconds=%.9f solve_seconds=%.9f\n",
            clauses, assumptions, add_seconds, solve_seconds);
    free(line);
    fclose(input);
    ipasir_release(solver);
    return 0;
}
