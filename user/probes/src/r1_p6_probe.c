/* 7.1-R R1 P6 single-image joint probe (feature r1-p6-probe only).
 *
 * Compiled into the C-probe slot of the dedicated management+services image
 * (feature r1-p6-probe: smp-runtime + manager-recovery + kernel r1-p6 hooks).
 * Not part of the default image or frozen events. The probe exercises, in one
 * QEMU boot and in order:
 *   W7   526-page image segments + six 149-page pressure segments,
 *        partial large-image failure/rollback and four repeated failed execs
 *   quota seg fill to refusal, injected allocation failure rollback, release
 *        retry, pool page reclaim, stale-handle and slot reuse
 *   TLB   armed delayed ACK + another task allocating/mapping/unmapping during
 *        the delay
 *   DMA   armed invalidation failure on a task exit: no false success, binding
 *        retained while held, retry settles once, fresh bind succeeds after
 *   restart Store/manager restart, audit history monotonic, sealed history
 *   budget supervisor restart budget exhaustion with probe-held fail-closed ACK
 * The kernel diagnostic control is test-only syscall 0x1F00
 * (ARM_TLB_DELAY / ARM_ALLOC_FAIL / ARM_DMA_UNQUIESCED / CLEAR / SNAP / EMIT).
 * On success one canonical R1P6| line is written; failures emit R1P6FAIL|.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

extern long syscall(long number, ...);
extern long prima_native(long number, long a0, long a1, long a2, long a3, long a4, long a5);

/* Reuse the frozen W7 large-image fixture (526 load pages + eight stack pages,
 * 6x149 pressure shape, partial allocation failure and four repeats).
 * The original main is renamed and never called; our adapted large_child is
 * invoked in forked children (exit status 42 on success). */
#define main prima_stage5_exec_original_main
#include "../../../libos/linux/c/stage5_exec.c"
#undef main

#ifdef PRIMA_ASYNC_PROBE
extern int prima_async_probe_open(void);
extern int prima_async_probe_merged(int fd);
extern int prima_async_probe_full(void);
extern int prima_async_probe_replay(void);
extern int prima_async_probe_rewind(void);
extern int prima_async_probe_reserved(int fd);
extern int prima_async_probe_cancel(int fd);
extern int prima_async_probe_fair(int fd);
extern int prima_async_probe_death(int fd);
extern int prima_async_probe_recovery(void);
extern int prima_async_probe_recovery_controls(void);
extern int prima_async_probe_recovery_reconnect(void);
#ifdef PRIMA_STORE_RESTART_PROBE
extern int prima_async_probe_recovery_restart(void);
#endif
#ifdef PRIMA_MANAGER_RECOVERY_PROBE
extern int prima_async_probe_manager_recovery(void);
extern int dynamic_recovery(int (*probe)(void));
extern int prima_async_probe_supervisor_budget_signal(void);
extern int prima_async_probe_recovered_budget_signal(void);
#endif
#ifdef PRIMA_SUPERVISOR_BUDGET_PROBE
extern int prima_async_probe_supervisor_budget(void);
#endif
#endif

#define R1P6_BDF 0x28u /* 00:05.0 virtio-blk peer added by the r1-p6 QEMU args */
#define R1P6_SPINS 1000000L

enum {
    R1P6_SNAP_FREE = 0,
    R1P6_SNAP_RESERVED,
    R1P6_SNAP_OWNERS,
    R1P6_SNAP_SEGMENT,
    R1P6_SNAP_TABLE,
    R1P6_SNAP_IMAGE,
    R1P6_SNAP_AUDIT,
    R1P6_SNAP_AUDIT_RESERVED,
    R1P6_SNAP_HISTORY,
    R1P6_SNAP_POOL_LIVE,
    R1P6_SNAP_POOL_PAGES,
    R1P6_SNAP_SLOTS_RETIRED,
    R1P6_SNAP_SMP,
    R1P6_SNAP_SEALED,
    R1P6_SNAP_VERIFIED,
    R1P6_SNAP_BUDGET_STOPPED,
    R1P6_SNAP_BUDGET_ACK,
    R1P6_SNAP_STAGED_PRIVATE,
    R1P6_SNAP_DELAY_ACTIVE,
    R1P6_SNAP_DMA_OBSERVED,
    R1P6_SNAP_COW,
    R1P6_SNAP_HEADROOM,
    R1P6_SNAP_CONSERVED,
    R1P6_SNAP_OWNER_LIMIT,
    R1P6_SNAP_OWNER_REFUSALS,
};

enum {
    R1P6_CTL_SNAP = 1,
    R1P6_CTL_ARM_TLB_DELAY = 2,
    R1P6_CTL_CLEAR_TLB_DELAY = 3,
    R1P6_CTL_ARM_ALLOC_FAIL = 4,
    R1P6_CTL_ARM_DMA_UNQUIESCED = 5,
    R1P6_CTL_CLEAR_DMA = 6,
    R1P6_CTL_CLEAR_ALLOC = 7,
    R1P6_CTL_BUDGET_ACK = 9,
    R1P6_CTL_EMIT = 10,
    R1P6_CTL_ARCHIVE_REFUSAL = 11,
};

static long r1p6_ctl(long command, long a0, long a1, long a2, long a3) {
    return prima_native(0x1F00, command, a0, a1, a2, a3, 0);
}

static long r1p6_snap(long selector) { return r1p6_ctl(R1P6_CTL_SNAP, selector, 0, 0, 0); }

/* ---- tiny text-file helpers used for parent/child handshakes ---- */
static int r1p6_format_long(char *buf, long value) {
    char digits[24]; int at = 24; int out = 0;
    unsigned long magnitude = value < 0 ? (unsigned long)(-value) : (unsigned long)value;
    do { digits[--at] = (char)('0' + magnitude % 10); magnitude /= 10; } while (magnitude);
    if (value < 0) buf[out++] = '-';
    while (at < 24) buf[out++] = digits[at++];
    buf[out] = 0;
    return out;
}

