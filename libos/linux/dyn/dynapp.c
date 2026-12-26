/* Frozen 7-E dynamic executable fixture. The entry follows the bounded
 * contract: loader calls `int entry(int argc, char **argv)` as a normal C
 * function after eager relocation/TLS setup. No libc or OS syscall is used. */
#ifndef PRIMA_DYN_VARIANT
#define PRIMA_DYN_VARIANT 1
#endif
#if PRIMA_DYN_VARIANT == 1
#define DYN_EXPECT_MAGIC 0x5a17
#else
#define DYN_EXPECT_MAGIC 0x4e17
#endif

extern int dyn_add(int a, int b);
extern int dyn_magic(void);
extern const char dyn_tag[];

int entry(int argc, char **argv) {
    int first = dyn_add(argc, 0x40);
#if PRIMA_DYN_VARIANT == 3
    /* Only the embedded recovery fixture receives a trusted adapter hook. */
    if (first != 70 || ((int (*)(void))argv[1])() != 0) return -1;
#endif
    int second = dyn_add(1, 0);
    int tag_ok = dyn_tag[0] == 'D' && dyn_tag[1] == 'Y'
                 && dyn_tag[2] == 'N' && dyn_tag[3] == 0;
    int magic_ok = dyn_magic() == DYN_EXPECT_MAGIC;
    (void)argv;
    return first + second + (tag_ok ? 0 : 100) + (magic_ok ? 0 : 200);
}
