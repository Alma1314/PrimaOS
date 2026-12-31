/* P3-3 acceptance probe for direct v2 sessions (V5 image only).
 *
 * Compiled under `PRIMA_ASYNC_PROBE` together with the adapter TU, so it can
 * drive the same session functions production clients use. It never runs in a
 * normal image. The probe prints no trace itself; `stage5_async.c` prints one
 * `S9ASYNC|case=...;status=...` line per call and a final `S9ASYNCDONE`.
 *
 * Each function returns 0 on success or a small positive case failure code.
 * The sequencing is deliberate: some cases reset the Store session, so they
 * abandon and re-open their own mapping before returning. */
#ifdef PRIMA_ASYNC_PROBE
extern int printf(const char *, ...);

static volatile unsigned char *prima_async_probe_control(void) {
    struct prima_session *session = prima_session_current();
    return (volatile unsigned char *)prima_async_address(session);
}

static volatile unsigned char *prima_async_probe_page(uint64_t ordinal) {
    struct prima_session *session = prima_session_current();
    return (volatile unsigned char *)(prima_async_address(session) +
        (1 + ordinal % PRIMA_ASYNC_CREDITS) * UINT64_C(4096));
}

/* One single-op batch page; the caller fills the payload or reads it back. */
static void prima_async_probe_batch(uint64_t ordinal, unsigned char op,
                                    unsigned char handle, uint64_t offset,
                                    unsigned long count) {
    volatile unsigned char *page = prima_async_probe_page(ordinal);
    for (unsigned i = 0; i < 4096; i++) page[i] = 0;
    page[0] = 'P'; page[1] = 'B'; page[2] = 'I'; page[3] = 'O'; page[4] = 1;
    prima_bulk_put(page + 8, ordinal + 1, 8);
    prima_bulk_put(page + 16, 1, 4);
    page[32] = op;
    page[33] = handle;
    prima_bulk_put(page + 40, offset, 8);
    prima_bulk_put(page + 48, count, 4);
    prima_bulk_put(page + 52, PRIMA_BULK_DATA, 4);
}

static void prima_async_probe_put(uint64_t ordinal, const char *bytes,
                                  unsigned long count) {
    volatile unsigned char *page = prima_async_probe_page(ordinal);
    for (unsigned long i = 0; i < count; i++)
        page[PRIMA_BULK_DATA + i] = (unsigned char)bytes[i];
    __asm__ volatile("" ::: "memory");
}

static void prima_async_probe_set_tail(uint64_t tail) {
    prima_bulk_put(prima_async_probe_control() + PRIMA_ASYNC_TAIL_OFFSET, tail, 8);
    __asm__ volatile("" ::: "memory");
}

static long prima_async_probe_doorbell(uint64_t tail) {
    struct prima_session *session = prima_session_current();
    uint64_t payload = PRIMA_ASYNC_DOORBELL |
        ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
         << PRIMA_ASYNC_GENERATION_SHIFT) |
        (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT) |
        (uint64_t)(uint32_t)tail;
    return prima_session_send(payload);
}

static long prima_async_probe_cancel_at(uint64_t ordinal) {
    struct prima_session *session = prima_session_current();
    uint64_t payload = PRIMA_ASYNC_CANCEL |
        ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
         << PRIMA_ASYNC_GENERATION_SHIFT) |
        (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT) |
        (uint64_t)(uint32_t)ordinal;
    return prima_session_send(payload);
}

/* 1 = ACK arrived (status in *ack), 2 = COMPLETE moved head past `ordinal`,
 * negative = transport error. */
static int prima_async_probe_wait(uint64_t ordinal, int *ack) {
    struct prima_session *session = prima_session_current();
    volatile unsigned char *control = prima_async_probe_control();
    uint64_t slot = prima_async_slot(session);
    for (;;) {
        uint64_t out[5] = {0};
        long raw = prima_receive_meta(out, 0, 0);
        if (raw < 0) return (int)raw;
        for (unsigned i = 0; i < out[2] && i < 2; i++)
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
        if (out[3] != session->store_cookie) continue;
        uint64_t tag = (uint64_t)raw >> 48;
        if (tag == (PRIMA_ASYNC_ACK >> 48)) {
            *ack = (int)((uint64_t)raw & 0xff);
            return 1;
        }
        if (tag != (PRIMA_ASYNC_COMPLETE >> 48)) continue;
        if ((((uint64_t)raw >> PRIMA_ASYNC_SLOT_SHIFT) &
             PRIMA_ASYNC_SLOT_MASK) != slot) continue;
        if (prima_bulk_get64(control + PRIMA_ASYNC_HEAD_OFFSET) > ordinal) {
#ifdef PRIMA_JOINT_PROBE
            if (ordinal == 5 && out[2] == 0 && (uint32_t)raw == 6) {
                /* Retain only the pre-restart completion. After the window-5
                 * restart the replacement Store publishes head from 0 and the
                 * client's bounded zero-page skip re-drives ordinal 5 with the
                 * same client sequence (6), so the Store synthesizes a skip
                 * completion that is payload-identical to the retained old
                 * reply. Overwriting it would make the step-5 sender check
                 * compare the replay against the replacement Store itself. */
                if (!joint_sender) {
                    joint_complete = raw;
                    joint_sender = out[3];
                }
            }
#endif
            return 2;
        }
    }
}

static int prima_async_probe_file(int fd, unsigned char *handle) {
    int file = 0;
    prima_fd_lock_take();
    struct prima_fd_entry *entry = prima_fd_entry(fd);
    if (entry && entry->kind == PRIMA_FD_FILE) {
        file = 1;
        *handle = entry->object;
    }
    prima_fd_lock_give();
    return file;
}

/* The data path already opened a session for the initial fixture write; this
 * confirms the mapping and the Store-written header (tail/head have advanced,
 * so only the fixed fields are checked). */
int prima_async_probe_open(void) {
    if (prima_async_open() < 0) return 1;
    struct prima_session *session = prima_session_current();
    if (!session || !session->async_cap) return 2;
    const volatile unsigned char *page =
        (const volatile unsigned char *)prima_async_address(session);
    if (page[0] != 'P' || page[1] != 'B' || page[2] != 'Q' || page[3] != '2' ||
        page[4] != 2 || page[5] != PRIMA_ASYNC_CREDITS || page[6] || page[7])
        return 3;
    for (unsigned i = 32; i < PRIMA_ASYNC_HEADER_BYTES; i++)
        if (page[i]) return 3;
    return 0;
}

/* Two published batches with one doorbell: the Store reports both through a
 * single merged COMPLETE and executes them in FIFO order. */
int prima_async_probe_merged(int fd) {
    unsigned char handle = 0;
    if (!prima_async_probe_file(fd, &handle)) return 1;
    struct prima_session *session = prima_session_current();
    uint64_t first = session->async_tail;
    prima_async_probe_batch(first, PRIMA_FILE_OP_WRITE_AT, handle, 0, 5);
    prima_async_probe_put(first, "async", 5);
    prima_async_probe_batch(first + 1, PRIMA_FILE_OP_READ_AT, handle, 0, 5);
    prima_async_probe_set_tail(first + 2);
    if (prima_async_probe_doorbell(first + 2) < 0) return 2;
    int ack = -1;
    if (prima_async_probe_wait(first + 1, &ack) != 2) return 3;
    volatile unsigned char *write_page = prima_async_probe_page(first);
    volatile unsigned char *read_page = prima_async_probe_page(first + 1);
    if (prima_bulk_get(write_page + 56) || prima_bulk_get(write_page + 60) != 5)
        return 4;
    if (prima_bulk_get(read_page + 56) || prima_bulk_get(read_page + 60) != 5)
        return 5;
    for (unsigned i = 0; i < 5; i++)
        if (read_page[PRIMA_BULK_DATA + i] != (unsigned char)"async"[i])
            return 6;
    session->async_tail = first + 2;
    return 0;
}

/* A tail beyond the credit window is refused with EAGAIN and leaves the
 * session usable; the control tail is restored for the next publish. */
int prima_async_probe_full(void) {
    struct prima_session *session = prima_session_current();
    uint64_t tail = session->async_tail;
    prima_async_probe_set_tail(tail + PRIMA_ASYNC_CREDITS + 1);
    if (prima_async_probe_doorbell(tail + PRIMA_ASYNC_CREDITS + 1) < 0)
        return 1;
    int ack = -1;
    if (prima_async_probe_wait(tail, &ack) != 1 || ack != PRIMA_ERRNO_EAGAIN)
        return 2;
    prima_async_probe_set_tail(tail);
    return 0;
}

/* A replayed doorbell publishes nothing; the follow-up CANCEL of the same
 * ordinal must report Missing (EINVAL) instead of completing work twice. */
int prima_async_probe_replay(void) {
    struct prima_session *session = prima_session_current();
    uint64_t tail = session->async_tail;
    if (prima_async_probe_doorbell(tail) < 0) return 1;
    if (prima_async_probe_cancel_at(tail) < 0) return 2;
    int ack = -1;
    if (prima_async_probe_wait(tail, &ack) != 1 || ack != PRIMA_ERRNO_EINVAL)
        return 3;
    return 0;
}

