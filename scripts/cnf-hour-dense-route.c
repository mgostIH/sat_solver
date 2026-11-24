/* Optional proof router built against pinned dense-solver 0.0.4, not part of Cargo. */
#ifdef __linux__
#define _GNU_SOURCE
#else
#define _POSIX_C_SOURCE 200809L
#endif
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#ifdef __linux__
#include <sys/mman.h>
#endif
#include <sys/stat.h>
#include <unistd.h>

#include "dense_solver/reason.h"

#define INPUT_CAP (8 * 1024 * 1024)
#define HINT_CAP (8 * 1024 * 1024)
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
    XOR_SAT = 8,
    XOR_UNSAT = 9,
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

/* Necessary signature for small, pure, parity-table CNFs. The actual
 * detector must cover every clause; neither result is accepted as proof. */
static enum route pure_xor(const ds_cnf *cnf)
{
    if (cnf->variable_count > 20000u || cnf->clause_count > 50000u || !cnf->clause_count)
        return MISS;
    uint32_t count[7] = {0}, positives[7] = {0};
    for (uint32_t i = 0; i < cnf->clause_count; ++i) {
        uint32_t start = cnf->offsets[i], stop = cnf->offsets[i + 1];
        uint32_t k = stop - start;
        if (k == 0 || k > 6)
            return MISS;
        ++count[k];
        if (k > 1) {
            for (uint32_t j = start; j < stop; ++j)
                positives[k] += cnf->literals[j] > 0;
        }
    }
    for (uint32_t k = 2; k <= 6; ++k) {
        if (count[k] % (1u << (k - 1)) || positives[k] * 2u != k * count[k])
            return MISS;
    }
    ds_xor_report report = {0};
    ds_verdict verdict = DS_VERDICT_UNKNOWN;
    if (ds_reason_xor(cnf, &verdict, NULL, &report) != DS_OK || !report.full_coverage)
        return MISS;
    return verdict == DS_VERDICT_SAT ? XOR_SAT : verdict == DS_VERDICT_UNSAT ? XOR_UNSAT : MISS;
}

static enum route detect(const char *path, bool portfolio, ds_count_certificate *certificate)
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
    if (portfolio) {
        enum route route = pure_xor(&cnf);
        if (route != MISS) {
            ds_cnf_destroy(&cnf);
            return route;
        }
    }

    ds_verdict verdict = DS_VERDICT_UNKNOWN;
    status = certificate ? ds_reason_count_certified(&cnf, &verdict, NULL, certificate)
                         : ds_reason_count(&cnf, &verdict, NULL);
    enum route route = DETECTOR_ERROR;
    if (status == DS_OK) {
        if (verdict == DS_VERDICT_UNSAT) {
            route = COUNT;
        } else {
            if (certificate)
                ds_count_certificate_destroy(certificate);
            status = ds_reason_hall(&cnf, PROBE_BUDGET, &verdict, NULL, certificate);
            if (status == DS_OK)
                route = verdict == DS_VERDICT_UNSAT ? HALL : MISS;
        }
    }
    ds_cnf_destroy(&cnf);
    return route;
}

/* The external checker's wire format: original clause IDs are 1-based.
 * These are untrusted hints, never a solver status or a DRAT proof. */
static void print_hint(FILE *out, const ds_count_certificate *certificate)
{
    for (uint32_t i = 0; i < certificate->clause_count; ++i)
        fprintf(out, "c certificate clause %" PRIu32 "\n", certificate->clauses[i] + UINT32_C(1));
    for (uint32_t i = 0; i < certificate->group_count; ++i) {
        fputs("c certificate group", out);
        for (uint32_t j = certificate->group_offsets[i]; j < certificate->group_offsets[i + 1]; ++j)
            fprintf(out, " %" PRId32, certificate->group_literals[j]);
        fputs(" 0\n", out);
    }
    if (certificate->refuted_count) {
        fputs("c certificate refuted", out);
        for (uint32_t i = 0; i < certificate->refuted_count; ++i)
            fprintf(out, " %" PRId32, certificate->refuted[i]);
        fputs(" 0\n", out);
    }
}

static bool usable_hint(enum route route, const ds_count_certificate *certificate)
{
    if ((route != COUNT && route != HALL) || certificate->clause_count <= certificate->group_count)
        return false;
    /* Upper bound using signed 32-bit decimal widths and line prefixes. */
    uint64_t literals = certificate->refuted_count;
    if (certificate->group_count)
        literals += certificate->group_offsets[certificate->group_count];
    return UINT64_C(38) * certificate->clause_count + UINT64_C(24) * certificate->group_count
           + UINT64_C(12) * literals + UINT64_C(26) <= HINT_CAP;
}

static int hint(const char *path)
{
    ds_count_certificate certificate = {0};
    enum route route = detect(path, false, &certificate);
    if (usable_hint(route, &certificate))
        print_hint(stdout, &certificate);
    else
        puts("s UNKNOWN");
    ds_count_certificate_destroy(&certificate);
    return fflush(stdout) == EOF || ferror(stdout);
}

