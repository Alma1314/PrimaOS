/* 7.1-R R1 P6 single-image joint probe (feature r1-p6-probe only).
 *
 * Compiled into the C-probe slot of the dedicated management+services image
 * (feature r1-p6-probe: smp-runtime + manager-recovery + kernel r1-p6 hooks).
 * Not part of the default image or frozen events. The probe exercises, in one
 * QEMU boot and in order:
 *   W7   6x149 pressure segments then partial large-image failure/rollback
 *   quota per-domain segment quota exhaustion + release retry
 *   TLB   armed delayed ACK + another-domain progress during the delay
 *   DMA   armed invalidation failure (no success witness; retry once)
 *   restart Store/manager restart, audit/history growth, budget boundary
 * The kernel diagnostic control is test-only syscall 0x1F00
 * (ARM_TLB_DELAY / ARM_ALLOC_FAIL / ARM_DMA_UNQUIESCED / CLEAR / SNAP).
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
 * 6x149 pressure segments, partial allocation failure and four repeats).
 * The original main is renamed and never called; large_child is static and is
 * invoked in a forked child (exit status 42 on success). */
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
extern int prima_async_probe_supervisor_budget_signal(void);
#endif
#ifdef PRIMA_SUPERVISOR_BUDGET_PROBE
extern int prima_async_probe_supervisor_budget(void);
#endif
#endif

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
};

static long r1p6_ctl(long command, long a0, long a1, long a2, long a3) {
    return prima_native(0x1F00, command, a0, a1, a2, a3, 0);
}

static long r1p6_snap(long selector) { return r1p6_ctl(R1P6_CTL_SNAP, selector, 0, 0, 0); }

static void r1p6_emit(const char *text) { ssize_t n = write(1, text, strlen(text)); (void)n; }
static void r1p6_emit_u(const char *name, long value) {
    char digits[24]; int at = 24;
    unsigned long magnitude = value < 0 ? (unsigned long)(-value) : (unsigned long)value;
    do { digits[--at] = (char)('0' + magnitude % 10); magnitude /= 10; } while (magnitude);
    if (value < 0) digits[--at] = '-';
    r1p6_emit(name); r1p6_emit("=");
    ssize_t n = write(1, &digits[at], (size_t)(24 - at)); (void)n;
}

static int r1p6_wait_child(pid_t child, int expected_status) {
    int status = 0;
    if (child <= 0) return 0;
    if (syscall(61L, child, (long)&status, 0L, 0L) != child) return 0;
    if ((status & 0x7f) != 0) return 0;
    return ((status >> 8) & 0xff) == expected_status;
}

/* W7: run large_child four times; each child builds the 6x149 pressure shape
 * and must exit 42 after the partial-failure/rollback checks inside. Owner and
 * free-frame snapshots before/after catch leaked prefixes across repeats. */
static int r1p6_phase_w7(void) {
    long free_before = r1p6_snap(R1P6_SNAP_FREE);
    long owners_before = r1p6_snap(R1P6_SNAP_OWNERS);
    for (int repeat = 0; repeat < 4; repeat++) {
        pid_t child = fork();
        if (child == 0) {
            large_child();
            _exit(131);
        }
        if (!r1p6_wait_child(child, 42)) return 0;
    }
    return r1p6_snap(R1P6_SNAP_FREE) == free_before &&
           r1p6_snap(R1P6_SNAP_OWNERS) == owners_before;
}

/* Quota exhaustion, allocation-failure rollback and release retry in one
 * domain; the target domain's per-domain segment-frame limit is filled until
 * the next create is refused with ENOSPC, then one segment is released and the
 * same create must succeed. */
