#ifndef IPASIR_H_INCLUDED
#define IPASIR_H_INCLUDED
#ifdef __cplusplus
extern "C" {
#endif
/* A handle must be used by only one thread at a time. It may be moved between
 * threads when no call is in progress; callbacks execute on the solving thread.
 * Do not call any IPASIR function on the same handle from a callback.
 * Callback state and function pointers must remain valid until replaced,
 * unregistered, or the handle is released. The learned-clause pointer is
 * zero-terminated and valid only for the duration of the learn callback.
 *
 * A nonzero terminate result is latched for the rest of that solve call, which
 * then returns 0 without a model, with one exception: if the formula is
 * proved unsatisfiable without assumptions while the interrupted pass cleans
 * up, the call returns 20, since that answer is final for every later call.
 *
 * Null handles and invalid literals are ignored. Solving with an unfinished
 * clause returns 0, consumes assumptions, and leaves that clause open; finish
 * it before solving again. A panic aborts the process rather than crossing the
 * C boundary. Stale or fabricated handles, double release, concurrent access,
 * and callback reentrancy are invalid and have undefined behavior. */
const char *ipasir_signature(void);
void *ipasir_init(void);
void ipasir_release(void *solver);
void ipasir_add(void *solver, int lit);
void ipasir_assume(void *solver, int lit);
int ipasir_solve(void *solver);
int ipasir_val(void *solver, int lit);
int ipasir_failed(void *solver, int lit);
void ipasir_set_terminate(void *solver, void *state, int (*terminate)(void *));
void ipasir_set_learn(void *solver, void *state, int max_length, void (*learn)(void *, int *));
#ifdef __cplusplus
}
#endif
#endif