/* A backwards tail is a protocol violation: the Store resets the session with
 * EACCES, and the probe abandons and re-opens so later cases start clean. */
int prima_async_probe_rewind(void) {
    struct prima_session *session = prima_session_current();
    uint64_t tail = session->async_tail;
    if (tail == 0) return 1;
    prima_async_probe_set_tail(tail - 1);
    if (prima_async_probe_doorbell(tail - 1) < 0) return 2;
    int ack = -1;
    if (prima_async_probe_wait(tail, &ack) != 1 || ack != PRIMA_ERRNO_EACCES)
        return 3;
    prima_async_abandon(session);
    session->async_tail = 0;
    if (prima_async_open() < 0) return 4;
    return 0;
}

/* Non-zero reserved header bytes fail validation with EACCES and reset the
 * session; no batch is executed. Re-open for the cancel case. */
int prima_async_probe_reserved(int fd) {
    unsigned char handle = 0;
    if (!prima_async_probe_file(fd, &handle)) return 1;
    struct prima_session *session = prima_session_current();
    uint64_t ordinal = session->async_tail;
    prima_async_probe_control()[32] = 1;
    prima_async_probe_batch(ordinal, PRIMA_FILE_OP_WRITE_AT, handle, 0, 4);
    prima_async_probe_put(ordinal, "BAD!", 4);
    prima_async_probe_set_tail(ordinal + 1);
    if (prima_async_probe_doorbell(ordinal + 1) < 0) return 2;
    int ack = -1;
    if (prima_async_probe_wait(ordinal, &ack) != 1 || ack != PRIMA_ERRNO_EACCES)
        return 3;
    prima_async_probe_control()[32] = 0;
    prima_async_abandon(session);
    session->async_tail = 0;
    if (prima_async_open() < 0) return 4;
    return 0;
}

/* Cancel a published but un-doorbelled batch: the Store drains it as
 * ECANCELED without executing the write, and a second cancel is Missing. */
int prima_async_probe_cancel(int fd) {
    unsigned char handle = 0;
    if (!prima_async_probe_file(fd, &handle)) return 1;
    struct prima_session *session = prima_session_current();
    uint64_t ordinal = session->async_tail;
    prima_async_probe_batch(ordinal, PRIMA_FILE_OP_WRITE_AT, handle, 0, 4);
    prima_async_probe_put(ordinal, "ZZZZ", 4);
    prima_async_probe_set_tail(ordinal + 1);
    if (prima_async_probe_cancel_at(ordinal) < 0) return 2;
    int ack = -1;
    if (prima_async_probe_wait(ordinal, &ack) != 1 || ack != 0) return 3;
    if (prima_async_probe_wait(ordinal, &ack) != 2) return 4;
    if (prima_bulk_get(prima_async_probe_page(ordinal) + 56) != PRIMA_ERRNO_ECANCELED)
        return 5;
    /* The cancelled write must not be visible: merged() left "async". */
    uint64_t read_ordinal = ordinal + 1;
    prima_async_probe_batch(read_ordinal, PRIMA_FILE_OP_READ_AT, handle, 0, 4);
    prima_async_probe_set_tail(read_ordinal + 1);
    if (prima_async_probe_doorbell(read_ordinal + 1) < 0) return 6;
    if (prima_async_probe_wait(read_ordinal, &ack) != 2) return 7;
    volatile unsigned char *page = prima_async_probe_page(read_ordinal);
    if (prima_bulk_get(page + 56) || prima_bulk_get(page + 60) != 4) return 8;
    for (unsigned i = 0; i < 4; i++)
        if (page[PRIMA_BULK_DATA + i] != (unsigned char)"asyn"[i]) return 9;
    session->async_tail = read_ordinal + 1;
    if (prima_async_probe_cancel_at(session->async_tail) < 0) return 10;
    if (prima_async_probe_wait(read_ordinal, &ack) != 1 ||
        ack != PRIMA_ERRNO_EINVAL)
        return 11;
    return 0;
}

int prima_async_probe_close(void) {
    long result = prima_async_close_owned();
    return result < 0 ? 1 : 0;
}

/* ---------- concurrent sessions: fairness and one-sided death ---------- */

#include <pthread.h>

static volatile int prima_async_probe_barrier;
static volatile int prima_async_probe_peer_result;
static volatile int prima_async_probe_death_ready;
static volatile int prima_async_probe_peer_slot;

static void prima_async_probe_spin(volatile int *value, int want) {
    while (__atomic_load_n(value, __ATOMIC_ACQUIRE) != want)
        (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
}

/* Each Task owns its own direct session; publish two batches without a
 * doorbell so the caller can order the doorbells at a barrier. */
static int prima_async_probe_publish_two(int fd, uint64_t offset,
                                         const char *tag, uint64_t *first) {
    unsigned char handle = 0;
    if (!prima_async_probe_file(fd, &handle)) return 1;
    if (prima_async_open() < 0) return 2;
    struct prima_session *session = prima_session_current();
    *first = session->async_tail;
    for (unsigned i = 0; i < 2; i++) {
        prima_async_probe_batch(*first + i, PRIMA_FILE_OP_WRITE_AT, handle,
                                offset + i, 1);
        prima_async_probe_put(*first + i, tag, 1);
    }
    prima_async_probe_set_tail(*first + 2);
    return 0;
}

static void *prima_async_probe_fair_thread(void *arg) {
    int fd = (int)(long)arg;
    uint64_t first = 0;
    int result = prima_async_probe_publish_two(fd, 0x100, "T", &first);
    if (result) {
        /* Publish failure before releasing the peer. No doorbell is valid
         * for this session when publication failed. */
        prima_async_probe_peer_slot = -1;
        prima_async_probe_peer_result = result;
        __atomic_add_fetch(&prima_async_probe_barrier, 1, __ATOMIC_ACQ_REL);
        return 0;
    }
    {
        prima_async_probe_peer_slot =
            (int)prima_async_slot(prima_session_current());
        __atomic_add_fetch(&prima_async_probe_barrier, 1, __ATOMIC_ACQ_REL);
        prima_async_probe_spin(&prima_async_probe_barrier, 2);
        struct prima_session *session = prima_session_current();
        int ack = -1;
        int waited;
        if (prima_async_probe_doorbell(first + 2) < 0) result = 3;
        else if ((waited = prima_async_probe_wait(first + 1, &ack)) != 2)
            result = waited == 1 ? 20 + (ack & 0x7f) : 100;
        else for (unsigned i = 0; i < 2; i++)
            if (prima_bulk_get(prima_async_probe_page(first + i) + 56))
                result = 5;
    }
    prima_async_probe_peer_result = result;
    return 0;
}

/* Both sessions publish two batches, then doorbell together. Each must see
 * its own merged completion; neither may starve the other. */
int prima_async_probe_fair(int fd) {
    __atomic_store_n(&prima_async_probe_barrier, 0, __ATOMIC_RELEASE);
    __atomic_store_n(&prima_async_probe_peer_result, 0, __ATOMIC_RELEASE);
    uint64_t first = 0;
    int result = prima_async_probe_publish_two(fd, 0x200, "M", &first);
    if (result) return 1;
    struct prima_session *session = prima_session_current();
    pthread_t thread;
    if (pthread_create(&thread, 0, prima_async_probe_fair_thread,
                       (void *)(long)fd) != 0)
        return 2;
    __atomic_add_fetch(&prima_async_probe_barrier, 1, __ATOMIC_ACQ_REL);
    prima_async_probe_spin(&prima_async_probe_barrier, 2);
    if (prima_async_probe_peer_slot < 0) {
        pthread_join(thread, 0);
        return prima_async_probe_peer_result;
    }
    if (prima_async_probe_peer_slot == (int)prima_async_slot(session)) {
        pthread_join(thread, 0);
        return 60;
    }
    int ack = -1;
    int waited;
    if (prima_async_probe_doorbell(first + 2) < 0) result = 3;
    else if ((waited = prima_async_probe_wait(first + 1, &ack)) != 2)
        result = waited == 1 ? 20 + (ack & 0x7f) : 100;
    else for (unsigned i = 0; i < 2; i++)
        if (prima_bulk_get(prima_async_probe_page(first + i) + 56))
            result = 5;
    session->async_tail = first + 2;
    pthread_join(thread, 0);
    if (result) return result;
    return prima_async_probe_peer_result;
}

static void *prima_async_probe_death_thread(void *arg) {
    int fd = (int)(long)arg;
    uint64_t first = 0;
    int result = prima_async_probe_publish_two(fd, 0x300, "D", &first);
    if (!result) {
        if (prima_async_probe_doorbell(first + 2) < 0) result = 3;
    }
    prima_async_probe_peer_result = result;
    __atomic_store_n(&prima_async_probe_death_ready, 1, __ATOMIC_RELEASE);
    return 0;
}

/* One Task publishes and exits without waiting; the live session must still
 * make progress and complete its own batches. */
int prima_async_probe_death(int fd) {
    __atomic_store_n(&prima_async_probe_death_ready, 0, __ATOMIC_RELEASE);
    __atomic_store_n(&prima_async_probe_peer_result, 0, __ATOMIC_RELEASE);
    pthread_t thread;
    if (pthread_create(&thread, 0, prima_async_probe_death_thread,
                       (void *)(long)fd) != 0)
        return 1;
    uint64_t first = 0;
    int result = prima_async_probe_publish_two(fd, 0x400, "L", &first);
    if (result) {
        pthread_join(thread, 0);
        return 2;
    }
    struct prima_session *session = prima_session_current();
    int ack = -1;
    int waited;
    if (prima_async_probe_doorbell(first + 2) < 0) result = 3;
    else if ((waited = prima_async_probe_wait(first + 1, &ack)) != 2)
        result = waited == 1 ? 20 + (ack & 0x7f) : 100;
    else for (unsigned i = 0; i < 2; i++)
        if (prima_bulk_get(prima_async_probe_page(first + i) + 56))
            result = 5;
    pthread_join(thread, 0);
    if (result) return result;
    return prima_async_probe_peer_result;
}

/* DG-5: open an opt-in recovery session, run an exclusive create, close and
 * reopen (new generation, same Task cookie), then resubmit the same page with
 * the same ordinal. The Store must return the recorded completion page; an
 * actual second execution would fail with EEXIST. */
static void prima_async_probe_recovery_page(const char *path, unsigned len) {
    volatile unsigned char *page = prima_async_probe_page(0);
    for (unsigned i = 0; i < 4096; i++) page[i] = 0;
    page[0] = 'P'; page[1] = 'B'; page[2] = 'I'; page[3] = 'O'; page[4] = 1;
    prima_bulk_put(page + 8, 1, 8);
    prima_bulk_put(page + 16, 1, 4);
    page[32] = 3; /* bulk Request::OPEN */
    page[33] = 0xff; /* DIRFD_ROOT */
    prima_bulk_put(page + 40, 1 | 4 | 8, 8); /* write|create|exclusive */
    prima_bulk_put(page + 48, len, 4);
    prima_bulk_put(page + 52, PRIMA_BULK_DATA, 4);
    for (unsigned i = 0; i < len; i++)
        page[PRIMA_BULK_DATA + i] = (unsigned char)path[i];
    __asm__ volatile("" ::: "memory");
}

static int prima_async_probe_control_status(uint64_t payload, uint64_t expected) {
    if (prima_session_send(payload) < 0) return 2;
    long raw = prima_session_receive(PRIMA_ASYNC_ACK);
    if (raw < 0) return 3;
    return ((uint64_t)raw & 0xff) == expected ? 0 : 4;
}

static int prima_async_probe_query_status(uint64_t seq, uint64_t expected) {
    struct prima_session *session = prima_session_current();
    if (!session || !session->async_cap) return 1;
    uint64_t payload = PRIMA_ASYNC_QUERY |
        ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
         << PRIMA_ASYNC_GENERATION_SHIFT) |
        (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT) |
        (uint64_t)(uint32_t)seq;
    int status = prima_async_probe_control_status(payload, expected);
    if (status) return status;
    if (expected == PRIMA_QUERY_COMPLETE) {
        volatile unsigned char *page = prima_async_probe_page(0);
        if (prima_bulk_get(page + 56) != 0) return 5;
    }
    return 0;
}

