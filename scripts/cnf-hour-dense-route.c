/* Optional proof router built against pinned dense-solver 0.0.4, not part of Cargo. */
#define _POSIX_C_SOURCE 200809L
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include "dense_solver/reason.h"

#define INPUT_CAP (8 * 1024 * 1024)
#define VARIABLE_CAP 100000u
#define CLAUSE_CAP 250000u
#define PROBE_BUDGET UINT64_C(50000)

enum route {
    MISS = 0,
    COUNT = 1,
    HALL = 2,
    SIZE_SKIP = 3,
    INPUT_SKIP = 4,
    PARSE_MISS = 5,
    DETECTOR_ERROR = 6,
    DIMENSION_SKIP = 7,
};

/* This optional detector accepts a conventional one-line DIMACS header.
 * Hand other inputs to the host without relying on dense's allocations. */
static int bounded_integer(const char **text, unsigned cap)
{
    const char *cursor = *text;
    if (!isspace((unsigned char)*cursor))
        return 0;
    while (isspace((unsigned char)*cursor))
        ++cursor;
    if (!isdigit((unsigned char)*cursor))
        return 0;
    unsigned value = 0;
    do {
        unsigned digit = (unsigned)(*cursor++ - '0');
        if (value > (cap - digit) / 10u)
            return 0;
        value = 10u * value + digit;
    } while (isdigit((unsigned char)*cursor));
    *text = cursor;
    return 1;
}

static int allowed_header(FILE *file)
{
    int ch;
    for (;;) {
        do {
            ch = getc(file);
        } while (ch != EOF && isspace(ch));
        if (ch != 'c')
            break;
        while ((ch = getc(file)) != EOF && ch != '\n')
            ;
    }
    char line[128];
    if (ch != 'p' || !fgets(line, sizeof line, file) || strncmp(line, " cnf", 4) != 0)
        return 0;
    const char *end = line + 4;
    if (!bounded_integer(&end, VARIABLE_CAP) || !bounded_integer(&end, CLAUSE_CAP))
        return 0;
    while (isspace((unsigned char)*end))
        ++end;
    return *end == '\0' && strchr(line, '\n') != NULL && fseek(file, 0, SEEK_SET) == 0;
}

static enum route detect(const char *path)
{
    int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd == -1)
        return INPUT_SKIP;

    struct stat input;
    if (fstat(fd, &input) == -1 || !S_ISREG(input.st_mode)) {
        close(fd);
        return INPUT_SKIP;
    }
    if (input.st_size > INPUT_CAP) {
        close(fd);
        return SIZE_SKIP;
    }

    FILE *file = fdopen(fd, "r");
    if (file == NULL) {
        close(fd);
        return INPUT_SKIP;
    }
    if (!allowed_header(file)) {
        fclose(file);
        return DIMENSION_SKIP;
    }
    ds_cnf cnf = {0};
    ds_status status = ds_cnf_parse_dimacs(&cnf, file);
    if (fclose(file) == EOF || status != DS_OK) {
        ds_cnf_destroy(&cnf);
        return PARSE_MISS;
    }
    if (cnf.variable_count > VARIABLE_CAP || cnf.clause_count > CLAUSE_CAP) {
        ds_cnf_destroy(&cnf);
        return DIMENSION_SKIP;
    }

    ds_verdict verdict = DS_VERDICT_UNKNOWN;
    status = ds_reason_count(&cnf, &verdict, NULL);
    enum route route = DETECTOR_ERROR;
    if (status == DS_OK) {
        if (verdict == DS_VERDICT_UNSAT) {
            route = COUNT;
        } else {
            status = ds_reason_hall(&cnf, PROBE_BUDGET, &verdict, NULL, NULL);
            if (status == DS_OK)
                route = verdict == DS_VERDICT_UNSAT ? HALL : MISS;
        }
    }
    ds_cnf_destroy(&cnf);
    return route;
}

int main(int argc, char **argv)
{
    if (argc == 3 && strcmp(argv[1], "--scan") == 0) {
        printf("c router_dispatch %d\n", detect(argv[2]));
        return fflush(stdout) == EOF;
    }
    if (argc != 6) {
        fprintf(stderr, "usage: %s ABS_UV ABS_BACKEND ABS_HOST ABS_INPUT ABS_PROOF\n"
                        "       %s --scan INPUT\n", argv[0], argv[0]);
        return 2;
    }
    char *uv = argv[1], *backend = argv[2], *host = argv[3];
    char *input = argv[4], *proof = argv[5];
    if (uv[0] != '/' || backend[0] != '/' || host[0] != '/' || input[0] != '/' || proof[0] != '/') {
        fputs("router requires absolute uv, backend, host, input and proof paths\n", stderr);
        return 2;
    }
    struct stat existing;
    if (lstat(proof, &existing) == 0) {
        fputs("router requires a fresh proof destination\n", stderr);
        return 2;
    }
    if (errno != ENOENT) {
        perror(proof);
        return 2;
    }
    enum route route = detect(input);
    printf("c router_dispatch %d\n", route);
    fflush(stdout);
    if (route == COUNT || route == HALL) {
        char *args[] = {uv, "run", "--no-project", backend, "--modular", "--host", host, input, proof, NULL};
        execv(uv, args);
        perror(uv);
        return 2;
    }
    char *args[] = {host, input, proof, NULL};
    execv(host, args);
    perror(host);
    return 2;
}
