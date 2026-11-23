/* Shared mode: set IPASIR_BACKEND to the backend library and IPASIR_TRACE to a
 * file prefix. Static mode: link with --wrap for each IPASIR symbol.
 * Each solver gets PREFIX.PID.ID.icnf and a corresponding .timing file.
 * Callbacks are forwarded; their effects are not represented in ICNF. */
#define _POSIX_C_SOURCE 200809L
#include "../crates/sat-ipasir/ipasir.h"
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>
#include <stdatomic.h>

#ifdef TRACE_SHARED
#include <dlfcn.h>
#define __wrap_ipasir_signature ipasir_signature
#define __wrap_ipasir_init ipasir_init
#define __wrap_ipasir_release ipasir_release
#define __wrap_ipasir_add ipasir_add
#define __wrap_ipasir_assume ipasir_assume
#define __wrap_ipasir_solve ipasir_solve
#define __wrap_ipasir_val ipasir_val
#define __wrap_ipasir_failed ipasir_failed
#define __wrap_ipasir_set_terminate ipasir_set_terminate
#define __wrap_ipasir_set_learn ipasir_set_learn
static const char *(*__real_ipasir_signature)(void);
static void *(*__real_ipasir_init)(void);
static void (*__real_ipasir_release)(void *);
static void (*__real_ipasir_add)(void *, int);
static void (*__real_ipasir_assume)(void *, int);
static int (*__real_ipasir_solve)(void *);
static int (*__real_ipasir_val)(void *, int);
static int (*__real_ipasir_failed)(void *, int);
static void (*__real_ipasir_set_terminate)(void *, void *, int (*)(void *));
static void (*__real_ipasir_set_learn)(void *, void *, int, void (*)(void *, int *));
static void __attribute__((constructor)) load_backend(void) {
    const char *path = getenv("IPASIR_BACKEND");
    if (!path || !*path) {
        fputs("IPASIR_BACKEND must name a shared IPASIR library\n", stderr);
        abort();
    }
    void *backend = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (!backend) { fprintf(stderr, "ipasir trace: %s\n", dlerror()); abort(); }
#define LOAD(name) do { \
    *(void **)(&__real_ipasir_##name) = dlsym(backend, "ipasir_" #name); \
    if (!__real_ipasir_##name) { fprintf(stderr, "ipasir trace: %s\n", dlerror()); abort(); } \
} while (0)
    LOAD(signature); LOAD(init); LOAD(release); LOAD(add); LOAD(assume);
    LOAD(solve); LOAD(val); LOAD(failed); LOAD(set_terminate); LOAD(set_learn);
#undef LOAD
}
#else
extern const char *__real_ipasir_signature(void);
extern void *__real_ipasir_init(void);
extern void __real_ipasir_release(void *);
extern void __real_ipasir_add(void *, int);
extern void __real_ipasir_assume(void *, int);
extern int __real_ipasir_solve(void *);
extern int __real_ipasir_val(void *, int);
extern int __real_ipasir_failed(void *, int);
extern void __real_ipasir_set_terminate(void *, void *, int (*)(void *));
extern void __real_ipasir_set_learn(void *, void *, int, void (*)(void *, int *));
#endif

typedef struct {
    void *backend;
    FILE *trace, *timing;
    int *assumptions;
    size_t count, capacity, query;
} Trace;
static atomic_uint next_id;
static void fail(void) { perror("ipasir trace"); abort(); }
const char *__wrap_ipasir_signature(void) { return __real_ipasir_signature(); }
void *__wrap_ipasir_init(void) {
    const char *prefix = getenv("IPASIR_TRACE");
    if (!prefix || !*prefix) { fputs("IPASIR_TRACE must name a file prefix\n", stderr); abort(); }
    Trace *s = calloc(1, sizeof(*s));
    if (!s) fail();
    unsigned id = atomic_fetch_add(&next_id, 1);
    char *path;
    int n = snprintf(NULL, 0, "%s.%ld.%u.icnf", prefix, (long)getpid(), id);
    if (n < 0 || !(path = malloc((size_t)n + 8))) fail();
    snprintf(path, (size_t)n + 1, "%s.%ld.%u.icnf", prefix, (long)getpid(), id);
    s->trace = fopen(path, "w");
    snprintf(path, (size_t)n + 8, "%s.%ld.%u.timing", prefix, (long)getpid(), id);
    s->timing = fopen(path, "w");
    free(path);
    if (!s->trace || !s->timing) fail();
    if (fprintf(s->trace, "p inccnf\n") < 0) fail();
    s->backend = __real_ipasir_init();
    return s;
}
void __wrap_ipasir_release(void *handle) {
    Trace *s = handle;
    __real_ipasir_release(s->backend);
    if (fclose(s->trace) || fclose(s->timing)) fail();
    free(s->assumptions);
    free(s);
}
void __wrap_ipasir_add(void *handle, int lit) {
    Trace *s = handle;
    if (fprintf(s->trace, "%d%c", lit, lit ? ' ' : '\n') < 0) fail();
    __real_ipasir_add(s->backend, lit);
}
void __wrap_ipasir_assume(void *handle, int lit) {
    Trace *s = handle;
    if (fprintf(s->trace, "\nc ipasir_assume %d\n", lit) < 0) fail();
    if (s->count == s->capacity) {
        size_t cap = s->capacity ? s->capacity * 2 : 16;
        int *p = realloc(s->assumptions, cap * sizeof(*p));
        if (!p) fail();
        s->assumptions = p;
        s->capacity = cap;
    }
    s->assumptions[s->count++] = lit;
    __real_ipasir_assume(s->backend, lit);
}
int __wrap_ipasir_solve(void *handle) {
    Trace *s = handle;
    if (fprintf(s->trace, "a ") < 0) fail();
    for (size_t i = 0; i < s->count; i++)
        if (fprintf(s->trace, "%d ", s->assumptions[i]) < 0) fail();
    if (fprintf(s->trace, "0\n") < 0 || fflush(s->trace)) fail();
    s->count = 0;
    struct timespec start, end;
    if (clock_gettime(CLOCK_MONOTONIC, &start)) fail();
    int result = __real_ipasir_solve(s->backend);
    if (clock_gettime(CLOCK_MONOTONIC, &end)) fail();
    double seconds = (end.tv_sec - start.tv_sec) + (end.tv_nsec - start.tv_nsec) * 1e-9;
    if (fprintf(s->timing, "%zu %d %.9f\n", ++s->query, result, seconds) < 0 || fflush(s->timing)) fail();
    return result;
}
int __wrap_ipasir_val(void *handle, int lit) {
    Trace *s = handle;
    int result = __real_ipasir_val(s->backend, lit);
    if (fprintf(s->trace, "\nc ipasir_val %d %d\n", lit, result) < 0) fail();
    return result;
}
int __wrap_ipasir_failed(void *handle, int lit) {
    Trace *s = handle;
    int result = __real_ipasir_failed(s->backend, lit);
    if (fprintf(s->trace, "\nc ipasir_failed %d %d\n", lit, result) < 0) fail();
    return result;
}
void __wrap_ipasir_set_terminate(void *handle, void *state, int (*cb)(void *)) {
    Trace *s = handle;
    if (fprintf(s->trace, "\nc ipasir_set_terminate %d\n", cb != NULL) < 0) fail();
    __real_ipasir_set_terminate(s->backend, state, cb);
}
void __wrap_ipasir_set_learn(void *handle, void *state, int max, void (*cb)(void *, int *)) {
    Trace *s = handle;
    if (fprintf(s->trace, "\nc ipasir_set_learn %d %d\n", max, cb != NULL) < 0) fail();
    __real_ipasir_set_learn(s->backend, state, max, cb);
}