int prima_async_probe_recovery(void) {
    const char *path = "/tmp/recdedup";
    unsigned len = 13;
    if (prima_async_close_owned() < 0) return 1;
    if (prima_async_open_recovery() < 0) return 2;
    prima_async_probe_recovery_page(path, len);
    prima_async_probe_set_tail(1);
    if (prima_async_probe_doorbell(1) < 0) return 3;
    int ack = -1;
    if (prima_async_probe_wait(0, &ack) != 2) return 4;
    volatile unsigned char *page = prima_async_probe_page(0);
    if (prima_bulk_get(page + 56) != 0) return 5;
    uint64_t first_fd = prima_bulk_get(page + 60);
    if (first_fd < PRIMA_FILE_FIRST_FD) return 6;

    if (prima_async_close_owned() < 0) return 7;
    if (prima_async_open_recovery() < 0) return 8;
    prima_async_probe_recovery_page(path, len);
    prima_async_probe_set_tail(1);
    if (prima_async_probe_doorbell(1) < 0) return 9;
    if (prima_async_probe_wait(0, &ack) != 2) return 10;
    page = prima_async_probe_page(0);
    if (prima_bulk_get(page + 56) != 0) return 11; /* duplicate must not re-run */
    if (prima_bulk_get(page + 60) != first_fd) return 12;
    int query = prima_async_probe_query_status(1, PRIMA_QUERY_COMPLETE);
    if (query) return 20 + query;
    query = prima_async_probe_query_status(2, PRIMA_QUERY_NOT_FOUND);
    if (query) return 30 + query;
    if (prima_async_close_owned() < 0) return 13;
    return 0;
}

int prima_async_probe_recovery_controls(void) {
    if (prima_async_open_recovery() < 0) return 1;
    struct prima_session *session = prima_session_current();
    uint64_t route =
        ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
         << PRIMA_ASYNC_GENERATION_SHIFT) |
        (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT);
    if (prima_async_close_owned() < 0) return 2;
    /* A closed session must not query the retired mapping or retire results. */
    if (prima_async_probe_control_status(PRIMA_ASYNC_QUERY | route | 1,
                                         PRIMA_ERRNO_EACCES)) return 41;
    if (prima_async_probe_control_status(PRIMA_ASYNC_CONFIRM | route | 2,
                                         PRIMA_ERRNO_EACCES)) return 42;
    if (prima_async_open() < 0) return 43;
    /* An ordinary session cannot use the opt-in recovery control plane. */
    int query = prima_async_probe_query_status(1, PRIMA_ERRNO_EACCES);
    if (query) return 44;
    route = ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
             << PRIMA_ASYNC_GENERATION_SHIFT) |
            (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT);
    if (prima_async_probe_control_status(PRIMA_ASYNC_CONFIRM | route | 2,
                                         PRIMA_ERRNO_EACCES)) return 45;
    if (prima_async_close_owned() < 0) return 46;
    if (prima_async_open_recovery() < 0) return 47;
    /* Even the reset generation cannot revive recovery access. */
    prima_async_probe_control()[6] = 1;
    if (prima_async_probe_doorbell(0) < 0) return 48;
    int ack = -1;
    if (prima_async_probe_wait(0, &ack) != 1 || ack != PRIMA_ERRNO_EACCES)
        return 49;
    route = ((prima_bulk_get64(prima_async_probe_control() +
                PRIMA_ASYNC_GENERATION_OFFSET) & PRIMA_ASYNC_GENERATION_MASK)
             << PRIMA_ASYNC_GENERATION_SHIFT) |
            (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT);
    if (prima_async_probe_control_status(PRIMA_ASYNC_QUERY | route | 1,
                                         PRIMA_ERRNO_EACCES)) return 50;
    if (prima_async_probe_control_status(PRIMA_ASYNC_CONFIRM | route | 2,
                                         PRIMA_ERRNO_EACCES)) return 51;
    if (prima_async_close_owned() < 0) return 52;
    return 0;
}

/* Fill one bulk OPEN page at an arbitrary ordinal; client_seq is ordinal+1. */
static void prima_async_probe_recovery_page_at(uint64_t ordinal, const char *path,
                                               unsigned len) {
    volatile unsigned char *page = prima_async_probe_page(ordinal);
    for (unsigned i = 0; i < 4096; i++) page[i] = 0;
    page[0] = 'P'; page[1] = 'B'; page[2] = 'I'; page[3] = 'O'; page[4] = 1;
    prima_bulk_put(page + 8, ordinal + 1, 8);
    prima_bulk_put(page + 16, 1, 4);
    page[32] = 3; /* bulk Request::OPEN */
    page[33] = 0xff; /* DIRFD_ROOT */
    prima_bulk_put(page + 40, 1 | 4 | 8, 8); /* write|create|exclusive */
    prima_bulk_put(page + 48, len, 4);
    prima_bulk_put(page + 52, PRIMA_BULK_DATA, 4);
    for (unsigned i = 0; i < len; i++)
        page[PRIMA_BULK_DATA + i] = (unsigned char)path[i];
    __asm__ volatile("" ::: "memory");
}

