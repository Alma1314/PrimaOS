/* 7-D acceptance probe: Store-side dead-session reclamation (dedicated image).
 *
 * Prints one `S9REVOKE|case=session_slots;status=...` line plus the final
 * `S9REVOKEDONE|fail=...`; xtask asserts both across two QEMU runs. */
#define _GNU_SOURCE
#include <stdio.h>

#ifdef PRIMA_REVOKE_PROBE
extern int prima_async_probe_revoke(void);
#endif

int main(void) {
    int status;
#ifdef PRIMA_REVOKE_PROBE
    status = prima_async_probe_revoke();
#else
    status = 1;
#endif
    printf("S9REVOKE|case=session_slots;status=%d\n", status);
    printf("S9REVOKEDONE|fail=%d\n", status != 0);
    return status != 0;
}