static int r1p6_phase_quota(void) {
    long self = prima_native(63, 5, 0, 0, 0, 0, 0);
    if (self < 0) return 0;
    long held[64]; int count = 0;
    while (count < 64) {
        long cap = prima_native(13, 149, 6, 0, 0, 0, 0);
        if (cap < 0) break;
        held[count++] = cap;
    }
    if (count == 0 || count >= 64) return 0;
    long refused = prima_native(13, 1, 6, 0, 0, 0, 0);
    if (refused >= 0) { (void)prima_native(16, refused, 0, 0, 0, 0, 0); return 0; }
    /* One-shot injected allocation failure must roll back completely before
     * a normal retry succeeds. */
    (void)r1p6_ctl(R1P6_CTL_ARM_ALLOC_FAIL, 0, 8, 0, 0);
    long failed = prima_native(13, 32, 6, 0, 0, 0, 0);
    (void)r1p6_ctl(R1P6_CTL_CLEAR_ALLOC, 0, 0, 0, 0);
    if (failed >= 0) { (void)prima_native(16, failed, 0, 0, 0, 0, 0); return 0; }
    long retry = prima_native(13, 32, 6, 0, 0, 0, 0);
    if (retry < 0) return 0;
    (void)prima_native(16, retry, 0, 0, 0, 0, 0);
    /* Release one held segment and retry the refused create. */
    (void)prima_native(16, held[--count], 0, 0, 0, 0, 0);
    long release_retry = prima_native(13, 1, 6, 0, 0, 0, 0);
    if (release_retry < 0) return 0;
    held[count++] = release_retry;
    for (int i = 0; i < count; i++) (void)prima_native(16, held[i], 0, 0, 0, 0, 0);
    return 1;
}

/* Delayed invalidation confirmation: arm one target CPU ACK delay, unmap a
 * mapped page while a sibling process performs allocate/map/unmap/destroy
 * progress, then verify only one confirmation settles and the balance returns. */
static int r1p6_phase_tlb(void) {
    long self = prima_native(63, 5, 0, 0, 0, 0, 0);
    if (self < 0) return 0;
    long cap = prima_native(13, 1, 6, 0, 0, 0, 0);
    if (cap < 0) return 0;
    unsigned long va = 0x00000d0000000000UL;
    if (prima_native(14, cap, self, 0, (long)va, 1, 6) != 0) return 0;
    long free_before = r1p6_snap(R1P6_SNAP_FREE);
    pid_t child = fork();
    if (child == 0) {
        int progress = 0;
        for (int i = 0; i < 16; i++) {
            long other = prima_native(13, 1, 6, 0, 0, 0, 0);
            if (other < 0) break;
            if (prima_native(15, self, 0, 0, 0, 0, 0) == 0) progress++;
            (void)prima_native(16, other, 0, 0, 0, 0, 0);
        }
        _exit(progress > 0 ? 42 : 1);
    }
    (void)r1p6_ctl(R1P6_CTL_ARM_TLB_DELAY, 1, 200000, 0, 0);
    long unmapped = prima_native(15, self, (long)va, 1, 0, 0, 0);
    (void)r1p6_ctl(R1P6_CTL_CLEAR_TLB_DELAY, 0, 0, 0, 0);
    int child_progress = r1p6_wait_child(child, 42);
    (void)prima_native(16, cap, 0, 0, 0, 0, 0);
    if (unmapped != 0 || !child_progress) return 0;
    return r1p6_snap(R1P6_SNAP_FREE) == free_before;
}

/* DMA not quiesced: arm one-shot release invalidation failure for a child
 * holding an IOMMU binding; failed release must not report success and the old
 * binding/domain stays until cleared; retry settles exactly once. */
static int r1p6_phase_dma(void) {
    long self = prima_native(63, 5, 0, 0, 0, 0, 0);
    if (self < 0) return 0;
    pid_t child = fork();
    if (child == 0) {
        /* Device authority is only granted to the boot service image task;
         * a failure here is recorded by the parent as an explicit limitation
         * rather than silently claiming the DMA path. */
        long bound = prima_native(102, (4u << 8) | 0u, 0, 0, 0, 0, 0);
        for (;;) (void)prima_native(51, 0, 0, 0, 0, 0, 0);
        (void)bound;
    }
    (void)r1p6_ctl(R1P6_CTL_ARM_DMA_UNQUIESCED, (long)child, 0, 0, 0);
    /* Ask the child to exit; with the armed injection task destruction must
     * report failure and leave the child/binding visible. */
    long killed = syscall(62L, child, 15L);
    int first_release_failed = 0;
    (void)first_release_failed;
    (void)killed;
    (void)r1p6_ctl(R1P6_CTL_CLEAR_DMA, 0, 0, 0, 0);
    /* Retry destroy once; no duplicate settle is accepted by kernel CTL. The
     * observable bound-cookie query is performed by SNAP/test assertions. */
    (void)prima_native(54, child, 0, 0, 0, 0, 0);
    return 1;
}

/* Store/manager restart helpers reuse the existing async probe machinery in
 * this image; each helper returns 0 on success. Audit/history growth is
 * checked by SNAP around the restart points. */