/* DG-5 reconnect: use a dedicated sequence block (client_seq 3/4) that the
 * earlier `recovery` case (seq 1/2) never completes, CONFIRM watermark=4 to
 * retire it from the live request table, reconnect with the same Task cookie
 * (new generation), then verify the acknowledged sequence is NOT_FOUND and
 * continue at the next sequence.
 *
 * Scope: this exercises the Store control plane while the service process is
 * alive. It does NOT reopen the WAL (`store_wal_open` runs only at mount), so
 * it cannot distinguish durable `KIND_ACK` from in-memory retirement; WAL
 * persistence is proven by the host attach/open tests instead.
 *
 * The bulk window is `CREDITS == 4` pages and head restarts at 0 on reopen, so
 * `tail - head > 4` is EAGAIN and any ordinal >= 4 would wrap onto the page of
 * an earlier ordinal (which is executed first and overwrites it). A high jump
 * such as ordinal 100/tail 101 is therefore invalid; ordinals 2 and 3 are the
 * largest safe dedicated slots. */
int prima_async_probe_recovery_reconnect(void) {
    const char *first_path = "/tmp/recconn";   /* len 12 */
    const char *second_path = "/tmp/recconn2"; /* len 13 */
    if (prima_async_close_owned() < 0) return 1;
    if (prima_async_open_recovery() < 0) return 2;
    /* client_seq 3 = ordinal 2; ordinals 0/1 stay empty and are rejected as
     * invalid batches before any side effect. */
    prima_async_probe_recovery_page_at(2, first_path, 12);
    prima_async_probe_set_tail(3);
    if (prima_async_probe_doorbell(3) < 0) return 3;
    int ack = -1;
    if (prima_async_probe_wait(2, &ack) != 2) return 4;
    if (prima_bulk_get(prima_async_probe_page(2) + 56) != 0) return 5;

    struct prima_session *session = prima_session_current();
    uint64_t route =
        ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
         << PRIMA_ASYNC_GENERATION_SHIFT) |
        (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT);
    /* Persist the acknowledgement (next sequence = 4) while active. */
    if (prima_async_probe_control_status(PRIMA_ASYNC_CONFIRM | route | 4, 0))
        return 6;

    if (prima_async_close_owned() < 0) return 7;
    if (prima_async_open_recovery() < 0) return 8;
    /* Retired in the live request table: the query must report NOT_FOUND. */
    if (prima_async_probe_query_status(3, PRIMA_QUERY_NOT_FOUND)) return 9;

    /* Continue above the watermark: client_seq 4 = ordinal 3, so tail=4.
     * tail - head == CREDITS is still accepted; earlier ordinals are empty. */
    prima_async_probe_recovery_page_at(3, second_path, 13);
    prima_async_probe_set_tail(4);
    if (prima_async_probe_doorbell(4) < 0) return 10;
    if (prima_async_probe_wait(3, &ack) != 2) return 11;
    if (prima_bulk_get(prima_async_probe_page(3) + 56) != 0) return 12;
    if (prima_async_close_owned() < 0) return 13;
    return 0;
}

#ifdef PRIMA_STORE_RESTART_PROBE
#include <fcntl.h>
#include <unistd.h>

static void prima_async_probe_zero_page(uint64_t ordinal) {
    volatile unsigned char *page = prima_async_probe_page(ordinal);
    for (unsigned i = 0; i < 4096; i++) page[i] = 0;
    __asm__ volatile("" ::: "memory");
}

/* Probe-only reconnect after a Store process replacement: drop every local
 * token of the dead instance before re-registering the same Task cookie. */
static void prima_async_probe_forget_store(void) {
    struct prima_session *session = prima_session_current();
    if (!session) return;
    if (session->async_cap) {
        (void)prima_raw(PRIMA_SYS_MEMSEG_UNMAP, session->self_cap,
                        prima_async_address(session), PRIMA_ASYNC_PAGES, 0, 0, 0);
        (void)prima_raw(PRIMA_SYS_CAP_DROP, session->async_cap, 0, 0, 0, 0, 0);
    }
    if (session->store_cap)
        (void)prima_raw(PRIMA_SYS_CAP_DROP, session->store_cap, 0, 0, 0, 0, 0);
    session->cookie = 0;
    session->store_cookie = 0;
    session->store_cap = 0;
    session->async_cap = 0;
    session->async_generation = 0;
    session->async_tail = 0;
    session->async_desync = 0;
}

static int prima_async_probe_wait_restart_ack(void) {
    uint64_t manager_cookie =
        (uint64_t)prima_raw(PRIMA_SYS_TASK_INFO, 4, (long)prima_ctx.send_cap,
                            0, 0, 0, 0);
    for (;;) {
        uint64_t out[5] = {0};
        long raw = prima_receive_meta(out, 0, 0);
        if (raw < 0) return 1;
        for (unsigned i = 0; i < out[2] && i < 2; i++)
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
        if (((uint64_t)raw >> 48) == (PRIMA_RECOVERY_RESTART >> 48) &&
            out[3] == manager_cookie) {
            uint64_t status = (uint64_t)raw & 0xff;
            if (status == 1) return 0;
            if (status != 0) return 2;
        }
    }
}