static void diagnostic(const char *name, long value) {
    char buf[96];
    size_t len = strlen(name);
    if (len > 64) return;
    memcpy(buf, name, len);
    len += r1p6_format_long(buf + len, value);
    buf[len++] = '\n';
    (void)r1p6_ctl(R1P6_CTL_EMIT, (long)buf, (long)len, 0, 0);
}

static long destroy_and_drop(long cap) {
    long status = prima_native(16, cap, 0, 0, 0, 0, 0);
    return status == 0 ? prima_native(12, cap, 0, 0, 0, 0, 0) : status;
}

static int r1p6_write_long(const char *path, long value) {
    char buf[32];
    int len = r1p6_format_long(buf, value);
    int fd = open(path, O_CREAT | O_TRUNC | O_WRONLY, 0600);
    if (fd < 0) return -1;
    ssize_t written = write(fd, buf, (size_t)len);
    close(fd);
    return written == (ssize_t)len ? 0 : -1;
}

static int r1p6_read_long(const char *path, long *value) {
    char buf[32];
    int fd = open(path, O_RDONLY);
    if (fd < 0) return 0;
    ssize_t length = read(fd, buf, sizeof(buf) - 1);
    close(fd);
    if (length <= 0) return 0;
    buf[length] = 0;
    int index = 0;
    long sign = 1;
    if (buf[0] == '-') { sign = -1; index = 1; }
    if (buf[index] < '0' || buf[index] > '9') return 0;
    long parsed = 0;
    while (buf[index] >= '0' && buf[index] <= '9') {
        parsed = parsed * 10 + (buf[index] - '0');
        index++;
    }
    *value = sign * parsed;
    return 1;
}

static int r1p6_wait_long(const char *path, long *value, long spins) {
    for (long spin = 0; spin < spins; spin++) {
        /* Each handshake has one reader. Release its directory entry before
         * the recovery fixture creates restart-persist and mgr-persist. */
        if (r1p6_read_long(path, value)) return unlink(path) == 0;
        (void)prima_native(8, 0, 0, 0, 0, 0, 0);
    }
    return 0;
}

static void r1p6_path(char *dst, const char *tag, const char *suffix) {
    int at = 0;
    const char *prefix = "/tmp/r1p6.";
    while (*prefix) dst[at++] = *prefix++;
    while (*tag) dst[at++] = *tag++;
    dst[at++] = '.';
    while (*suffix) dst[at++] = *suffix++;
    dst[at] = 0;
}

static int r1p6_wait_child(pid_t child, int expected_status) {
    int status = 0;
    if (child <= 0) { diagnostic("P6 fork=", child); return 0; }
    if (syscall(61L, child, (long)&status, 0L, 0L) != child) return 0;
    diagnostic("P6 wait=", status);
    if ((status & 0x7f) != 0) return 0;
    return ((status >> 8) & 0xff) == expected_status;
}

/* Reap a child without blocking forever: poll wait4(WNOHANG) with yields. */
static int r1p6_reap_poll(pid_t child, long spins, int *status_out) {
    int status = 0;
    for (long spin = 0; spin < spins; spin++) {
        long waited = syscall(61L, child, (long)&status, 1L, 0L);
        if (waited == child) {
            if (status_out) *status_out = status;
            return 1;
        }
        (void)prima_native(8, 0, 0, 0, 0, 0, 0);
    }
    return 0;
}

/* Same six pressure segments as W7. Recheck the ledger after every
 * failed large exec, before releasing any pressure. */