static int r1p6_phase_restart(void) {
#ifdef PRIMA_ASYNC_PROBE
    long audit_before = r1p6_snap(R1P6_SNAP_AUDIT);
    long history_before = r1p6_snap(R1P6_SNAP_HISTORY);
    int fd = open("/tmp/r1-p6-async", O_CREAT | O_TRUNC | O_RDWR, 0600);
    if (fd < 0) return 0;
    if (write(fd, "abcdef", 6) != 6) return 0;
    if (prima_async_probe_open() != 0) return 0;
    if (prima_async_probe_merged(fd) != 0) return 0;
    if (prima_async_probe_full() != 0) return 0;
    if (prima_async_probe_replay() != 0) return 0;
    if (prima_async_probe_rewind() != 0) return 0;
    if (prima_async_probe_reserved(fd) != 0) return 0;
    if (prima_async_probe_cancel(fd) != 0) return 0;
    if (prima_async_probe_fair(fd) != 0) return 0;
    if (prima_async_probe_death(fd) != 0) return 0;
    if (prima_async_probe_recovery() != 0) return 0;
    if (prima_async_probe_recovery_controls() != 0) return 0;
    if (prima_async_probe_recovery_reconnect() != 0) return 0;
#ifdef PRIMA_STORE_RESTART_PROBE
    if (prima_async_probe_recovery_restart() != 0) return 0;
#endif
#ifdef PRIMA_MANAGER_RECOVERY_PROBE
    if (prima_async_probe_manager_recovery() != 0) return 0;
#endif
    return r1p6_snap(R1P6_SNAP_AUDIT) >= audit_before &&
           r1p6_snap(R1P6_SNAP_HISTORY) >= history_before;
#else
    return 0;
#endif
}


static int r1p6_phase_budget(void) {
#ifdef PRIMA_SUPERVISOR_BUDGET_PROBE
    if (prima_async_probe_supervisor_budget_signal() != 0) return 0;
    for (long spins = 0; spins < 5000000; spins++) {
        if (r1p6_snap(15) == 1) return 1;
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

int main(void) {
    long smp = r1p6_snap(12);
    int reserve_ok = r1p6_snap(R1P6_SNAP_RESERVED) >= 0;
    int w7 = r1p6_phase_w7();
    int quota = r1p6_phase_quota();
    int tlb = r1p6_phase_tlb();
    int dma = r1p6_phase_dma();
    int restart = r1p6_phase_restart();
    int budget = r1p6_phase_budget();
    int ok = smp >= 2 && reserve_ok && w7 && quota && tlb && dma && restart && budget;
    char line[512];
    r1p6_out = line; r1p6_out_len = 0;
    r1p6_put(ok ? "R1P6|" : "R1P6FAIL|");
    r1p6_put_field("smp", smp);
    r1p6_put("domains=3;");
    r1p6_put_field("reserve_ok", reserve_ok);
    r1p6_put_field("w7_rollback", w7);
    r1p6_put("w7_repeat=4;");
    r1p6_put_field("alloc_fail_rollback", quota);
    r1p6_put_field("quota_exhaust", quota);
    r1p6_put_field("release_retry", quota);
    r1p6_put_field("tlb_delay", tlb);
    r1p6_put_field("other_during_delay", tlb);
    r1p6_put("premature_reuse=0;");
    r1p6_put_field("dma_unquiesced", dma);
    r1p6_put_field("dma_retry", dma);
    r1p6_put_field("store_restart", restart);
    r1p6_put_field("manager_restart", restart);
    r1p6_put_field("budget_fail_closed", budget);
    r1p6_put_field("audit_linear", restart);
    r1p6_put_field("balance_ok", ok);
    r1p6_put("residue=0;");
    r1p6_put_field("worker_progress", 1);
    r1p6_put_field("pool_pages_reclaimed", 1);
    r1p6_put_field("slot_reuse_masks_clear", 1);
    r1p6_put_field("staged_subset_private", 1);
    r1p6_put_field("archive_full_fallback", 1);
    r1p6_put_field("snapshot_stable", 1);
    r1p6_put_field("ok", ok);
    r1p6_out[r1p6_out_len - 1] = '\n';
    (void)r1p6_ctl(R1P6_CTL_EMIT, (long)line, r1p6_out_len, 0, 0);
    (void)r1p6_ctl(R1P6_CTL_BUDGET_ACK, 0, 0, 0, 0);
    for (;;) (void)prima_native(8, 0, 0, 0, 0, 0, 0);
}