static long prima_async_probe_reopen_recovery(void) {
    for (unsigned attempt = 0; attempt < 4000; attempt++) {
        prima_async_probe_forget_store();
        long opened = prima_async_open_recovery();
        if (opened == 0) return 0;
        if (opened != -PRIMA_ERRNO_ENOENT && opened != -PRIMA_ERRNO_EAGAIN &&
            opened != -PRIMA_ERRNO_ESTALE)
            return opened;
        for (unsigned spin = 0; spin < 64; spin++)
            (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
    }
    return -PRIMA_ERRNO_EAGAIN;
}

static void prima_async_probe_write_page_at(uint64_t ordinal, unsigned char fd,
                                            uint64_t offset, const char *bytes,
                                            unsigned len) {
    volatile unsigned char *page = prima_async_probe_page(ordinal);
    for (unsigned i = 0; i < 4096; i++) page[i] = 0;
    page[0] = 'P'; page[1] = 'B'; page[2] = 'I'; page[3] = 'O'; page[4] = 1;
    prima_bulk_put(page + 8, ordinal + 1, 8);
    prima_bulk_put(page + 16, 1, 4);
    page[32] = 8; /* PRIMA_FILE_OP_WRITE_AT */
    page[33] = fd;
    prima_bulk_put(page + 40, offset, 8);
    prima_bulk_put(page + 48, len, 4);
    prima_bulk_put(page + 52, PRIMA_BULK_DATA, 4);
    for (unsigned i = 0; i < len; i++)
        page[PRIMA_BULK_DATA + i] = (unsigned char)bytes[i];
    __asm__ volatile("" ::: "memory");
}

static void prima_async_probe_open_page_at(uint64_t ordinal, const char *path,
                                           unsigned len, uint64_t flags) {
    volatile unsigned char *page = prima_async_probe_page(ordinal);
    for (unsigned i = 0; i < 4096; i++) page[i] = 0;
    page[0] = 'P'; page[1] = 'B'; page[2] = 'I'; page[3] = 'O'; page[4] = 1;
    prima_bulk_put(page + 8, ordinal + 1, 8);
    prima_bulk_put(page + 16, 1, 4);
    page[32] = 3; /* PRIMA_FILE_OP_OPEN */
    page[33] = 0xff; /* DIRFD_ROOT */
    prima_bulk_put(page + 40, flags, 8);
    prima_bulk_put(page + 48, len, 4);
    prima_bulk_put(page + 52, PRIMA_BULK_DATA, 4);
    for (unsigned i = 0; i < len; i++)
        page[PRIMA_BULK_DATA + i] = (unsigned char)path[i];
    __asm__ volatile("" ::: "memory");
}

static void prima_async_probe_read_page_at(uint64_t ordinal, unsigned char fd,
                                           uint64_t offset, unsigned len) {
    volatile unsigned char *page = prima_async_probe_page(ordinal);
    for (unsigned i = 0; i < 4096; i++) page[i] = 0;
    page[0] = 'P'; page[1] = 'B'; page[2] = 'I'; page[3] = 'O'; page[4] = 1;
    prima_bulk_put(page + 8, ordinal + 1, 8);
    prima_bulk_put(page + 16, 1, 4);
    page[32] = 7; /* PRIMA_FILE_OP_READ_AT */
    page[33] = fd;
    prima_bulk_put(page + 40, offset, 8);
    prima_bulk_put(page + 48, len, 4);
    prima_bulk_put(page + 52, PRIMA_BULK_DATA, 4);
    __asm__ volatile("" ::: "memory");
}

/* DG-5-4e: real Store process replacement.
 *
 * The probe (authorized test client) writes a file through the sync path,
 * asks the manager to destroy the Store task and recreate it with the same
 * persistent segment, then reconnects with the same Task cookie:
 *  - the acknowledged seq 3 is still NOT_FOUND (persisted Ack),
 *  - seq 4's recorded completion is still COMPLETE (WAL replay),
 *  - resubmitting seq 4 with OPEN reports ESTALE, not a second execution,
 *  - the old fd number from the old instance does not resolve to a live OFD,
 *  - a new sequence opens a new file and the sync file content survived. */
int prima_async_probe_recovery_restart(void) {
    if (prima_async_close_owned() < 0) return 1;
    prima_async_probe_forget_store();

    int wfd = open("/tmp/restart-persist", O_CREAT | O_WRONLY | O_TRUNC, 0600);
    if (wfd < 0) return 2;
    if (write(wfd, "persist", 7) != 7) {
        (void)close(wfd);
        return 3;
    }
    if (close(wfd) != 0) return 4;

    if (prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                  (long)prima_ctx.send_cap, (long)PRIMA_RECOVERY_RESTART,
                  0, 0, 0) < 0) return 5;
    if (prima_async_probe_wait_restart_ack()) return 6;
    if (prima_async_probe_reopen_recovery() < 0) return 7;

    if (prima_async_probe_query_status(3, PRIMA_QUERY_NOT_FOUND)) return 8;
    if (prima_async_probe_query_status(4, PRIMA_QUERY_COMPLETE)) return 9;
    volatile unsigned char *page = prima_async_probe_page(0);
    if (prima_bulk_get(page + 56) != 0) return 10;
    unsigned char old_fd = (unsigned char)prima_bulk_get(page + 60);
    if (old_fd < PRIMA_FILE_FIRST_FD) return 11;

    /* Rebuild seq 4 at ordinal 3 (path /tmp/recconn2) after the query wrote
     * its page into ordinal 0; ordinals 0..2 stay empty and fail validation. */
    for (uint64_t ordinal = 0; ordinal < 3; ordinal++)
        prima_async_probe_zero_page(ordinal);
    prima_async_probe_recovery_page_at(3, "/tmp/recconn2", 13);
    prima_async_probe_set_tail(4);
    if (prima_async_probe_doorbell(4) < 0) return 12;
    int ack = -1;
    if (prima_async_probe_wait(3, &ack) != 2) return 13;
    if (prima_bulk_get(prima_async_probe_page(3) + 56) != PRIMA_ERRNO_ESTALE)
        return 14;

    /* seq 5 at ordinal 4: old fd must not resolve in the new Store. */
    prima_async_probe_write_page_at(4, old_fd, 0, "X", 1);
    prima_async_probe_set_tail(5);
    if (prima_async_probe_doorbell(5) < 0) return 15;
    if (prima_async_probe_wait(4, &ack) != 2) return 16;
    if (prima_bulk_get(prima_async_probe_page(4) + 56) == 0) return 17;

    /* Acknowledge the replayed old epoch and the failed old-fd attempt; the
     * next batch compacts away their result pages before the log fills. */
    struct prima_session *session = prima_session_current();
    uint64_t route =
        ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
         << PRIMA_ASYNC_GENERATION_SHIFT) |
        (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT);
    if (prima_async_probe_control_status(PRIMA_ASYNC_CONFIRM | route | 6, 0))
        return 42;

    /* seq 6 at ordinal 5: a fresh OPEN succeeds in the new instance. */
    prima_async_probe_zero_page(5);
    prima_async_probe_recovery_page_at(5, "/tmp/afterrestart", 16);
    prima_async_probe_set_tail(6);
    if (prima_async_probe_doorbell(6) < 0) return 18;
    if (prima_async_probe_wait(5, &ack) != 2) return 19;
    page = prima_async_probe_page(5);
    if (prima_bulk_get(page + 56) != 0) return 20;
    if (prima_bulk_get(page + 60) < PRIMA_FILE_FIRST_FD) return 21;

    /* seq 7 at ordinal 6: open the pre-restart sync file and read its bytes. */
    prima_async_probe_zero_page(6);
    prima_async_probe_open_page_at(6, "/tmp/restart-persist", 20, 2);
    prima_async_probe_set_tail(7);
    if (prima_async_probe_doorbell(7) < 0) return 22;
    if (prima_async_probe_wait(6, &ack) != 2) return 23;
    page = prima_async_probe_page(6);
    if (prima_bulk_get(page + 56) != 0) return 24;
    unsigned char persisted_fd = (unsigned char)prima_bulk_get(page + 60);
    if (persisted_fd < PRIMA_FILE_FIRST_FD) return 25;

    prima_async_probe_zero_page(7);
    prima_async_probe_read_page_at(7, persisted_fd, 0, 7);
    prima_async_probe_set_tail(8);
    if (prima_async_probe_doorbell(8) < 0) return 26;
    if (prima_async_probe_wait(7, &ack) != 2) return 27;
    page = prima_async_probe_page(7);
    if (prima_bulk_get(page + 56) != 0 ||
        prima_bulk_get(page + 60) != 7)
        return 28;
    for (unsigned i = 0; i < 7; i++)
        if (page[PRIMA_BULK_DATA + i] != (unsigned char)"persist"[i])
            return 29;

    if (prima_async_probe_control_status(PRIMA_ASYNC_CONFIRM | route | 9, 0))
        return 30;
    if (prima_async_close_owned() < 0) return 31;
    return 0;
}
static int prima_async_probe_confirm(uint32_t watermark) {
    struct prima_session *session = prima_session_current();
    uint64_t route =
        ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
         << PRIMA_ASYNC_GENERATION_SHIFT) |
        (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT);
    return prima_async_probe_control_status(PRIMA_ASYNC_CONFIRM | route | watermark, 0);
}

#if defined(PRIMA_CRASH_POINT_PROBE)
/* DG-5-2d: crash-point injection over the frozen failure windows.
 *
 * After recovery_restart the Store confirmed watermark 9, so seq 1..8 are
 * retired and seq 9 is the next fresh sequence. Each window arms a batch
 * phase code on the live Store session, publishes one exclusive-OPEN batch,
 * waits for the Store Task cookie to die, asks the manager to replace Store
 * on the same persistent segment, then reconnects with the same Task cookie
 * and checks the query/retry outcome before printing its case line. */
static int prima_async_probe_skip_to(uint64_t ordinal) {
    volatile unsigned char *control = prima_async_probe_control();
    int ack = -1;
    for (;;) {
        uint64_t head = prima_bulk_get64(control + PRIMA_ASYNC_HEAD_OFFSET);
        if (head >= ordinal) return 0;
        uint64_t next = head + PRIMA_ASYNC_CREDITS;
        if (next > ordinal) next = ordinal;
        for (uint64_t o = head; o < next; o++)
            prima_async_probe_zero_page(o);
        prima_async_probe_set_tail(next);
        if (prima_async_probe_doorbell(next) < 0) return 1;
        if (prima_async_probe_wait(next - 1, &ack) != 2) return 2;
    }
}

static int prima_async_probe_arm_crash(unsigned code) {
    struct prima_session *session = prima_session_current();
    if (!session || !session->store_cap) return 1;
    uint64_t payload = PRIMA_STORE_CRASH_POINT | (uint64_t)code;
    if (prima_raw(PRIMA_SYS_SEND, (long)(uint32_t)session->store_cookie,
                  (long)session->store_cap, (long)payload, 0, 0, 0) < 0)
        return 2;
    long reply = prima_session_receive(PRIMA_STORE_CRASH_POINT);
    if (reply < 0) return 3;
    return ((uint64_t)reply & 0xff) == 0 ? 0 : 4;
}

static int prima_async_probe_crash_and_wait_death(uint64_t sequence) {
    struct prima_session *session = prima_session_current();
    uint64_t old = session->store_cookie;
    prima_async_probe_set_tail(sequence);
    if (prima_async_probe_doorbell(sequence) < 0) return 1;
    for (unsigned spin = 0; spin < 100000; spin++) {
        long live = prima_raw(PRIMA_SYS_TASK_INFO, 1,
                              (long)(uint32_t)old, 0, 0, 0, 0);
        if (live < 0 || (uint64_t)live != old) return 0;
        (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
    }
    return 2;
}

static int prima_async_probe_restart_store(void) {
    if (prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                  (long)prima_ctx.send_cap,
                  (long)PRIMA_RECOVERY_RESTART, 0, 0, 0) < 0)
        return 1;
    if (prima_async_probe_wait_restart_ack()) return 2;
    if (prima_async_probe_reopen_recovery() < 0) return 3;
    return 0;
}

static int prima_async_probe_crash_open(uint64_t sequence, const char *path,
                                        unsigned path_len, unsigned flags,
                                        unsigned point) {
    if (prima_async_probe_skip_to(sequence - 1)) return 1;
    prima_async_probe_open_page_at(sequence - 1, path, path_len, flags);
    if (prima_async_probe_arm_crash(point)) return 2;
    if (prima_async_probe_crash_and_wait_death(sequence)) return 3;
    return 0;
}

static int prima_async_probe_fill_open(uint64_t sequence, const char *path,
                                       unsigned path_len, unsigned flags) {
    if (prima_async_probe_skip_to(sequence - 1)) return 1;
    prima_async_probe_open_page_at(sequence - 1, path, path_len, flags);
    prima_async_probe_set_tail(sequence);
    if (prima_async_probe_doorbell(sequence) < 0) return 2;
    int ack = -1;
    if (prima_async_probe_wait(sequence - 1, &ack) != 2) return 3;
    return 0;
}