static FILE *open_hint_stream(void)
{
#ifdef __linux__
    /* glibc tmpfile can ignore TMPDIR. A memfd is anonymous from creation. */
    int fd = memfd_create("cnf-hint", MFD_CLOEXEC);
    if (fd < 0)
        return NULL;
    FILE *out = fdopen(fd, "w+b");
    if (!out)
        close(fd);
    return out;
#else
    return tmpfile();
#endif
}

static bool stage_hint(const ds_count_certificate *certificate)
{
    FILE *stream = open_hint_stream();
    if (!stream)
        return false;
    print_hint(stream, certificate);
    if (fflush(stream) == EOF || ferror(stream) || fseek(stream, 0, SEEK_SET) != 0) {
        fclose(stream);
        return false;
    }
    int fd = fileno(stream);
    if (fd == STDIN_FILENO) {
        /* A caller can start us with stdin closed. Do not close the staged
         * stream's destination as part of closing the C FILE. */
        fd = fcntl(fd, F_DUPFD_CLOEXEC, STDERR_FILENO + 1);
        fclose(stream);
        if (fd < 0)
            return false;
        bool ok = dup2(fd, STDIN_FILENO) >= 0;
        close(fd);
        return ok;
    }
    bool ok = dup2(fd, STDIN_FILENO) >= 0;
    fclose(stream);
    return ok;
}

int main(int argc, char **argv)
{
    if (argc == 3 && strcmp(argv[1], "--hint") == 0)
        return hint(argv[2]);
    if (argc == 3 && strcmp(argv[1], "--scan") == 0) {
        printf("c router_dispatch %d\n", detect(argv[2], false, NULL));
        return fflush(stdout) == EOF;
    }
    if (argc == 4 && strcmp(argv[1], "--portfolio") == 0 && strcmp(argv[2], "--scan") == 0) {
        ds_count_certificate certificate = {0};
        enum route route = detect(argv[3], true, &certificate);
        ds_count_certificate_destroy(&certificate);
        printf("c router_dispatch %d\n", route);
        return fflush(stdout) == EOF;
    }
    bool bridge = argc == 7 && strcmp(argv[1], "--bridge") == 0;
    bool portfolio = argc == 10 && strcmp(argv[1], "--portfolio") == 0;
    if (argc != 6 && !bridge && !portfolio) {
        fprintf(stderr, "usage: %s ABS_UV ABS_BACKEND ABS_HOST ABS_INPUT ABS_PROOF\n"
                        "       %s --scan INPUT\n"
                        "       %s --hint INPUT\n"
                        "       %s --bridge ABS_UV ABS_CONVERTER ABS_HOST ABS_INPUT ABS_PROOF\n"
                        "       %s --portfolio ABS_UV ABS_CONVERTER ABS_XOR_DRIVER ABS_PROBE\n"
                        "                    ABS_PGPBS_SRC ABS_HOST ABS_INPUT ABS_PROOF\n"
                        "       %s --portfolio --scan INPUT\n",
                argv[0], argv[0], argv[0], argv[0], argv[0], argv[0]);
        return 2;
    }
    char **paths = argv + 1 + (bridge || portfolio);
    for (char **arg = paths; *arg; ++arg) {
        if ((*arg)[0] != '/') {
            fputs("router requires absolute paths\n", stderr);
            return 2;
        }
    }
    char *uv = paths[0], *backend = paths[1];
    char *host = argv[argc - 3], *input = argv[argc - 2], *proof = argv[argc - 1];
    struct stat existing;
    if (lstat(proof, &existing) == 0) {
        fputs("router requires a fresh proof destination\n", stderr);
        return 2;
    }
    if (errno != ENOENT) {
        perror(proof);
        return 2;
    }
    ds_count_certificate certificate = {0};
    enum route route = detect(input, portfolio, (bridge || portfolio) ? &certificate : NULL);
    printf("c router_dispatch %d\n", route);
    fflush(stdout);
    if (route == XOR_SAT || route == XOR_UNSAT) {
        ds_count_certificate_destroy(&certificate);
        char *args[] = {uv, "run", "--no-project", paths[2], paths[3], paths[4], host, input, proof,
                        route == XOR_SAT ? "SAT" : "UNSAT", NULL};
        if (access(paths[2], R_OK) == 0)
            execv(uv, args);
        fputs("c xor_route_accepted 0\n", stdout);
        fflush(stdout);
    } else if (bridge || portfolio) {
        bool ready = usable_hint(route, &certificate)
                     && (!portfolio || access(backend, R_OK) == 0)
                     && stage_hint(&certificate);
        ds_count_certificate_destroy(&certificate);
        if (ready) {
            char *args[] = {uv, "run", "--no-project", backend, "--hint", "-", "--host", host, input, proof, NULL};
            execv(uv, args);
            if (!portfolio) {
                perror(uv);
                return 2;
            }
            fputs("c hint-hit 0\n", stdout);
            fflush(stdout);
        }
    } else if (route == COUNT || route == HALL) {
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
