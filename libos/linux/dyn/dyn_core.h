/* Bounded ELF64 dynamic-linking core shared by the Linux guest interpreter
 * and the native/POSIX C probe. It contains no OS-specific calls: callers
 * provide fixed mapping, protection, TLS-base and artifact hooks.
 *
 * The frozen contract is deliberately smaller than general Linux/glibc
 * dynamic linking: x86_64 ET_DYN main executables and shared objects,
 * DT_NEEDED dependencies drawn from a bounded whitelist, RELA relocations
 * (RELATIVE/GLOB_DAT/JUMP_SLOT/64/TPOFF64/TPOFF32), synchronous eager binding
 * and initial-exec TLS (variant II). There is no lazy binding, symbol
 * interposition priority beyond executable-then-dependencies order, IFUNC,
 * versioned symbols or dlopen.
 */
#ifndef PRIMA_DYN_CORE_H
#define PRIMA_DYN_CORE_H

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long long u64;
typedef long long i64;

#define DYN_MAX_FILES 4u
#define DYN_MAX_LOAD 4u
#define DYN_PAGE 4096ull

#define DYN_OK 0
#define DYN_ERR_ELF 1
#define DYN_ERR_INTERP 2
#define DYN_ERR_DEP 3
#define DYN_ERR_SYMBOL 4
#define DYN_ERR_RELOC 5
#define DYN_ERR_MAP 6
#define DYN_ERR_TLS 7
#define DYN_ERR_RANGE 8
#define DYN_ERR_INIT 9

#define DYN_PROT_READ 1
#define DYN_PROT_WRITE 2
#define DYN_PROT_EXEC 4

/* Interpreter path frozen for every 7-E fixture artifact. */
extern const char dyn_expected_interp[];

struct dyn_platform {
    /* Map `len` RW pages at exact `va`; must fail without replacing a live
     * mapping. Return 0 on success, negative platform errno otherwise. */
    int (*map)(void *ctx, u64 va, u64 len);
    /* Change protection of an already mapped range to `prot` (R/W/X bits). */
    int (*protect)(void *ctx, u64 va, u64 len, int prot);
    int (*get_tls)(void *ctx, u64 *base);
    int (*set_tls)(void *ctx, u64 base);
    void *ctx;
};

struct dyn_file {
    const char *name;
    const u8 *bytes;
    u64 len;
};

/* Load files[0] as the main dynamic executable at `main_base` using files[1..]
 * as the complete dependency whitelist, resolve and bind eagerly, initialize
 * TLS, call the main entry as `int entry(int argc, char **argv)`, restore the
 * caller's TLS base and write the return value to *result. Returns DYN_*; on
 * error no entry code is executed. Each call consumes its own fixed VA arena
 * starting at `main_base` (modules at main_base and main_base+16MiB, TLS at
 * main_base-16MiB), so a caller can isolate independent positive/negative runs. */
long dyn_run(const struct dyn_platform *platform,
             const struct dyn_file *files, unsigned file_count,
             u64 main_base, int argc, char **argv, int *result);

#endif
