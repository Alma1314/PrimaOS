/* Native/POSIX dynamic-linking probe. Compiled through the existing C probe
 * pipeline (static musl + Prima adapter), it maps dynamic fixture segments
 * through raw native memseg syscalls, applies the shared bounded ELF loader
 * and reports its witness through adapter stdout before exiting normally. */
#include "dyn_core.h"
#include "dyn_fixtures_native.h"

extern long write(int fd, const void *buf, unsigned long len);
extern int arch_prctl(int code, unsigned long addr);
extern long prima_native(long number, long a0, long a1, long a2, long a3,
                         long a4, long a5);

#define SYS_CAP_DROP 12
#define SYS_MEMSEG_CREATE 13
#define SYS_MEMSEG_UNMAP 15
#define SYS_MEMSEG_DESTROY 16
#define SYS_MEMSEG_MAP 14
#define SYS_MEMSEG_PROTECT 41
#define SYS_TASK_INFO 63

static long native_self_cap;

/* One main image, one DSO (at most eight PT_LOAD each), one TLS area.
 * Only one synchronous invocation owns mappings at a time. */
struct native_mapping { long cap, va, pages; };
static struct native_mapping mappings[2 * 8 + 1];
static unsigned mapped_count;

static int kernel_access(int prot) {
    long access = 0;
    if (prot & DYN_PROT_READ) access |= 2;
    if (prot & DYN_PROT_WRITE) access |= 4;
    if (prot & DYN_PROT_EXEC) access |= 8;
    return (int)access;
}

static int native_map(void *ctx, u64 va, u64 len) {
    (void)ctx;
    if (native_self_cap <= 0 || va % DYN_PAGE || len == 0 || len % DYN_PAGE)
        return -1;
    u64 pages = len / DYN_PAGE;
    if (pages > 149 || mapped_count >= sizeof(mappings) / sizeof(mappings[0]))
        return -1;
    /* Allowed R|W|X so later code protection can legally add X. */
    long cap = prima_native(SYS_MEMSEG_CREATE, (long)pages, 14, 0, 0, 0, 0);
    if (cap <= 0) return -1;
    long mapped = prima_native(SYS_MEMSEG_MAP, cap, native_self_cap, 0,
                               (long)va, (long)pages, 6);
    if (mapped != 0) {
        if (!prima_native(SYS_MEMSEG_DESTROY, cap, 0, 0, 0, 0, 0))
            (void)prima_native(SYS_CAP_DROP, cap, 0, 0, 0, 0, 0);
        return -1;
    }
    mappings[mapped_count++] = (struct native_mapping){cap, (long)va, (long)pages};
    return 0;
}

static int native_protect(void *ctx, u64 va, u64 len, int prot) {
    (void)ctx;
    if (native_self_cap <= 0 || va % DYN_PAGE || len == 0 || len % DYN_PAGE)
        return -1;
    long result = prima_native(SYS_MEMSEG_PROTECT, native_self_cap, (long)va,
                               (long)(len / DYN_PAGE), kernel_access(prot), 0, 0);
    return result == 0 ? 0 : -1;
}

static int native_get_tls(void *ctx, u64 *base) {
    (void)ctx;
    unsigned long value = 0;
    if (arch_prctl(0x1003, (unsigned long)&value) != 0) return -1;
    *base = (u64)value;
    return 0;
}

static int native_set_tls(void *ctx, u64 base) {
    (void)ctx;
    return arch_prctl(0x1002, (unsigned long)base) == 0 ? 0 : -1;
}

/* Never unmap an active TLS image. Reclaim even on partial load, and
 * refuse a subsequent invocation if cleanup could not be completed. */
