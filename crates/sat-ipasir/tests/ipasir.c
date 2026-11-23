#include "ipasir.h"
#include <assert.h>
int main(void) {
    void *s = ipasir_init();
    assert(s && ipasir_signature());
    ipasir_add(s, 1); ipasir_add(s, 0);
    ipasir_assume(s, -1);
    assert(ipasir_solve(s) == 20);
    assert(ipasir_failed(s, -1));
    assert(ipasir_solve(s) == 10);
    assert(ipasir_val(s, 1) == 1);
    ipasir_release(s);
    return 0;
}