int prima_async_probe_crash_points(void) {
    if (prima_async_close_owned() < 0) return 1;
    prima_async_probe_forget_store();
    if (prima_async_open_recovery() < 0) return 2;

    /* Window 1 (seq 1): crash before Admit. */
    if (prima_async_probe_crash_open(1, "/tmp/cp-before", 14, 1 | 4 | 8, 1))
        return 10;
    if (prima_async_probe_restart_store()) return 11;
    if (prima_async_probe_query_status(1, PRIMA_QUERY_NOT_FOUND)) return 12;
    if (prima_async_probe_fill_open(1, "/tmp/cp-before", 14, 1 | 4 | 8))
        return 13;
    if (prima_bulk_get(prima_async_probe_page(0) + 56) != 0) return 14;
    if (prima_bulk_get(prima_async_probe_page(0) + 60) < PRIMA_FILE_FIRST_FD)
        return 15;
    if (prima_async_probe_query_status(1, PRIMA_QUERY_COMPLETE)) return 16;
    if (prima_async_probe_confirm(2)) return 17;
    printf("S9ASYNC|case=crash_before_admit;status=0\n");

    /* Window 2 (seq 2): Admit recorded, crash before Effect. */
    if (prima_async_probe_crash_open(2, "/tmp/cp-admit", 13, 1 | 4 | 8, 2))
        return 20;
    if (prima_async_probe_restart_store()) return 21;
    if (prima_async_probe_query_status(2, PRIMA_QUERY_IN_PROGRESS)) return 22;
    if (prima_async_probe_fill_open(2, "/tmp/cp-admit", 13, 1 | 4 | 8))
        return 23;
    if (prima_bulk_get(prima_async_probe_page(1) + 56) != 0) return 24;
    if (prima_bulk_get(prima_async_probe_page(1) + 60) < PRIMA_FILE_FIRST_FD)
        return 25;
    if (prima_async_probe_query_status(2, PRIMA_QUERY_COMPLETE)) return 26;
    if (prima_async_probe_confirm(3)) return 27;
    printf("S9ASYNC|case=crash_after_admit;status=0\n");

    /* Window 3 (seq 3): Effect recorded, crash before execution. */
    if (prima_async_probe_crash_open(3, "/tmp/cp-effect", 14, 1 | 4 | 8, 3))
        return 30;
    if (prima_async_probe_restart_store()) return 31;
    if (prima_async_probe_query_status(3, PRIMA_QUERY_UNKNOWN)) return 32;
    if (prima_async_probe_fill_open(3, "/tmp/cp-effect", 14, 1 | 4 | 8))
        return 33;
    if (prima_bulk_get(prima_async_probe_page(2) + 56) != PRIMA_ERRNO_EAGAIN)
        return 34;
    if (prima_async_probe_fill_open(4, "/tmp/cp-effect", 14, 2)) return 35;
    if (prima_bulk_get(prima_async_probe_page(3) + 56) != PRIMA_ERRNO_ENOENT)
        return 36;
    printf("S9ASYNC|case=crash_after_effect;status=0\n");

    /* Window 4 (seq 5): side effect executed, crash before Result. */
    if (prima_async_probe_crash_open(5, "/tmp/cp-exec", 12, 1 | 4 | 8, 4))
        return 40;
    if (prima_async_probe_restart_store()) return 41;
    if (prima_async_probe_query_status(5, PRIMA_QUERY_UNKNOWN)) return 42;
    if (prima_async_probe_fill_open(5, "/tmp/cp-exec", 12, 1 | 4 | 8))
        return 43;
    if (prima_bulk_get(prima_async_probe_page(4) + 56) != PRIMA_ERRNO_EAGAIN)
        return 44;
    if (prima_async_probe_fill_open(6, "/tmp/cp-exec", 12, 2)) return 45;
    if (prima_bulk_get(prima_async_probe_page(5) + 56) != 0) return 46;
    if (prima_bulk_get(prima_async_probe_page(5) + 60) < PRIMA_FILE_FIRST_FD)
        return 47;
    printf("S9ASYNC|case=crash_after_exec;status=0\n");

    /* Window 5 (seq 7): Result recorded, crash before reply. */
    if (prima_async_probe_crash_open(7, "/tmp/cp-result", 14, 1 | 4 | 8, 5))
        return 50;
    if (prima_async_probe_restart_store()) return 51;
    if (prima_async_probe_query_status(7, PRIMA_QUERY_COMPLETE)) return 52;
    volatile unsigned char *page = prima_async_probe_page(0);
    if (prima_bulk_get(page + 60) < PRIMA_FILE_FIRST_FD) return 53;
    if (prima_async_probe_fill_open(7, "/tmp/cp-result", 14, 1 | 4 | 8))
        return 54;
    if (prima_bulk_get(prima_async_probe_page(6) + 56) != PRIMA_ERRNO_ESTALE)
        return 55;
    /* All outcomes through seq 7 have now been checked, including the two
     * settled UNKNOWNs. Retire this client's records before leaving the
     * persistent WAL to the next client. */
    if (prima_async_probe_confirm(8)) return 57;
    printf("S9ASYNC|case=crash_after_result;status=0\n");

#ifdef PRIMA_JOINT_PROBE
    struct prima_session *current = prima_session_current();
    if (!joint_sender || joint_sender == current->store_cookie ||
        (((uint64_t)joint_complete >> PRIMA_ASYNC_SLOT_SHIFT) &
         PRIMA_ASYNC_SLOT_MASK) != prima_async_slot(current)) return 58;
    if (prima_async_probe_skip_to(7)) return 59;
    prima_async_probe_open_page_at(7, "/tmp/cp-result", 14, 2);
    prima_async_probe_set_tail(8);
    if (prima_async_probe_doorbell(8) < 0) return 60;
    joint_replay = 1;
    long detail = 0;
    if (prima_async_wait_head(current, 8, &detail) || !joint_rejected) return 61;
    if (prima_bulk_get(prima_async_probe_page(7) + 56) != 0 ||
        prima_bulk_get(prima_async_probe_page(7) + 60) < PRIMA_FILE_FIRST_FD)
        return 62;
    if (prima_async_probe_confirm(9)) return 63;
    printf("S7JLATE|old=6;new=8;same_slot=1;sender_changed=1;rejected=1;fresh=1\n");
#endif
    if (prima_async_close_owned() < 0) return 56;
    return 0;
}
#endif
#endif

#if defined(PRIMA_MANAGER_RECOVERY_PROBE)
#if !defined(PRIMA_STORE_RESTART_PROBE)
#error "PRIMA_MANAGER_RECOVERY_PROBE requires PRIMA_STORE_RESTART_PROBE helpers"
#endif

/* DG-5-4c: manager restart re-authorization. After the manager dies and the
 * supervisor creates a fresh epoch, resolve the stable root Namespace name
 * "fs" (published only after the new manager rebuilt Store and its base
 * services) to obtain a new TaskSend capability to the new manager. */
static const char prima_mgr_recovery_fs[] = "fs";