static long native_run(const struct dyn_platform *platform,
                       const struct dyn_file *files, unsigned count, u64 base,
                       int argc, char **argv, int *result) {
    u64 before, after;
    if (mapped_count) return DYN_ERR_MAP;
    if (native_get_tls(0, &before)) return DYN_ERR_TLS;
    long status = dyn_run(platform, files, count, base, argc, argv, result);
    if (native_get_tls(0, &after) || before != after) return DYN_ERR_TLS;
    while (mapped_count) {
        struct native_mapping m = mappings[mapped_count - 1];
        if (prima_native(SYS_MEMSEG_UNMAP, native_self_cap, m.va, m.pages, 0, 0, 0)
            || prima_native(SYS_MEMSEG_DESTROY, m.cap, 0, 0, 0, 0, 0)
            || prima_native(SYS_CAP_DROP, m.cap, 0, 0, 0, 0, 0))
            return DYN_ERR_MAP;
        mapped_count--;
    }
    return status;
}

#if defined(PRIMA_MANAGER_RECOVERY_PROBE) || defined(PRIMA_CRASH_POINT_PROBE)
#include "dyn_fixtures_recovery.h"

static int (*recover)(void);
static u64 adapter_fs;

/* The adapter uses its own musl TCB. Preserve the live DSO TLS around IPC. */
static int run_recovery(void) {
    u64 app_fs;
    if (native_get_tls(0, &app_fs) || !app_fs || app_fs == adapter_fs
        || native_set_tls(0, adapter_fs)) return -1;
    int status = recover();
    if (native_set_tls(0, app_fs)) __builtin_trap();
    return status;
}

int dynamic_recovery(int (*probe)(void)) {
    recover = probe;
    native_self_cap = prima_native(SYS_TASK_INFO, 5, 0, 0, 0, 0, 0);
    struct dyn_platform platform = {native_map, native_protect, native_get_tls, native_set_tls, 0};
    struct dyn_file files[] = {
        {"dynapp", dyn_recovery_app, DYN_RECOVERY_APP_LEN},
        {"libdyn.so", dyn_native_lib, DYN_NATIVE_LIB_LEN},
    };
    char *argv[] = {"dynapp", (char *)run_recovery, 0};
    int result = 0;
    u64 restored;
    if (native_get_tls(0, &adapter_fs)) return 1;
    long status = native_run(&platform, files, 2, 0x50000000ull, 1, argv, &result);
    return status != DYN_OK || result != 77 || native_get_tls(0, &restored) || restored != adapter_fs;
}
#else
static char *put_text(char *at, const char *text) {
    while (*text) *at++ = *text++;
    return at;
}
static char *put_u64(char *at, u64 value) {
    char digits[24];
    int n = 0;
    do {
        digits[n++] = (char)('0' + value % 10);
        value /= 10;
    } while (value);
    while (n) *at++ = digits[--n];
    return at;
}
static int find_bytes(const u8 *hay, u64 len, const char *needle, u64 needle_len) {
    if (needle_len > len) return -1;
    for (u64 i = 0; i + needle_len <= len; i++) {
        u64 j = 0;
        while (j < needle_len && hay[i + j] == (u8)needle[j]) j++;
        if (j == needle_len) return (int)i;
    }
    return -1;
}

static u8 scratch_app[sizeof(dyn_native_app)];
static u8 scratch_lib[sizeof(dyn_native_lib)];