static void r1p6_large_child(void) {
    char *args[2] = {"large", "again"};
    unsigned char *base;
    long self = prima_native(63, 5, 0, 0, 0, 0, 0);
    long caps[4] = {0};
    /* Keep all 526 input pages mapped. The combined image also keeps the
     * supervisor's Store roots alive. In the 2304-entry configuration the
     * middle two input ranges initially repeat the first 149 pages read-only.
     * They are source bytes only, never shared pressure or destination pages. */
    long limit = r1p6_snap(R1P6_SNAP_OWNER_LIMIT);
    int compact = limit == 2304;
    diagnostic("P6 owner limit=", limit);
    base = (unsigned char *)UINT64_C(0x00000e0000000000);
    if (self < 0) _exit(120);
    for (unsigned i = 0; i < 4; i++) {
        unsigned pages = LARGE_PAGES - i * 149;
        if (pages > 149) pages = 149;
        int repeated = compact && (i == 1 || i == 2);
        caps[i] = repeated ? caps[0] : prima_native(13, pages, 6, 0, 0, 0, 0);
        if (caps[i] < 0 || prima_native(14, caps[i], self, 0,
            (long)(base + i * 149UL * 4096), pages, repeated ? 2 : 6) != 0) _exit(121);
    }
    memcpy(base, tiny_elf, 120);
    put64(base + 24, LARGE_ENTRY);
    base[56] = 1;
    put64(base + 64 + 8, 0);
    put64(base + 64 + 16, LARGE_BASE);
    put64(base + 64 + 32, LARGE_LENGTH);
    put64(base + 64 + 40, LARGE_LENGTH);
    for (unsigned long page = 0; page < LARGE_PAGES; page++) {
        if (!compact || page < 149 || page >= 447)
            put64(base + (page + 1) * 4096 - 8, page + 1);
    }
    put64(base + 0x180, LARGE_BASE + 0x1a0);
    put64(base + 0x188, 0);
    memcpy(base + 0x1a0, "large", 6);
    unsigned char *code = base + (LARGE_PAGES - 1) * 4096 + 16;
    const unsigned char verify[] = {
        0xbe,0xf8,0x0f,0x40,0, 0xb9,0x0e,2,0,0, 0xba,1,0,0,0,
        0x48,0x39,0x16, 0x75,0x1b, 0x48,0x81,0xc6,0,0x10,0,0,
        0xff,0xc2,0xff,0xc9,0x75,0xee,
        0x48,0x83,0x3c,0x24,2, 0x74,0x15, 0xbf,42,0,0,0,0xeb,5,
        0xbf,118,0,0,0, 0xb8,TINY_EXIT_SYSCALL,0,0,0,0x0f,0x05,0xeb,0xfe
    };
    memcpy(code, verify, sizeof verify);
    code += sizeof verify;
    unsigned char *cap_operands[4];
    for (unsigned i = 0; i < 4; i++) {
        code[0] = 0x48; code[1] = 0xbf;
        cap_operands[i] = code + 2;
        put64(cap_operands[i], (uint64_t)caps[i]);
        const unsigned char destroy_drop[] = {0xb8,16,0,0,0,0x0f,0x05,0xb8,12,0,0,0,0x0f,0x05};
        memcpy(code + 10, destroy_drop, sizeof destroy_drop);
        code += 24;
    }
    const unsigned char again[] = {
        0xbf,0,0,0x40,0,
        0xbe,0,0xe0,0x20,0,
        0xba,0x80,1,0x40,0,
        0x41,0xba,1,0,0,0,
        0x45,0x31,0xc0,0x45,0x31,0xc9,
        0xb8,55,0,0,0,0x0f,0x05,
        0xbf,119,0,0,0,0xb8,54,0,0,0,0x0f,0x05,0xeb,0xfe
    };
    memcpy(code, again, sizeof again);
    volatile uint64_t guard = UINT64_C(0x7edcba9876543210);
    if (prima_native(13, 150, 6, 0, 0, 0, 0) != -ENOENT) _exit(122);
    put64(base + 64 + 40, 633UL * 4096);
    if (exec_fixture(base, LARGE_LENGTH, args, 2) != -ENOENT) _exit(123);
    put64(base + 64 + 40, LARGE_LENGTH);
    long pressure[6];
    for (unsigned i = 0; i < 6; i++) {
        pressure[i] = prima_native(13, 149, 6, 0, 0, 0, 0);
        if (pressure[i] < 0) {
            diagnostic("P6 pressure=", i);
            diagnostic("P6 refusal=", pressure[i]);
            _exit(pressure[i] == -ENOSPC ? 140 + (int)i : 150 + (int)i);
        }
    }
    diagnostic("P6 pressure=", 6);
    long before = r1p6_snap(R1P6_SNAP_OWNERS);
    long free_before = r1p6_snap(R1P6_SNAP_FREE);
    diagnostic("P6 exec capacity=", limit - before);
    if (before < 0 || limit <= before || limit - before >= LARGE_PAGES + 8L) _exit(132);
    for (int repeat = 0; repeat < 4; repeat++) {
        long refusals = r1p6_snap(R1P6_SNAP_OWNER_REFUSALS);
        if (refusals < 0 || exec_fixture(base, LARGE_LENGTH, args, 2) != -ENOSPC ||
            r1p6_snap(R1P6_SNAP_OWNER_REFUSALS) != refusals + 1 ||
            r1p6_snap(R1P6_SNAP_OWNERS) != before ||
            r1p6_snap(R1P6_SNAP_FREE) != free_before) _exit(125);
    }
    for (unsigned i = 0; i < 6; i++) {
        if (prima_native(16, pressure[i], 0, 0, 0, 0, 0) != 0 ||
            prima_native(12, pressure[i], 0, 0, 0, 0, 0) != 0) _exit(126);
    }
    if (compact) {
        /* Restore distinct input and the original cap operands for the full
         * EFAULT and successful exec/re-exec checks, including all markers. */
        for (unsigned i = 1; i <= 2; i++) {
            unsigned char *start = base + i * 149UL * 4096;
            if (prima_native(15, self, (long)start, 149, 0, 0, 0) != 0) _exit(133);
            caps[i] = prima_native(13, 149, 6, 0, 0, 0, 0);
            if (caps[i] < 0 || prima_native(14, caps[i], self, 0, (long)start, 149, 6) != 0)
                _exit(134);
            for (unsigned long page = 0; page < 149; page++)
                put64(start + (page + 1) * 4096 - 8, i * 149UL + page + 1);
            put64(cap_operands[i], (uint64_t)caps[i]);
        }
    }
    unsigned long missing = 149UL * 4096;
    if (prima_native(15, self, (long)(base + missing), 1, 0, 0, 0) != 0) _exit(127);
    for (unsigned i = 0; i < 4; i++) {
        if (exec_fixture(base, LARGE_LENGTH, args, 2) != -EFAULT ||
            guard != UINT64_C(0x7edcba9876543210) ||
            *(volatile uint64_t *)(base + 4096 - 8) != 1) _exit(128);
    }
    if (prima_native(14, caps[1], self, 0, (long)(base + missing), 1, 6) != 0) _exit(129);
    (void)exec_fixture(base, LARGE_LENGTH, args, 2);
    _exit(130);
}

/* A fork copy remains charged to its live mapped segment until segment
 * destruction. Require exact raw deltas in both ledgers, including tables. */
static int fork_balance(long free0, long owners0, long cow0) {
    long retained = r1p6_snap(R1P6_SNAP_COW) - cow0;
    long used = free0 - r1p6_snap(R1P6_SNAP_FREE);
    long added = r1p6_snap(R1P6_SNAP_OWNERS) - owners0;
    diagnostic("P6 retained=", retained);
    diagnostic("P6 used=", used);
    diagnostic("P6 added=", added);
    return free0 >= 0 && owners0 >= 0 && cow0 >= 0 && retained >= 0 &&
           used == retained && added == retained;
}

/* W7 in one joint child: four pressure failures in the same address space; owner/free frame
 * snapshots before/after catch leaked prefixes or rollback residue. */