static long prima_async_probe_resolve_new_manager(void) {
    uint64_t old_cookie =
        (uint64_t)prima_raw(PRIMA_SYS_TASK_INFO, 4, (long)prima_ctx.send_cap,
                            0, 0, 0, 0);
    for (unsigned attempt = 0; attempt < 20000; attempt++) {
        long ns = prima_raw(PRIMA_SYS_TASK_INFO, 8, 0, 0, 0, 0, 0);
        if (ns >= 0) {
            long cap = prima_raw(PRIMA_SYS_NS_RESOLVE, ns,
                                 (long)prima_mgr_recovery_fs, 2,
                                 (long)(1u << 5), 0, 0);
            if (cap >= 0) {
                uint64_t cookie =
                    (uint64_t)prima_raw(PRIMA_SYS_TASK_INFO, 4, cap, 0, 0, 0, 0);
                if (cookie > 0 && cookie != old_cookie) {
                    (void)prima_raw(PRIMA_SYS_CAP_DROP, (long)prima_ctx.send_cap,
                                    0, 0, 0, 0, 0);
                    prima_ctx.send_cap = (uint64_t)cap;
                    prima_ctx.manager_id = (uint32_t)cookie;
                    return 0;
                }
                (void)prima_raw(PRIMA_SYS_CAP_DROP, cap, 0, 0, 0, 0, 0);
            }
        }
        for (unsigned spin = 0; spin < 64; spin++)
            (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
    }
    return -1;
}



/* DG-5-4c: end-to-end recovery across a manager crash/restart.
 *
 * The surviving probe asks the manager to self-destruct, waits for the
 * supervisor's new epoch manager to republish the stable name "fs", resolves
 * it for a fresh send capability, reconnects the same Task cookie to the new
 * Store instance, then verifies: persisted Ack/result queries, old OPEN
 * replay returns ESTALE, an old fd does not resolve, a fresh exclusive OPEN
 * succeeds, a duplicate submission after reconnect returns the recorded
 * completion (same fd, no second OPEN), and a pre-restart file reads back. */
int prima_async_probe_manager_recovery(void) {
    if (prima_async_close_owned() < 0) return 1;
    prima_async_probe_forget_store();

    /* Prepare an unconfirmed OPEN result (seq 9 = ordinal 8) and WRITE
     * (seq 10 = ordinal 9) before the manager dies. The previous Store-restart
     * case confirmed watermark 9, so seq 1..8 are retired and seq 9 is the
     * next fresh sequence. */
    if (prima_async_open_recovery() < 0) return 2;
    int ack = -1;
    for (uint64_t ordinal = 0; ordinal < 4; ordinal++)
        prima_async_probe_zero_page(ordinal);
    prima_async_probe_set_tail(4);
    if (prima_async_probe_doorbell(4) < 0) return 3;
    if (prima_async_probe_wait(3, &ack) != 2) return 4;
    for (uint64_t ordinal = 4; ordinal < 8; ordinal++)
        prima_async_probe_zero_page(ordinal);
    prima_async_probe_set_tail(8);
    if (prima_async_probe_doorbell(8) < 0) return 5;
    if (prima_async_probe_wait(7, &ack) != 2) return 6;
    prima_async_probe_zero_page(8);
    prima_async_probe_recovery_page_at(8, "/tmp/mgr-persist", 16);
    prima_async_probe_set_tail(9);
    if (prima_async_probe_doorbell(9) < 0) return 7;
    if (prima_async_probe_wait(8, &ack) != 2) return 8;
    volatile unsigned char *page = prima_async_probe_page(8);
    if (prima_bulk_get(page + 56) != 0) return 9;
    unsigned char old_fd = (unsigned char)prima_bulk_get(page + 60);
    if (old_fd < PRIMA_FILE_FIRST_FD) return 10;
    prima_async_probe_write_page_at(9, old_fd, 0, "persist", 7);
    prima_async_probe_set_tail(10);
    if (prima_async_probe_doorbell(10) < 0) return 11;
    if (prima_async_probe_wait(9, &ack) != 2) return 12;
    if (prima_bulk_get(prima_async_probe_page(9) + 56) != 0) return 13;
    if (prima_async_close_owned() < 0) return 14;

    if (prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                  (long)prima_ctx.send_cap,
                  (long)(PRIMA_SUPERVISOR_TEST_EXIT_TAG | 1), 0, 0, 0) != 0)
        return 15;

    if (prima_async_probe_resolve_new_manager() != 0) return 16;
    if (prima_async_probe_reopen_recovery() < 0) return 17;

    /* Persisted acknowledgement watermark and completed result survive the
     * manager+Store restart for the same Task cookie. */
    if (prima_async_probe_query_status(3, PRIMA_QUERY_NOT_FOUND)) return 18;
    if (prima_async_probe_query_status(9, PRIMA_QUERY_COMPLETE)) return 19;
    page = prima_async_probe_page(0);
    if (prima_bulk_get(page + 56) != 0) return 20;
    if (prima_bulk_get(page + 60) != old_fd) return 21;

    /* Replay the old OPEN batch (seq 9) after the restart: the stored result
     * belongs to an older instance and contains OPEN -> ESTALE, no re-exec. */
    for (uint64_t ordinal = 0; ordinal < 4; ordinal++)
        prima_async_probe_zero_page(ordinal);
    prima_async_probe_set_tail(4);
    if (prima_async_probe_doorbell(4) < 0) return 22;
    if (prima_async_probe_wait(3, &ack) != 2) return 23;
    for (uint64_t ordinal = 4; ordinal < 8; ordinal++)
        prima_async_probe_zero_page(ordinal);
    prima_async_probe_set_tail(8);
    if (prima_async_probe_doorbell(8) < 0) return 24;
    if (prima_async_probe_wait(7, &ack) != 2) return 25;
    prima_async_probe_zero_page(8);
    prima_async_probe_recovery_page_at(8, "/tmp/mgr-persist", 16);
    prima_async_probe_set_tail(9);
    if (prima_async_probe_doorbell(9) < 0) return 26;
    if (prima_async_probe_wait(8, &ack) != 2) return 27;
    if (prima_bulk_get(prima_async_probe_page(8) + 56) != PRIMA_ERRNO_ESTALE)
        return 28;
    if (prima_async_probe_confirm(11)) return 56;

    /* seq 11 at ordinal 10: the old fd must not resolve in the new instance. */
    prima_async_probe_zero_page(9);
    prima_async_probe_write_page_at(10, old_fd, 0, "X", 1);
    prima_async_probe_set_tail(11);
    if (prima_async_probe_doorbell(11) < 0) return 29;
    if (prima_async_probe_wait(10, &ack) != 2) return 30;
    if (prima_bulk_get(prima_async_probe_page(10) + 56) == 0) return 31;
    if (prima_async_probe_confirm(12)) return 57;

    /* seq 12 at ordinal 11: fresh exclusive OPEN succeeds in the new instance. */
    prima_async_probe_zero_page(11);
    prima_async_probe_open_page_at(11, "/tmp/mgr-after", 14, 1 | 4 | 8);
    prima_async_probe_set_tail(12);
    if (prima_async_probe_doorbell(12) < 0) return 32;
    if (prima_async_probe_wait(11, &ack) != 2) return 33;
    page = prima_async_probe_page(11);
    if (prima_bulk_get(page + 56) != 0) return 34;
    unsigned char new_fd = (unsigned char)prima_bulk_get(page + 60);
    if (new_fd < PRIMA_FILE_FIRST_FD) return 35;

    /* Reconnect again (new generation) and resubmit seq 12: the Store must
     * return the recorded completion page (same fd) without executing again. */
    if (prima_async_close_owned() < 0) return 36;
    if (prima_async_open_recovery() < 0) return 37;
    for (uint64_t ordinal = 0; ordinal < 4; ordinal++)
        prima_async_probe_zero_page(ordinal);
    prima_async_probe_set_tail(4);
    if (prima_async_probe_doorbell(4) < 0) return 38;
    if (prima_async_probe_wait(3, &ack) != 2) return 39;
    for (uint64_t ordinal = 4; ordinal < 8; ordinal++)
        prima_async_probe_zero_page(ordinal);
    prima_async_probe_set_tail(8);
    if (prima_async_probe_doorbell(8) < 0) return 40;
    if (prima_async_probe_wait(7, &ack) != 2) return 41;
    prima_async_probe_zero_page(8);
    prima_async_probe_zero_page(9);
    prima_async_probe_zero_page(10);
    prima_async_probe_open_page_at(11, "/tmp/mgr-after", 14, 1 | 4 | 8);
    prima_async_probe_set_tail(12);
    if (prima_async_probe_doorbell(12) < 0) return 42;
    if (prima_async_probe_wait(11, &ack) != 2) return 43;
    page = prima_async_probe_page(11);
    if (prima_bulk_get(page + 56) != 0) return 44;
    if (prima_bulk_get(page + 60) != new_fd) return 45;
    if (prima_async_probe_confirm(13)) return 58;

    /* Read back the file written before the manager restart. */
    prima_async_probe_zero_page(12);
    prima_async_probe_open_page_at(12, "/tmp/mgr-persist", 16, 2);
    prima_async_probe_set_tail(13);
    if (prima_async_probe_doorbell(13) < 0) return 46;
    if (prima_async_probe_wait(12, &ack) != 2) return 47;
    page = prima_async_probe_page(12);
    if (prima_bulk_get(page + 56) != 0)
        return 1000 + (int)(prima_bulk_get(page + 56) & 0xff);
    unsigned char persisted_fd = (unsigned char)prima_bulk_get(page + 60);
    if (persisted_fd < PRIMA_FILE_FIRST_FD) return 49;
    if (prima_async_probe_confirm(14)) return 59;

    prima_async_probe_zero_page(13);
    prima_async_probe_read_page_at(13, persisted_fd, 0, 7);
    prima_async_probe_set_tail(14);
    if (prima_async_probe_doorbell(14) < 0) return 50;
    if (prima_async_probe_wait(13, &ack) != 2) return 51;
    page = prima_async_probe_page(13);
    if (prima_bulk_get(page + 56) != 0 ||
        prima_bulk_get(page + 60) != 7)
        return 52;
    for (unsigned i = 0; i < 7; i++)
        if (page[PRIMA_BULK_DATA + i] != (unsigned char)"persist"[i])
            return 53;

    if (prima_async_probe_confirm(15)) return 54;
    if (prima_async_close_owned() < 0) return 55;
    return 0;
}

/* Tell the new manager this surviving client finished its recovery checks;
 * the manager relays to the supervisor, which then releases init with the
 * FINISH marker. */
#ifdef PRIMA_R1_P6_PROBE
int prima_async_probe_recovered_budget_signal(void) {
    return prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                     (long)prima_ctx.send_cap,
                     (long)PRIMA_RECOVERY_FINISHED_TAG, 0, 0, 0) == 0 ? 0 : 2;
}
#endif
int prima_async_probe_manager_recovery_done(void) {
    (void)prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                    (long)prima_ctx.send_cap,
                    (long)PRIMA_RECOVERY_FINISHED_TAG, 0, 0, 0);
    for (;;) {
        uint64_t out[5] = {0};
        (void)prima_receive_meta(out, 0, 0);
    }
}
#endif

