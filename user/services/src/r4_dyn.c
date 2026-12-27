/* Single-threaded R4 fixture. Each BETA instance owns private writable
 * segments. The new task starts with FS=0 and only this adapter changes it. */
#include "prima_abi.h"

extern long prima_native(long, long, long, long, long, long, long);
extern int dynamic_recovery(int (*probe)(void));
extern void r4_requests(unsigned long send, unsigned long peer);

static unsigned long fs_base, send_cap, manager;
static unsigned calls;

int arch_prctl(int code, unsigned long value) {
    if (code == PRIMA_ARCH_GET_FS && value) {
        *(unsigned long *)value = fs_base;
        return 0;
    }
    if (code != PRIMA_ARCH_SET_FS ||
        prima_native(PRIMA_SYS_TASK_SET_FS_BASE, value, 0, 0, 0, 0, 0))
        return -1;
    fs_base = value;
    return 0;
}

static int requests(void) {
    if (++calls != 1) return -1;
    r4_requests(send_cap, manager);
    return 0;
}

int r4_dynamic(unsigned long send, unsigned long peer) {
    send_cap = send;
    manager = peer;
    return dynamic_recovery(requests) || calls != 1 || fs_base != 0;
}
