/* Frozen 7-E shared-library fixture source. Compiled for Linux (variant 1)
 * and native/POSIX (variant 2) with distinct initial TLS and magic values so a
 * witness cannot mix the two personalities. */
#ifndef PRIMA_DYN_VARIANT
#define PRIMA_DYN_VARIANT 1
#endif
#if PRIMA_DYN_VARIANT == 1
#define DYN_INIT_TLS 3
#define DYN_MAGIC 0x5a17u
#else
#define DYN_INIT_TLS 5
#define DYN_MAGIC 0x4e17u
#endif

__thread int tls_acc = DYN_INIT_TLS;
const char dyn_tag[] = "DYN";

int dyn_add(int a, int b) {
    tls_acc += a;
    return b + tls_acc;
}

int dyn_magic(void) { return (int)DYN_MAGIC; }