int main(void) {
    native_self_cap = prima_native(SYS_TASK_INFO, 5, 0, 0, 0, 0, 0);
    struct dyn_platform platform = {
        .map = native_map, .protect = native_protect,
        .get_tls = native_get_tls, .set_tls = native_set_tls, .ctx = 0,
    };
    char arg0[] = "dynapp";
    char arg1[] = "n";
    char *argv[] = {arg0, arg1, 0};
    struct dyn_file files[2] = {
        {"dynapp", dyn_native_app, DYN_NATIVE_APP_LEN},
        {"libdyn.so", dyn_native_lib, DYN_NATIVE_LIB_LEN},
    };
    int result = 0;
    u64 initial_fs = 0, restored_fs = 0;
    int saved = platform.get_tls(platform.ctx, &initial_fs) == 0;
    long status = native_run(&platform, files, 2, 0x50000000ull, 1, argv, &result);
    long ok = status == DYN_OK && result == 77;

    struct dyn_file bad = files[0];
    bad.len = 32;
    struct dyn_file pair[2] = {bad, files[1]};
    long neg_malformed = native_run(&platform, pair, 2, 0x54000000ull, 1, argv, &result) == DYN_ERR_ELF;

    for (u64 i = 0; i < sizeof(scratch_app); i++) scratch_app[i] = dyn_native_app[i];
    for (u64 i = 0; i < sizeof(scratch_lib); i++) scratch_lib[i] = dyn_native_lib[i];

    int at = find_bytes(scratch_app, DYN_NATIVE_APP_LEN, "/lib/prima-ld.so", 17);
    if (at >= 0) scratch_app[at + 16] = 'x';
    struct dyn_file interp = {"dynapp", scratch_app, DYN_NATIVE_APP_LEN};
    pair[0] = interp;
    pair[1] = files[1];
    long neg_interp = at >= 0
        && native_run(&platform, pair, 2, 0x58000000ull, 1, argv, &result) == DYN_ERR_INTERP;

    for (u64 i = 0; i < sizeof(scratch_app); i++) scratch_app[i] = dyn_native_app[i];
    at = find_bytes(scratch_app, DYN_NATIVE_APP_LEN, "libdyn.so", 10);
    if (at >= 0) {
        scratch_app[at + 3] = 'x';
        scratch_app[at + 4] = 'x';
        scratch_app[at + 5] = 'x';
    }
    struct dyn_file dep = {"dynapp", scratch_app, DYN_NATIVE_APP_LEN};
    pair[0] = dep;
    pair[1] = files[1];
    long neg_dep = at >= 0
        && native_run(&platform, pair, 2, 0x5c000000ull, 1, argv, &result) == DYN_ERR_DEP;

    for (u64 i = 0; i < sizeof(scratch_lib); i++) scratch_lib[i] = dyn_native_lib[i];
    at = find_bytes(scratch_lib, DYN_NATIVE_LIB_LEN, "dyn_add", 8);
    if (at >= 0) scratch_lib[at + 4] = 'x';
    struct dyn_file libbad = {"libdyn.so", scratch_lib, DYN_NATIVE_LIB_LEN};
    pair[0] = files[0];
    pair[1] = libbad;
    long neg_symbol = at >= 0
        && native_run(&platform, pair, 2, 0x60000000ull, 1, argv, &result) == DYN_ERR_SYMBOL;

    /* Reclamation must have succeeded. Only retry once, with
     * the original whitelist and a disjoint arena, never over a live map. */
    int fresh = 0;
    int retry = saved && neg_symbol
        && platform.get_tls(platform.ctx, &restored_fs) == 0 && restored_fs == initial_fs
        && native_run(&platform, files, 2, 0x64000000ull, 1, argv, &fresh) == DYN_OK
        && fresh == 77
        && platform.get_tls(platform.ctx, &restored_fs) == 0 && restored_fs == initial_fs;
    if (!retry || !neg_malformed || !neg_interp || !neg_dep || !neg_symbol) ok = 0;
    if (native_self_cap <= 0) ok = 0;

    char out[512];
    char *p = out;
    p = put_text(p, "DYN|path=native;entry=");
    p = put_u64(p, status == DYN_OK ? (u64)result : 0xffffffffull);
    p = put_text(p, ";tls=1;neg_malformed=");
    p = put_u64(p, neg_malformed ? 1 : 0);
    p = put_text(p, ";neg_interp=");
    p = put_u64(p, neg_interp ? 1 : 0);
    p = put_text(p, ";neg_dep=");
    p = put_u64(p, neg_dep ? 1 : 0);
    p = put_text(p, ";neg_symbol=");
    p = put_u64(p, neg_symbol ? 1 : 0);
    p = put_text(p, ";retry=");
    p = put_u64(p, retry ? 1 : 0);
    p = put_text(p, ";status=");
    p = put_u64(p, status == DYN_OK ? 0 : (u64)status);
    p = put_text(p, ";ok=");
    p = put_u64(p, ok ? 1 : 0);
    *p++ = '\n';
    (void)write(1, out, (unsigned long)(p - out));
    return ok ? 0 : 1;
}
#endif