static int r1p6_phase_w7(int *residue) {
    long free_before = r1p6_snap(R1P6_SNAP_FREE);
    long owners_before = r1p6_snap(R1P6_SNAP_OWNERS);
    if (free_before < 0 || owners_before < 0) return 0;
    long cow0 = r1p6_snap(R1P6_SNAP_COW);
    pid_t child = fork();
    if (child == 0) {
        r1p6_large_child();
        _exit(131);
    }
    if (!r1p6_wait_child(child, 42)) return 0;
    int balanced = fork_balance(free_before, owners_before, cow0);
    diagnostic("P6 w7 free delta=", r1p6_snap(R1P6_SNAP_FREE) - free_before);
    diagnostic("P6 w7 owners delta=", r1p6_snap(R1P6_SNAP_OWNERS) - owners_before);
    if (!balanced) *residue += 1;
    return balanced;
}

/* Quota fill to refusal, one-shot injected allocation failure rollback,
 * release retry, pool reclaim and stale-handle/slot reuse. */
static int r1p6_phase_quota(int *quota_exhaust, int *alloc_fail_rollback, int *release_retry,
                            int *pool_reclaimed, int *slot_masks_clear, int *residue) {
    long free0 = r1p6_snap(R1P6_SNAP_FREE);
    long owners0 = r1p6_snap(R1P6_SNAP_OWNERS);
    long live0 = r1p6_snap(R1P6_SNAP_POOL_LIVE);
    long pages0 = r1p6_snap(R1P6_SNAP_POOL_PAGES);
    long retired0 = r1p6_snap(R1P6_SNAP_SLOTS_RETIRED);
    long self = prima_native(63, 5, 0, 0, 0, 0, 0);
    if (free0 < 0 || owners0 < 0 || live0 < 0 || self < 0) return 0;
    long held[32];
    int count = 0;
    long refusal = 0;
    while (count < 32) {
        long cap = prima_native(13, 149, 6, 0, 0, 0, 0);
        if (cap < 0) { refusal = cap; break; }
        held[count++] = cap;
    }
    if (count == 0 || count >= 32) {
        for (int i = 0; i < count; i++) (void)destroy_and_drop(held[i]);
        return 0;
    }
    /* The refusal must come while free memory is still available: it is a
     * metadata/domain limit, not physical exhaustion. */
    long free_at_limit = r1p6_snap(R1P6_SNAP_FREE);
    long headroom = r1p6_snap(R1P6_SNAP_HEADROOM);
    diagnostic("P6 headroom=", headroom);
    diagnostic("P6 quota refusal=", refusal);
    long owners = r1p6_snap(R1P6_SNAP_OWNERS);
    long available = r1p6_snap(R1P6_SNAP_OWNER_LIMIT) - owners;
    int domain_full = refusal == -ENOENT && headroom >= 0 && headroom < 149;
    int owners_full = refusal == -ENOSPC && headroom >= 149 && owners >= 0 &&
                      available >= 0 && available < 149;
    *quota_exhaust = (domain_full || owners_full) &&
                     free_at_limit >= 149 + r1p6_snap(R1P6_SNAP_RESERVED);

    /* Release one held segment, then the same 149-page create must succeed. */
    long released = held[--count];
    long stale_cap = released;
    long destroy_released = destroy_and_drop(released);
    long retry = prima_native(13, 149, 6, 0, 0, 0, 0);
    *release_retry = destroy_released == 0 && retry >= 0;
    if (retry >= 0) (void)destroy_and_drop(retry);

    /* Injected one-shot data-frame failure at the 8th page of a 32-page
     * create: creation fails and frees any prefix frames and metadata. */
    long free_b = r1p6_snap(R1P6_SNAP_FREE);
    long owners_b = r1p6_snap(R1P6_SNAP_OWNERS);
    long live_b = r1p6_snap(R1P6_SNAP_POOL_LIVE);
    (void)r1p6_ctl(R1P6_CTL_ARM_ALLOC_FAIL, 0, 8, 0, 0);
    long failed = prima_native(13, 32, 6, 0, 0, 0, 0);
    (void)r1p6_ctl(R1P6_CTL_CLEAR_ALLOC, 0, 0, 0, 0);
    long free_a = r1p6_snap(R1P6_SNAP_FREE);
    long owners_a = r1p6_snap(R1P6_SNAP_OWNERS);
    long live_a = r1p6_snap(R1P6_SNAP_POOL_LIVE);
    *alloc_fail_rollback = failed < 0 && free_a == free_b && owners_a == owners_b && live_a == live_b;
    if (!*alloc_fail_rollback) *residue += 1;
    long retry_large = prima_native(13, 32, 6, 0, 0, 0, 0);
    if (retry_large >= 0) (void)destroy_and_drop(retry_large);
    else *alloc_fail_rollback = 0;

    for (int i = 0; i < count; i++) (void)destroy_and_drop(held[i]);
    long free_after = r1p6_snap(R1P6_SNAP_FREE);
    long owners_after = r1p6_snap(R1P6_SNAP_OWNERS);
    long live_after = r1p6_snap(R1P6_SNAP_POOL_LIVE);
    long pages_after = r1p6_snap(R1P6_SNAP_POOL_PAGES);
    long retired_after = r1p6_snap(R1P6_SNAP_SLOTS_RETIRED);
    int balanced = free_after == free0 && owners_after == owners0 &&
                   live_after == live0 && pages_after <= pages0 &&
                   retired_after == retired0;
    if (!balanced) *residue += 1;
    *pool_reclaimed = balanced ? 1 : 0;

    /* A destroyed segment's capability handle must not map; a fresh segment
     * reusing slots must be creatable and destroyable. */
    unsigned long va = 0x00000d2000000000UL;
    long stale_map = prima_native(14, stale_cap, self, 0, (long)va, 1, 6);
    long fresh = prima_native(13, 1, 6, 0, 0, 0, 0);
    long fresh_destroy = fresh >= 0 ? destroy_and_drop(fresh) : -1;
    *slot_masks_clear = stale_map < 0 && fresh >= 0 && fresh_destroy == 0 &&
                        retired_after == retired0;
    return 1;
}