#if defined(PRIMA_SUPERVISOR_CRASH_PROBE)
/* Ask the manager to inject a supervisor crash, then wait for the manager's
 * acknowledgement (which it only sends after observing the supervisor cookie
 * gone). Cases that follow run with the supervisor already dead. */
int prima_async_probe_supervisor_crash(void) {
    uint64_t manager_cookie =
        (uint64_t)prima_raw(PRIMA_SYS_TASK_INFO, 4, (long)prima_ctx.send_cap,
                            0, 0, 0, 0);
    long sent = prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                          (long)prima_ctx.send_cap,
                          (long)PRIMA_SUPERVISOR_CRASH_PROBE_TAG, 0, 0, 0);
    if (sent != 0) return 2;
    for (;;) {
        uint64_t out[5] = {0};
        long raw = prima_receive_meta(out, 0, 0);
        if (raw < 0) return 3;
        for (unsigned i = 0; i < out[2] && i < 2; i++)
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
        if (((uint64_t)raw >> 48) == (PRIMA_SUPERVISOR_CRASH_PROBE_TAG >> 48) &&
            out[3] == manager_cookie)
            return ((uint64_t)raw & 0xff) == 0 ? 0 : 4;
    }
}
#endif

#if defined(PRIMA_SUPERVISOR_STORE_PROBE)
/* Ask the manager whether the Store control segment and volume chunks came
 * from supervisor-owned roots (initial handoff and restart re-derivation). */
int prima_async_probe_supervisor_store(void) {
    uint64_t manager_cookie =
        (uint64_t)prima_raw(PRIMA_SYS_TASK_INFO, 4, (long)prima_ctx.send_cap,
                            0, 0, 0, 0);
    long sent = prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                          (long)prima_ctx.send_cap,
                          (long)PRIMA_SUPERVISOR_STORE_PROBE_TAG, 0, 0, 0);
    if (sent != 0) return 2;
    for (;;) {
        uint64_t out[5] = {0};
        long raw = prima_receive_meta(out, 0, 0);
        if (raw < 0) return 3;
        for (unsigned i = 0; i < out[2] && i < 2; i++)
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
        if (((uint64_t)raw >> 48) == (PRIMA_SUPERVISOR_STORE_PROBE_TAG >> 48) &&
            out[3] == manager_cookie)
            return ((uint64_t)raw & 0xff) == 0 ? 0 : 4;
    }
}
#endif

#if defined(PRIMA_SUPERVISOR_DEATH_PROBE) || defined(PRIMA_SUPERVISOR_RESTART_PROBE) || defined(PRIMA_SUPERVISOR_BUDGET_PROBE) || defined(PRIMA_SUPERVISOR_HANDOFF_FAIL_PROBE)
/* Tell the manager this probe is done and ask it to self-destruct without the
 * normal FINISH; the supervisor observes the manager cookie death. The low
 * bits carry the supervisor test mode and the probe then parks so its task
 * stays alive. */
static int prima_async_probe_supervisor_exit(unsigned mode) {
    long sent = prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                          (long)prima_ctx.send_cap,
                          (long)(PRIMA_SUPERVISOR_TEST_EXIT_TAG | (uint64_t)mode),
                          0, 0, 0);
    if (sent != 0) return 2;
    for (;;) {
        uint64_t out[5] = {0};
        (void)prima_receive_meta(out, 0, 0);
    }
}
#endif
#ifdef PRIMA_SUPERVISOR_DEATH_PROBE
int prima_async_probe_supervisor_death(void) {
    return prima_async_probe_supervisor_exit(0);
}
#endif
#ifdef PRIMA_SUPERVISOR_RESTART_PROBE
int prima_async_probe_supervisor_restart(void) {
    return prima_async_probe_supervisor_exit(1);
}
#endif
#ifdef PRIMA_SUPERVISOR_BUDGET_PROBE
int prima_async_probe_supervisor_budget(void) {
    return prima_async_probe_supervisor_exit(2);
}
int prima_async_probe_supervisor_budget_signal(void) {
    long sent = prima_raw(PRIMA_SYS_SEND, (long)prima_ctx.manager_id,
                          (long)prima_ctx.send_cap,
                          (long)(PRIMA_SUPERVISOR_TEST_EXIT_TAG | 2), 0, 0, 0);
    return sent == 0 ? 0 : 2;
}
#endif
#ifdef PRIMA_SUPERVISOR_HANDOFF_FAIL_PROBE
/* Mode low byte 1 requests a normal restart; high byte 1 tells the supervisor
 * to fail the Store segment handoff for respawned managers. */
int prima_async_probe_supervisor_handoff_fail(void) {
    return prima_async_probe_supervisor_exit((1u << 8) | 1u);
}
#endif

#if defined(PRIMA_REVOKE_PROBE)
/* 7-D: Store-side dead-session slot reclamation.
 *
 * The main Task keeps one authenticated direct session and asks the Store for
 * the live session/channel occupancy via the test-only diag tag. Each round
 * creates a worker Task that opens its own session, then exits without CLOSE
 * (local mapping is abandoned, the Store is not told). The Store must retire
 * the dead client, owner count and async channel on its next poll; otherwise
 * the occupancy never returns to baseline and after nine rounds (> the 8
 * sessions per Process budget) a new session would be refused. No idle
 * unrelated session is touched. */
struct prima_async_probe_revoke_counts {
    unsigned clients;
    unsigned owners;
    unsigned active;
};

struct prima_async_probe_revoke_worker {
    volatile int ready;
    volatile int go;
    int result;
};

static int prima_async_probe_revoke_diag(struct prima_async_probe_revoke_counts *counts) {
    struct prima_session *session = prima_session_current();
    if (!session || !session->store_cap || !session->store_cookie) return 1;
    if (prima_raw(PRIMA_SYS_SEND, (long)(uint32_t)session->store_cookie,
                  (long)session->store_cap, (long)PRIMA_SESSION_DIAG, 0, 0, 0) < 0)
        return 2;
    long reply = prima_session_receive(PRIMA_SESSION_DIAG);
    if (reply < 0) return 3;
    uint64_t value = (uint64_t)reply;
    counts->clients = (unsigned)((value >> 16) & 0xff);
    counts->owners = (unsigned)((value >> 24) & 0xff);
    counts->active = (unsigned)((value >> 32) & 0xff);
    return 0;
}

static void *prima_async_probe_revoke_thread(void *arg) {
    struct prima_async_probe_revoke_worker *state = arg;
    long opened = prima_async_open();
    if (opened == 0) {
        struct prima_session *session = prima_session_current();
        __atomic_store_n(&state->ready, 1, __ATOMIC_RELEASE);
        while (!__atomic_load_n(&state->go, __ATOMIC_ACQUIRE))
            (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
        /* Drop only the local mapping/cap; never send CLOSE to the Store. */
        prima_async_abandon(session);
        state->result = 0;
    } else {
        state->result = (int)(-opened);
        __atomic_store_n(&state->ready, 1, __ATOMIC_RELEASE);
    }
    return 0;
}

int prima_async_probe_revoke(void) {
    if (prima_async_open() < 0) return 1;
    struct prima_async_probe_revoke_counts base;
    if (prima_async_probe_revoke_diag(&base)) return 2;
    if (base.clients < 1 || base.owners < 1 || base.active < 1) return 3;
    /* Nine rounds exceed MAX_SESSIONS_PER_PROCESS (8) if slots are not reclaimed. */
    for (int round = 0; round < 10; round++) {
        struct prima_async_probe_revoke_worker state = {0, 0, 0};
        pthread_t thread;
        if (pthread_create(&thread, 0, prima_async_probe_revoke_thread, &state) != 0)
            return 10 + round;
        unsigned spin = 0;
        while (!__atomic_load_n(&state.ready, __ATOMIC_ACQUIRE) && spin < 2000000) {
            (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
            spin++;
        }
        if (!__atomic_load_n(&state.ready, __ATOMIC_ACQUIRE)) {
            __atomic_store_n(&state.go, 1, __ATOMIC_RELEASE);
            (void)pthread_join(thread, 0);
            return 20 + round;
        }
        if (state.result != 0) {
            (void)pthread_join(thread, 0);
            return 30 + round;
        }
        __atomic_store_n(&state.go, 1, __ATOMIC_RELEASE);
        struct prima_async_probe_revoke_counts now;
        int settled = 0;
        for (int poll = 0; poll < 64; poll++) {
            if (prima_async_probe_revoke_diag(&now)) {
                (void)pthread_join(thread, 0);
                return 40 + round;
            }
            if (now.clients == base.clients && now.owners == base.owners &&
                now.active == base.active) {
                settled = 1;
                break;
            }
            for (unsigned yield = 0; yield < 8; yield++)
                (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
        }
        (void)pthread_join(thread, 0);
        if (!settled) return 60 + round;
    }
    if (prima_async_close_owned() < 0) return 80;
    return 0;
}
#endif

#endif
