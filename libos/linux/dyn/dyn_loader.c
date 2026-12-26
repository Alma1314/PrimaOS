/* Linux-personality dynamic interpreter. Runs as an unmodified static guest
 * ELF loaded by the Linux service after execve of an authorized dynamic path.
 * It uses only standard Linux x86_64 syscalls for fixed mapping, protection,
 * TLS base management, write and exit_group. */
#include "dyn_core.h"
#include "dyn_fixtures_linux.h"

static long sc(long number, long a0, long a1, long a2, long a3, long a4, long a5) {
    register long r10 __asm__("r10") = a3;
    register long r8 __asm__("r8") = a4;
    register long r9 __asm__("r9") = a5;
    __asm__ volatile("syscall"
                     : "+a"(number)
                     : "D"(a0), "S"(a1), "d"(a2), "r"(r10), "r"(r8), "r"(r9)
                     : "rcx", "r11", "memory");
    return number;
}

/* Freestanding compiler helpers; clang may lower loops to these symbols. */
void *memcpy(void *dst, const void *src, unsigned long n) {
    u8 *d = (u8 *)dst;
    const u8 *s = (const u8 *)src;
    for (unsigned long i = 0; i < n; i++) d[i] = s[i];
    return dst;
}
void *memset(void *dst, int value, unsigned long n) {
    u8 *d = (u8 *)dst;
    for (unsigned long i = 0; i < n; i++) d[i] = (u8)value;
    return dst;
}

static int linux_map(void *ctx, u64 va, u64 len) {
    (void)ctx;
    /* Request RWX for the loader's private construction window; the core
     * copies bytes and immediately shrinks each segment to its final R/RX/RW
     * protection. MAP_PRIVATE|MAP_FIXED|MAP_ANONYMOUS. */
    long result = sc(9, (long)va, (long)len, 7, 0x32, -1, 0);
    return result == (long)va ? 0 : -1;
}

static int linux_protect(void *ctx, u64 va, u64 len, int prot) {
    (void)ctx;
    long native = 0;
    if (prot & DYN_PROT_READ) native |= 1;
    if (prot & DYN_PROT_WRITE) native |= 2;
    if (prot & DYN_PROT_EXEC) native |= 4;
    return sc(10, (long)va, (long)len, native, 0, 0, 0) == 0 ? 0 : -1;
}

static int linux_get_tls(void *ctx, u64 *base) {
    (void)ctx;
    long value = 0;
    if (sc(158, 0x1003, (long)&value, 0, 0, 0, 0) != 0) return -1;
    *base = (u64)value;
    return 0;
}

static int linux_set_tls(void *ctx, u64 base) {
    (void)ctx;
    return sc(158, 0x1002, (long)base, 0, 0, 0, 0) == 0 ? 0 : -1;
}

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

static u8 scratch_app[sizeof(dyn_linux_app)];
static u8 scratch_lib[sizeof(dyn_linux_lib)];

static void copy_arrays(void) {
    for (u64 i = 0; i < sizeof(scratch_app); i++) scratch_app[i] = dyn_linux_app[i];
    for (u64 i = 0; i < sizeof(scratch_lib); i++) scratch_lib[i] = dyn_linux_lib[i];
}

__attribute__((noreturn)) void dyn_linux_main(long *sp) {
    (void)sp;
    struct dyn_platform platform = {
        .map = linux_map, .protect = linux_protect,
        .get_tls = linux_get_tls, .set_tls = linux_set_tls, .ctx = 0,
    };
    char arg0[] = "dhello";
    char arg1[] = "dyn";
    char *argv[] = {arg0, arg1, 0};
    struct dyn_file files[2] = {
        {"dhello", dyn_linux_app, DYN_LINUX_APP_LEN},
        {"libdyn.so", dyn_linux_lib, DYN_LINUX_LIB_LEN},
    };
    int result = 0;
    long ok = 1;
    u64 initial_fs = 0, restored_fs = 0;
    int saved = platform.get_tls(platform.ctx, &initial_fs) == 0;
    long status = dyn_run(&platform, files, 2, 0x50000000ull, 2, argv, &result);
    if (status != DYN_OK || result != 75) ok = 0;

    /* Negative cases use independent fixed arenas and never execute entry. */
    struct dyn_file bad = files[0];
    bad.len = 32;
    struct dyn_file pair[2] = {bad, files[1]};
    long neg_malformed = dyn_run(&platform, pair, 2, 0x54000000ull, 2, argv, &result) == DYN_ERR_ELF;

    copy_arrays();
    int at = find_bytes(scratch_app, DYN_LINUX_APP_LEN, "/lib/prima-ld.so", 17);
    if (at >= 0) scratch_app[at + 16] = 'x';
    struct dyn_file interp = {"dhello", scratch_app, DYN_LINUX_APP_LEN};
    pair[0] = interp;
    long neg_interp = at >= 0
        && dyn_run(&platform, pair, 2, 0x58000000ull, 2, argv, &result) == DYN_ERR_INTERP;

    copy_arrays();
    at = find_bytes(scratch_app, DYN_LINUX_APP_LEN, "libdyn.so", 10);
    if (at >= 0) {
        scratch_app[at + 3] = 'x';
        scratch_app[at + 4] = 'x';
        scratch_app[at + 5] = 'x';
    }
    struct dyn_file dep = {"dhello", scratch_app, DYN_LINUX_APP_LEN};
    pair[0] = dep;
    pair[1] = files[1];
    long neg_dep = at >= 0
        && dyn_run(&platform, pair, 2, 0x5c000000ull, 2, argv, &result) == DYN_ERR_DEP;

    copy_arrays();
    at = find_bytes(scratch_lib, DYN_LINUX_LIB_LEN, "dyn_add", 8);
    if (at >= 0) scratch_lib[at + 4] = 'x';
    struct dyn_file libbad = {"libdyn.so", scratch_lib, DYN_LINUX_LIB_LEN};
    pair[0] = files[0];
    pair[1] = libbad;
    long neg_symbol = at >= 0
        && dyn_run(&platform, pair, 2, 0x60000000ull, 2, argv, &result) == DYN_ERR_SYMBOL;

    /* A failed binding owns its arena until exit. Only retry once, with
     * the original whitelist and a disjoint arena, never over a live map. */
    int fresh = 0;
    int retry = saved && neg_symbol
        && platform.get_tls(platform.ctx, &restored_fs) == 0 && restored_fs == initial_fs
        && dyn_run(&platform, files, 2, 0x64000000ull, 2, argv, &fresh) == DYN_OK
        && fresh == 75
        && platform.get_tls(platform.ctx, &restored_fs) == 0 && restored_fs == initial_fs;
    if (!retry || !neg_malformed || !neg_interp || !neg_dep || !neg_symbol) ok = 0;

    char out[512];
    char *p = out;
    p = put_text(p, "DYN|path=linux;entry=");
    p = put_u64(p, status == DYN_OK ? (u64)result : 0xffffffffull);
    p = put_text(p, ";tls=");
    p = put_text(p, "1");
    p = put_text(p, ";neg_malformed=");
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
    sc(1, 1, (long)out, (long)(p - out), 0, 0, 0);
    sc(231, ok ? 0 : 1, 0, 0, 0, 0, 0);
    for (;;) {}
}

__asm__(
    ".global _start\n"
    ".type _start,@function\n"
    "_start:\n"
    "mov %rsp,%rdi\n"
    "call dyn_linux_main\n"
    "ud2\n"
);