/* Delayed invalidation confirmation: arm one target CPU ACK delay, unmap a
 * mapped page while a sibling task does real allocate/map/unmap/destroy
 * progress, then verify the unmap settles and frames balance. */
static int r1p6_phase_tlb(int *other_during_delay, long *worker_progress, int *residue) {
    long self = prima_native(63, 5, 0, 0, 0, 0, 0);
    if (self < 0) return 0;
    long free0 = r1p6_snap(R1P6_SNAP_FREE);
    long owners0 = r1p6_snap(R1P6_SNAP_OWNERS);
    long cow0 = r1p6_snap(R1P6_SNAP_COW);
    long cap = prima_native(13, 1, 6, 0, 0, 0, 0);
    if (cap < 0) return 0;
    unsigned long va = 0x00000d0000000000UL;
    if (prima_native(14, cap, self, 0, (long)va, 1, 6) != 0) {
        (void)destroy_and_drop(cap);
        return 0;
    }
    pid_t child = fork();
    if (child == 0) {
        long child_self = prima_native(63, 5, 0, 0, 0, 0, 0);
        unsigned long va2 = 0x00000d1000000000UL;
        long progress = 0;
        int overlap = 0;
        for (long i=0; i<R1P6_SPINS && !r1p6_snap(R1P6_SNAP_DELAY_ACTIVE); i++)
            (void)prima_native(8, 0, 0, 0, 0, 0, 0);
        if (!r1p6_snap(R1P6_SNAP_DELAY_ACTIVE)) _exit(4);
        for (int i = 0; i < 16; i++) {
            long seg = prima_native(13, 1, 6, 0, 0, 0, 0);
            if (seg < 0) break;
            long mapped = prima_native(14, seg, child_self, 0, (long)va2, 1, 6);
            if (mapped == 0 && prima_native(15, child_self, (long)va2, 1, 0, 0, 0) == 0)
                progress++;
            if (destroy_and_drop(seg) != 0) _exit(2);
            if (r1p6_snap(R1P6_SNAP_DELAY_ACTIVE) == 1) overlap = 1;
        }
        _exit(progress == 16 ? (overlap ? 42 : 43) : 1);
    }
    if (r1p6_ctl(R1P6_CTL_ARM_TLB_DELAY, va, 0, 0, 0) != 0) return 0;
    long unmapped = prima_native(15, self, (long)va, 1, 0, 0, 0);
    int status = 0;
    int waited = child > 0 && syscall(61L, child, (long)&status, 0L, 0L) == child;
    int child_ok = waited && (status == (42 << 8) || status == (43 << 8));
    *worker_progress = child_ok ? 16 : 0;
    *other_during_delay = waited && status == (42 << 8);
    int held = prima_native(16, cap, 0, 0, 0, 0, 0) == -EACCES;
    long delayed = r1p6_ctl(R1P6_CTL_CLEAR_TLB_DELAY, 0, 0, 0, 0);
    diagnostic("P6 delay=", delayed);
    int released = destroy_and_drop(cap) == 0;
    int balanced = fork_balance(free0, owners0, cow0);
    if (!balanced) *residue += 1;
    return held && released && delayed == 1 && unmapped == 0 && child_ok && balanced;
}

/* Spawn a child that binds the armed probe BDF and exits cleanly after the
 * parent clears the injection. Used for the warmup (allocates the per-bus
 * context table once) and for the post-release fresh-bind check. */
static int r1p6_dma_simple_child(const char *tag, long bdf, int *bind_ok, int *exit_ok) {
    char tid_path[48], arm_path[48], bind_path[48], clear_path[48];
    r1p6_path(tid_path, tag, "tid");
    r1p6_path(arm_path, tag, "arm");
    r1p6_path(bind_path, tag, "bind");
    r1p6_path(clear_path, tag, "clear");
    pid_t child = fork();
    if (child == 0) {
        long tid = prima_native(7, 0, 0, 0, 0, 0, 0);
        if (tid <= 0 || r1p6_write_long(tid_path, tid) != 0) _exit(90);
        long marker = 0;
        if (!r1p6_wait_long(arm_path, &marker, R1P6_SPINS)) _exit(91);
        long did = prima_native(102, bdf, 0, 0, 0, 0, 0);
        if (r1p6_write_long(bind_path, did) != 0) _exit(92);
        if (!r1p6_wait_long(clear_path, &marker, R1P6_SPINS)) _exit(93);
        (void)prima_native(54, 0, 0, 0, 0, 0, 0);
        for (;;) (void)prima_native(8, 0, 0, 0, 0, 0, 0);
    }
    if (child <= 0) return 0;
    long tid = 0;
    if (!r1p6_wait_long(tid_path, &tid, R1P6_SPINS)) return 0;
    (void)r1p6_ctl(R1P6_CTL_ARM_DMA_UNQUIESCED, tid, 0, 0, 0);
    if (r1p6_write_long(arm_path, 1) != 0) return 0;
    long did = 0;
    if (!r1p6_wait_long(bind_path, &did, R1P6_SPINS)) return 0;
    diagnostic("P6 bind=", did);
    *bind_ok = did >= 0;
    (void)r1p6_ctl(R1P6_CTL_CLEAR_DMA, 0, 0, 0, 0);
    if (r1p6_write_long(clear_path, 1) != 0) return 0;
    int status = 0;
    int reaped = r1p6_reap_poll(child, R1P6_SPINS, &status);
    *exit_ok = reaped && (status & 0x7f) == 0 && ((status >> 8) & 0xff) == 0;
    return *exit_ok;
}

/* DMA not quiesced: the child binds the peer BDF (armed one-shot device
 * authority), attempts a real process exit while the invalidation failure is
 * armed. The exit must return an error, the binding must still be held (a
 * parent bind returns EAGAIN), and after clearing the injection the retry must
 * exit once with the requested status and free the BDF for a fresh bind. */
static int r1p6_phase_dma(int *dma_unquiesced, int *dma_retry, int *premature_reuse, int *residue) {
    const long bdf = R1P6_BDF;
    int warm_bind = 0, warm_exit = 0;
    if (!r1p6_dma_simple_child("w", bdf, &warm_bind, &warm_exit) || !warm_bind) return 0;
    long free0 = r1p6_snap(R1P6_SNAP_FREE);
    long owners0 = r1p6_snap(R1P6_SNAP_OWNERS);
    long cow0 = r1p6_snap(R1P6_SNAP_COW);
    long table0 = r1p6_snap(R1P6_SNAP_TABLE);
    char tid_path[48], arm_path[48], bind_path[48], exit1_path[48], clear_path[48], exit2_path[48];
    const char *retry_path = "/tmp/r1p6.retry";
    const char *iotlb_path = "/tmp/r1p6.iotlb";
    r1p6_path(tid_path, "t", "tid");
    r1p6_path(arm_path, "t", "arm");
    r1p6_path(bind_path, "t", "bind");
    r1p6_path(exit1_path, "t", "exit1");
    r1p6_path(clear_path, "t", "clear");
    r1p6_path(exit2_path, "t", "exit2");
    pid_t child = fork();
    if (child == 0) {
        long tid = prima_native(7, 0, 0, 0, 0, 0, 0);
        if (tid <= 0 || r1p6_write_long(tid_path, tid) != 0) _exit(90);
        long marker = 0;
        if (!r1p6_wait_long(arm_path, &marker, R1P6_SPINS)) _exit(91);
        long did = prima_native(102, bdf, 0, 0, 0, 0, 0);
        if (r1p6_write_long(bind_path, did) != 0) _exit(92);
        if (did < 0) {
            (void)prima_native(54, 50, 0, 0, 0, 0, 0);
            for (;;) (void)prima_native(8, 0, 0, 0, 0, 0, 0);
        }
        /* First exit attempt: armed invalidation failure must refuse it. */
        long first = prima_native(54, 77, 0, 0, 0, 0, 0);
        if (r1p6_write_long(exit1_path, first) != 0) _exit(93);
        if (!r1p6_wait_long(retry_path, &marker, R1P6_SPINS)) _exit(95);
        long iotlb = prima_native(54, 77, 0, 0, 0, 0, 0);
        if (r1p6_write_long(iotlb_path, iotlb) != 0) _exit(96);
        if (!r1p6_wait_long(clear_path, &marker, R1P6_SPINS)) _exit(94);
        /* Retry after the parent cleared the injection: must exit with 77. */
        long second = prima_native(54, 77, 0, 0, 0, 0, 0);
        (void)r1p6_write_long(exit2_path, second);
        for (;;) (void)prima_native(8, 0, 0, 0, 0, 0, 0);
    }
    if (child <= 0) return 0;
    long tid = 0;
    if (!r1p6_wait_long(tid_path, &tid, R1P6_SPINS)) return 0;
    (void)r1p6_ctl(R1P6_CTL_ARM_DMA_UNQUIESCED, tid, 1, 0, 0);
    if (r1p6_write_long(arm_path, 1) != 0) return 0;
    long did = 0;
    if (!r1p6_wait_long(bind_path, &did, R1P6_SPINS) || did < 0) {
        (void)r1p6_ctl(R1P6_CTL_CLEAR_DMA, 0, 0, 0, 0);
        (void)r1p6_write_long(clear_path, 1);
        int status = 0;
        (void)r1p6_reap_poll(child, R1P6_SPINS, &status);
        return 0;
    }
    long first_exit = 0;
    if (!r1p6_wait_long(exit1_path, &first_exit, R1P6_SPINS)) return 0;
    /* The binding must still be held by the child: parent bind => EAGAIN. */
    long context_seen = r1p6_snap(R1P6_SNAP_DMA_OBSERVED);
    long held_bind = prima_native(102, bdf, 0, 0, 0, 0, 0);
    if (held_bind >= 0) *premature_reuse += 1;
    (void)r1p6_ctl(R1P6_CTL_ARM_DMA_UNQUIESCED, tid, 2, 0, 0);
    long iotlb_exit = 0;
    if (r1p6_write_long(retry_path, 1) != 0 ||
        !r1p6_wait_long(iotlb_path, &iotlb_exit, R1P6_SPINS)) return 0;
    long iotlb_seen = r1p6_snap(R1P6_SNAP_DMA_OBSERVED);
    long held_iotlb = prima_native(102, bdf, 0, 0, 0, 0, 0);
    if (held_iotlb >= 0) *premature_reuse += 1;
    diagnostic("P6 CCMD refusal=", first_exit);
    diagnostic("P6 IOTLB refusal=", iotlb_exit);
    (void)r1p6_ctl(R1P6_CTL_CLEAR_DMA, 0, 0, 0, 0);
    if (r1p6_write_long(clear_path, 1) != 0) return 0;
    int status = 0;
    int reaped = r1p6_reap_poll(child, R1P6_SPINS, &status);
    long second_exit = 0;
    int retry_failed = r1p6_read_long(exit2_path, &second_exit);
    int retry_ok = reaped && !retry_failed && (status & 0x7f) == 0 &&
                   ((status >> 8) & 0xff) == 77;
    *dma_unquiesced = context_seen == 1 && iotlb_seen == 2 && did >= 0 && first_exit < 0 && iotlb_exit < 0 &&
                        held_bind == -EAGAIN && held_iotlb == -EAGAIN;
    int balanced = fork_balance(free0, owners0, cow0) &&
                   r1p6_snap(R1P6_SNAP_TABLE) == table0;
    if (!balanced) *residue += 1;
    int verify_bind = 0, verify_exit = 0;
    int verify_ok = r1p6_dma_simple_child("v", bdf, &verify_bind, &verify_exit) && verify_bind;
    int balanced_after = fork_balance(free0, owners0, cow0) &&
                         r1p6_snap(R1P6_SNAP_TABLE) == table0;
    if (!balanced_after) *residue += 1;
    *dma_retry = retry_ok && verify_ok && balanced && balanced_after;
    return *dma_unquiesced && *dma_retry;
}

static int manager_recovery_with_diagnostic(void) {
    int rc = prima_async_probe_manager_recovery();
    diagnostic("P6 manager callback=", rc);
    return rc;
}

/* Store/manager restart helpers reuse the existing async probe machinery in
 * this image. Audit snapshots must grow monotonically across the steps and
 * the sealed capability history must still verify afterwards. */
static void phase(const char *name);
static int r1p6_phase_restart(int *store_restart, int *manager_restart, int *audit_linear,
                              int *sealed_ok, int *residue) {
#ifdef PRIMA_ASYNC_PROBE
    long audit_before = r1p6_snap(R1P6_SNAP_AUDIT);
    long history_before = r1p6_snap(R1P6_SNAP_HISTORY);
    long sealed_before = r1p6_snap(R1P6_SNAP_SEALED);
    if (audit_before < 0 || history_before < 0) return 0;
    int fd = open("/tmp/r1-p6-async", O_CREAT | O_TRUNC | O_RDWR, 0600);
    if (fd < 0) return 0;
    if (write(fd, "abcdef", 6) != 6) return 0;
    int base_ok = 0, store_ok = 0, manager_ok = 0, monotonic = 1;
    long audit_prev = audit_before;

#define R1P6_ASYNC_STEP(expr) do { \
        phase("P6 step=" #expr "\n"); \
        int rc = (expr); if (rc != 0) { diagnostic("P6 async failure=", rc); goto done; } \
        long now = r1p6_snap(R1P6_SNAP_AUDIT); \
        if (now < audit_prev) monotonic = 0; \
        audit_prev = now; \
    } while (0)

    R1P6_ASYNC_STEP(prima_async_probe_open());
    R1P6_ASYNC_STEP(prima_async_probe_merged(fd));
    R1P6_ASYNC_STEP(prima_async_probe_full());
    R1P6_ASYNC_STEP(prima_async_probe_replay());
    R1P6_ASYNC_STEP(prima_async_probe_rewind());
    R1P6_ASYNC_STEP(prima_async_probe_reserved(fd));
    R1P6_ASYNC_STEP(prima_async_probe_cancel(fd));
    R1P6_ASYNC_STEP(prima_async_probe_fair(fd));
    R1P6_ASYNC_STEP(prima_async_probe_death(fd));
    R1P6_ASYNC_STEP(prima_async_probe_recovery());
    R1P6_ASYNC_STEP(prima_async_probe_recovery_controls());
    R1P6_ASYNC_STEP(prima_async_probe_recovery_reconnect());
    base_ok = 1;
#ifdef PRIMA_STORE_RESTART_PROBE
    R1P6_ASYNC_STEP(prima_async_probe_recovery_restart());
    store_ok = 1;
#endif
#ifdef PRIMA_MANAGER_RECOVERY_PROBE
    R1P6_ASYNC_STEP(dynamic_recovery(manager_recovery_with_diagnostic));
    manager_ok = 1;
#endif
done:
    {
        long audit_after = r1p6_snap(R1P6_SNAP_AUDIT);
        long history_after = r1p6_snap(R1P6_SNAP_HISTORY);
        long sealed_after = r1p6_snap(R1P6_SNAP_SEALED);
        long verified = r1p6_snap(R1P6_SNAP_VERIFIED);
        *store_restart = base_ok && store_ok;
        *manager_restart = base_ok && manager_ok;
        *audit_linear = monotonic && audit_after >= audit_before && history_after + sealed_after >= history_before + sealed_before;
        *sealed_ok = verified == 1 && sealed_after >= sealed_before;
        if (audit_after < audit_before || history_after + sealed_after < history_before + sealed_before ||
            verified != 1 || sealed_after < sealed_before)
            *residue += 1;
        return base_ok && store_ok && manager_ok && *audit_linear && *sealed_ok;
    }
#else
    (void)store_restart; (void)manager_restart; (void)audit_linear; (void)sealed_ok; (void)residue;
    return 0;
#endif
}

/* Supervisor restart budget exhausted: the probe signals the manager test
 * exit (mode 2), the supervisor crashes restarted managers until the budget
 * stops, and then waits for the probe's explicit ACK before finishing. */
static int r1p6_phase_budget(int recovered) {
#ifdef PRIMA_SUPERVISOR_BUDGET_PROBE
    /* The new manager authenticates the surviving client by recovery cookie.
     * Only the original manager still has a capacity-probe capability. */
    int sent = recovered ? prima_async_probe_recovered_budget_signal()
                         : prima_async_probe_supervisor_budget_signal();
    if (sent != 0) return 0;
    for (long spins = 0; spins < 20000000L; spins++) {
        if (r1p6_snap(R1P6_SNAP_BUDGET_STOPPED) == 1) return 1;
        (void)prima_native(8, 0, 0, 0, 0, 0, 0);
    }
#endif
    return 0;
}

static char *r1p6_out;
static long r1p6_out_len;
static void r1p6_put(const char *text) {
    while (*text && r1p6_out_len < 511) r1p6_out[r1p6_out_len++] = *text++;
}
static void r1p6_put_field(const char *name, long value) {
    char digits[24]; int at = 24;
    unsigned long magnitude = value < 0 ? (unsigned long)(-value) : (unsigned long)value;
    do { digits[--at] = (char)('0' + magnitude % 10); magnitude /= 10; } while (magnitude);
    if (value < 0) digits[--at] = '-';
    r1p6_put(name); r1p6_put("=");
    while (at < 24) { char one[2] = {digits[at++], 0}; r1p6_put(one); }
    r1p6_put(";");
}


static void phase(const char *name) {
    (void)r1p6_ctl(R1P6_CTL_EMIT, (long)name, (long)strlen(name), 0, 0);
}

int main(void) {
    long smp = r1p6_snap(R1P6_SNAP_SMP);
    long reserved = r1p6_snap(R1P6_SNAP_RESERVED);
    int reserve_ok = reserved == 16;
    int residue = 0;
    phase("P6 phase=w7\n");
    int w7 = r1p6_phase_w7(&residue);
    int quota_exhaust = 0, alloc_fail_rollback = 0, release_retry = 0;
    int pool_reclaimed = 0, slot_masks_clear = 0;
    phase("P6 phase=quota\n");
    int quota = r1p6_phase_quota(&quota_exhaust, &alloc_fail_rollback, &release_retry,
                                 &pool_reclaimed, &slot_masks_clear, &residue);
    long archive_refused = r1p6_ctl(R1P6_CTL_ARCHIVE_REFUSAL, 0, 0, 0, 0);
    int other_during_delay = 0;
    long worker_progress = 0;
    phase("P6 phase=tlb\n");
    int tlb = r1p6_phase_tlb(&other_during_delay, &worker_progress, &residue);
    int dma_unquiesced = 0, dma_retry = 0, premature_reuse = 0;
    phase("P6 phase=dma\n");
    int dma = r1p6_phase_dma(&dma_unquiesced, &dma_retry, &premature_reuse, &residue);
    int store_restart = 0, manager_restart = 0, audit_linear = 0, sealed_ok = 0;
    phase("P6 phase=restart\n");
    int restart = r1p6_phase_restart(&store_restart, &manager_restart, &audit_linear,
                                    &sealed_ok, &residue);
    phase("P6 phase=budget\n");
    int budget = r1p6_phase_budget(manager_restart);
    /* Sealed capability history verifies after the joint workload: the
     * archive keeps parent records usable for audit/derivation queries. */
    int archive_ok = sealed_ok && r1p6_snap(R1P6_SNAP_VERIFIED) == 1 &&
                     archive_refused == 1;
    /* Two consecutive full snapshots must agree (no in-flight mutation). */
    long s0[12], s1[12];
    for (int i = 0; i < 12; i++) s0[i] = r1p6_snap((long)i);
    for (int i = 0; i < 12; i++) s1[i] = r1p6_snap((long)i);
    int snapshot_stable = 1;
    for (int i = 0; i < 12; i++) if (s0[i] != s1[i]) snapshot_stable = 0;
    /* The W7 rollback path also exercises private exec segment staging marks;
     * quotas/pool balance above prove they did not leak across repeated use. */
    int staged_private = w7 && r1p6_snap(R1P6_SNAP_STAGED_PRIVATE) == 1;
    int balance_ok = r1p6_snap(R1P6_SNAP_CONSERVED) == 1 && w7 && quota && tlb && dma && restart && budget && residue == 0;
    int ok = (smp == 2 || smp == 4) && reserve_ok && w7 && quota_exhaust && alloc_fail_rollback &&
             release_retry && tlb && other_during_delay && dma_unquiesced && dma_retry &&
             restart && store_restart && manager_restart && audit_linear && budget &&
             balance_ok && worker_progress > 0 && pool_reclaimed && slot_masks_clear &&
             staged_private && archive_ok && snapshot_stable && residue == 0 &&
             premature_reuse == 0;
    char line[512];
    r1p6_out = line; r1p6_out_len = 0;
    r1p6_put(ok ? "R1P6|" : "R1P6FAIL|");
    r1p6_put_field("smp", smp);
    r1p6_put("domains=3;");
    r1p6_put_field("reserve_ok", reserve_ok);
    r1p6_put_field("w7_rollback", w7);
    r1p6_put("w7_repeat=4;");
    r1p6_put_field("alloc_fail_rollback", alloc_fail_rollback);
    r1p6_put_field("quota_exhaust", quota_exhaust);
    r1p6_put_field("release_retry", release_retry);
    r1p6_put_field("tlb_delay", tlb);
    r1p6_put_field("other_during_delay", other_during_delay);
    r1p6_put_field("premature_reuse", premature_reuse);
    r1p6_put_field("dma_unquiesced", dma_unquiesced);
    r1p6_put_field("dma_retry", dma_retry);
    r1p6_put_field("store_restart", store_restart);
    r1p6_put_field("manager_restart", manager_restart);
    r1p6_put_field("budget_fail_closed", budget);
    r1p6_put_field("audit_linear", audit_linear);
    r1p6_put_field("balance_ok", balance_ok);
    r1p6_put_field("residue", residue);
    r1p6_put_field("worker_progress", worker_progress);
    r1p6_put_field("pool_pages_reclaimed", pool_reclaimed);
    r1p6_put_field("slot_reuse_masks_clear", slot_masks_clear);
    r1p6_put_field("staged_subset_private", staged_private);
    r1p6_put_field("archive_full_fallback", archive_ok);
    r1p6_put_field("snapshot_stable", snapshot_stable);
    r1p6_put_field("ok", ok);
    r1p6_out[r1p6_out_len - 1] = '\n';
    /* Kernel EMIT copies at most 256 bytes per call; stream the witness in
     * chunks so the canonical line is not truncated. */
    for (long offset = 0; offset < r1p6_out_len; offset += 128) {
        long chunk = r1p6_out_len - offset;
        if (chunk > 128) chunk = 128;
        (void)r1p6_ctl(R1P6_CTL_EMIT, (long)(line + offset), chunk, 0, 0);
    }
    (void)r1p6_ctl(R1P6_CTL_BUDGET_ACK, 0, 0, 0, 0);
    for (;;) (void)prima_native(8, 0, 0, 0, 0, 0, 0);
}
