/* Internal implementation, included after the authenticated session helpers.
 * One page per Task, one outstanding batch; other Tasks use separate pages. */
static uint64_t prima_bulk_address(const struct prima_session *session) {
    return PRIMA_BULK_VA + (uint32_t)session->cookie * UINT64_C(4096);
}

static long prima_async_close_owned(void);
static __attribute__((unused)) long prima_bulk_open(void) {
    long ready = prima_session_register(0);
    if (ready < 0) return ready;
    struct prima_session *session = prima_session_current();
    if (session->bulk_cap) return 0;
    long sent = prima_session_send(PRIMA_BULK_OPEN);
    if (sent < 0) return sent;
    for (;;) {
        uint64_t out[5] = {0};
        long raw = prima_receive_meta(out, 0, 0);
        if (raw < 0) return raw;
        if (out[3] != session->store_cookie ||
            ((uint64_t)raw >> 48) != (PRIMA_BULK_OPEN_REPLY >> 48)) {
            for (unsigned i = 0; i < out[2] && i < 2; i++)
                (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
            continue;
        }
        unsigned status = ((uint64_t)raw >> 32) & 0xff;
        if (status || out[2] != 1 || !(uint32_t)raw) {
            for (unsigned i = 0; i < out[2] && i < 2; i++)
                (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
            return status ? -(long)status : -PRIMA_ERRNO_EINVAL;
        }
        long mapped = prima_raw(PRIMA_SYS_MEMSEG_MAP, out[0], session->self_cap, 0,
                                prima_bulk_address(session), 1, PRIMA_ACCESS_R | PRIMA_ACCESS_W);
        if (mapped < 0) {
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[0], 0, 0, 0, 0, 0);
            (void)prima_session_send(PRIMA_BULK_CLOSE);
            (void)prima_session_receive(PRIMA_BULK_COMPLETE);
            return mapped;
        }
        session->bulk_cap = out[0]; session->bulk_next = (uint32_t)raw;
        return 0;
    }
}

/* Do not inherit buffer mappings through fork/exec or leave them at thread exit.
 * Both the v1 probe page and the v2 session must go: the child would otherwise
 * inherit a mapping to the parent's control page. */
static long prima_bulk_close_owned(void) {
    struct prima_session *session = prima_session_current();
    if (!session) return 0;
    if (session->bulk_cap) {
        long unmapped = prima_raw(PRIMA_SYS_MEMSEG_UNMAP, session->self_cap,
                                  prima_bulk_address(session), 1, 0, 0, 0);
        if (unmapped < 0) return unmapped;
        (void)prima_raw(PRIMA_SYS_CAP_DROP, session->bulk_cap, 0, 0, 0, 0, 0);
        session->bulk_cap = 0;
        long sent = prima_session_send(PRIMA_BULK_CLOSE);
        if (sent < 0) return sent;
        long reply = prima_session_receive(PRIMA_BULK_COMPLETE);
        if (reply < 0) return reply;
        long status = ((uint64_t)reply >> 32) & 0xff;
        if (status) return -status;
    }
    return prima_async_close_owned();
}

static long prima_bulk_close(void) {
    struct prima_session *session = prima_session_current();
    /* A v2-only client has no v1 page (bulk_cap == 0) but still owns a
     * five-page session the child must not inherit. */
    if (!session || (!session->bulk_cap && !session->async_cap)) return 0;
    uint64_t mask, blocked = ~PRIMA_UNMASKABLE;
    long result = prima_rt_sigprocmask(PRIMA_SIG_SETMASK, &blocked, &mask, 8);
    if (result < 0) return result;
    result = prima_bulk_close_owned();
    (void)prima_rt_sigprocmask(PRIMA_SIG_SETMASK, &mask, 0, 8);
    return result;
}

/* Another thread's session cannot survive fork: the child would inherit its
 * control-page mapping and could keep the parent's segment undestroyable. */
static int prima_bulk_foreign_session(void) {
    long self = prima_raw(PRIMA_SYS_TASK_ID, 0, 0, 0, 0, 0, 0);
    for (int i = 1; i < PRIMA_SESSION_SLOTS; i++)
        if (i != self && (prima_sessions[i].bulk_cap || prima_sessions[i].async_cap))
            return 1;
    return 0;
}

static void prima_bulk_put(volatile unsigned char *at, uint64_t value, unsigned bytes) {
    for (unsigned i = 0; i < bytes; i++) at[i] = (unsigned char)(value >> (8 * i));
}
static uint32_t prima_bulk_get(const volatile unsigned char *at) {
    uint32_t value = 0;
    for (unsigned i = 0; i < 4; i++) value |= (uint32_t)at[i] << (8 * i);
    return value;
}
static uint64_t prima_bulk_get64(const volatile unsigned char *at) {
    uint64_t value = 0;
    for (unsigned i = 0; i < 8; i++) value |= (uint64_t)at[i] << (8 * i);
    return value;
}

/* ---------- P3 v2 async session (direct client) ---------- */

/* The slot in bits 32..39 of every v2 tag is this Task's registered slot. */
static uint64_t prima_async_slot(const struct prima_session *session) {
    return (uint64_t)(uint32_t)session->cookie & PRIMA_ASYNC_SLOT_MASK;
}
static uint64_t prima_async_address(const struct prima_session *session) {
    return PRIMA_ASYNC_VA + prima_async_slot(session) *
           PRIMA_ASYNC_PAGES * UINT64_C(4096);
}

/* Pure control-page check, also exercised by the host adapter test. */
static int prima_async_header_ok(const volatile unsigned char *page,
                                 uint64_t *generation) {
    if (page[0] != 'P' || page[1] != 'B' || page[2] != 'Q' || page[3] != '2' ||
        page[4] != 2 || page[5] != PRIMA_ASYNC_CREDITS || page[6] || page[7])
        return 0;
    for (unsigned i = 32; i < PRIMA_ASYNC_HEADER_BYTES; i++)
        if (page[i]) return 0;
    if (prima_bulk_get64(page + PRIMA_ASYNC_TAIL_OFFSET) != 0) return 0;
    if (prima_bulk_get64(page + PRIMA_ASYNC_HEAD_OFFSET) != 0) return 0;
    if (generation) *generation = prima_bulk_get64(page + PRIMA_ASYNC_GENERATION_OFFSET);
    return 1;
}

/* ---------- DG-5 default-client identity/recovery helpers (host-testable) ---------- */

/* OPEN_RECOVERY returns the next sequence (watermark) in bits 16..47. */
static uint64_t prima_async_ack_watermark(uint64_t ack) {
    return (ack >> 16) & UINT64_C(0xffffffff);
}

/* Sequence continuation never rewinds: next = max(local_next, watermark). */
static uint64_t prima_async_continue_sequence(uint64_t local_next, uint64_t watermark) {
    if (local_next == 0) local_next = 1;
    if (watermark == 0) watermark = 1;
    return local_next > watermark ? local_next : watermark;
}

/* Bound the actual skip span (target ordinal relative to the session head). */
static int prima_async_skip_allowed(uint64_t next_seq, uint64_t completed) {
    if (next_seq == 0) return 0;
    uint64_t target = next_seq - 1;
    if (target <= completed) return 1;
    return target - completed <= UINT64_C(1024);
}

/* Only READ/READ_AT batches are idempotent. Writes, syncs, any other or a
 * malformed page must never be auto-replayed after an unknown outcome. */
static int prima_async_page_readonly(const volatile unsigned char *page) {
    if (page[0] != 'P' || page[1] != 'B' || page[2] != 'I' || page[3] != 'O' ||
        page[4] != 1)
        return 0;
    unsigned count = prima_bulk_get(page + 16);
    if (count == 0 || count > 8) return 0;
    for (unsigned i = 0; i < count; i++) {
        unsigned char op = page[32 + i * 32];
        if (op != PRIMA_FILE_OP_READ && op != PRIMA_FILE_OP_READ_AT) return 0;
    }
    return 1;
}

/* Drop the local mapping and capability without telling the Store. Used when
 * the session is already terminal (reset/ESTALE) or after a lost completion;
 * a later OPEN reclaims the Store slot. */
static void prima_async_abandon(struct prima_session *session) {
    if (!session->async_cap) return;
    (void)prima_raw(PRIMA_SYS_MEMSEG_UNMAP, session->self_cap,
                    prima_async_address(session), PRIMA_ASYNC_PAGES, 0, 0, 0);
    (void)prima_raw(PRIMA_SYS_CAP_DROP, session->async_cap, 0, 0, 0, 0, 0);
    session->async_cap = 0;
    session->async_generation = 0;
    session->async_tail = 0;
    session->async_desync = 0;
}

static long prima_async_open_tag(uint64_t tag) {
    long ready = prima_session_register(0);
    if (ready < 0) return ready;
    struct prima_session *session = prima_session_current();
    if (!session) return -PRIMA_ERRNO_EAGAIN;
    if (session->async_desync) return -PRIMA_ERRNO_EIO;
    if (session->async_cap) return 0;
    uint64_t slot = prima_async_slot(session);
    long sent = prima_session_send(tag | (slot << PRIMA_ASYNC_SLOT_SHIFT));
    if (sent < 0) return sent;
    for (;;) {
        uint64_t out[5] = {0};
        long raw = prima_receive_meta(out, 0, 0);
        if (raw < 0) return raw;
        if (out[3] != session->store_cookie ||
            ((uint64_t)raw >> 48) != (PRIMA_ASYNC_ACK >> 48)) {
            for (unsigned i = 0; i < out[2] && i < 2; i++)
                (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
            continue;
        }
        unsigned status = (uint64_t)raw & 0xff;
        unsigned ack_slot = ((uint64_t)raw >> 8) & 0xff;
        if (status || ack_slot != (unsigned)slot || out[2] != 1) {
            for (unsigned i = 0; i < out[2] && i < 2; i++)
                (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
            return status ? -(long)status : -PRIMA_ERRNO_EINVAL;
        }
        uint64_t address = prima_async_address(session);
        long mapped = prima_raw(PRIMA_SYS_MEMSEG_MAP, out[0], session->self_cap, 0,
                                address, PRIMA_ASYNC_PAGES,
                                PRIMA_ACCESS_R | PRIMA_ACCESS_W);
        uint64_t generation = 0;
        if (mapped < 0 ||
            !prima_async_header_ok((const volatile unsigned char *)address, &generation)) {
            if (mapped >= 0)
                (void)prima_raw(PRIMA_SYS_MEMSEG_UNMAP, session->self_cap, address,
                                PRIMA_ASYNC_PAGES, 0, 0, 0);
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[0], 0, 0, 0, 0, 0);
            /* The Store already opened the channel; leave no active session. */
            if (prima_session_send(PRIMA_ASYNC_CLOSE | (slot << PRIMA_ASYNC_SLOT_SHIFT)) >= 0)
                (void)prima_session_receive(PRIMA_ASYNC_ACK);
            return mapped < 0 ? mapped : -PRIMA_ERRNO_EINVAL;
        }
        session->async_cap = out[0];
        session->async_generation = generation;
        session->async_tail = 0;
        if (tag == PRIMA_ASYNC_OPEN_RECOVERY) {
            /* Resume above the Store's watermark; never rewind the identity. */
            uint64_t served = prima_async_ack_watermark((uint64_t)raw);
            session->async_next_seq =
                prima_async_continue_sequence(session->async_next_seq, served);
        }
        return 0;
    }
}

static __attribute__((unused)) long prima_async_open(void) {
    return prima_async_open_tag(PRIMA_ASYNC_OPEN);
}
static inline long prima_async_open_recovery(void) {
    return prima_async_open_tag(PRIMA_ASYNC_OPEN_RECOVERY);
}

static long prima_async_close_owned(void) {
    struct prima_session *session = prima_session_current();
    if (!session || !session->async_cap) return 0;
    uint64_t slot = prima_async_slot(session);
    uint64_t address = prima_async_address(session);
    long unmapped = prima_raw(PRIMA_SYS_MEMSEG_UNMAP, session->self_cap, address,
                              PRIMA_ASYNC_PAGES, 0, 0, 0);
    if (unmapped < 0) return unmapped;
    (void)prima_raw(PRIMA_SYS_CAP_DROP, session->async_cap, 0, 0, 0, 0, 0);
    session->async_cap = 0;
    session->async_generation = 0;
    session->async_tail = 0;
    session->async_desync = 0;
    long sent = prima_session_send(PRIMA_ASYNC_CLOSE | (slot << PRIMA_ASYNC_SLOT_SHIFT));
    if (sent < 0) return sent;
    long reply = prima_session_receive(PRIMA_ASYNC_ACK);
    if (reply < 0) return reply;
    long status = (uint64_t)reply & 0xff;
    /* A reset session cannot accept CLOSE; the Store reclaims it on the next
     * OPEN or owner death, so a dead close is idempotent. */
    return status && status != PRIMA_ERRNO_EACCES ? -status : 0;
}

/* DG-5 default client: the request identity is (Task cookie, sequence) and
 * continues across session reopens; the session ordinal is the Store's
 * internal continuation index, aligned by bounded zero-page skips. */
static uint64_t prima_async_route(const struct prima_session *session) {
    return ((session->async_generation & PRIMA_ASYNC_GENERATION_MASK)
            << PRIMA_ASYNC_GENERATION_SHIFT) |
           (prima_async_slot(session) << PRIMA_ASYNC_SLOT_SHIFT);
}

/* Send one control request on the live recovery session and return the Store
 * ACK payload (low byte = status), or a negative send/receive error. */
static long prima_async_control_ack(struct prima_session *session, uint64_t payload) {
    long sent = prima_session_send(payload);
    if (sent < 0) return sent;
    for (;;) {
        uint64_t out[5] = {0};
        long raw = prima_receive_meta(out, 0, 0);
        if (raw < 0) return raw;
        for (unsigned i = 0; i < out[2] && i < 2; i++)
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
        if (out[3] != session->store_cookie) continue;
        if (((uint64_t)raw >> 48) != (PRIMA_ASYNC_ACK >> 48)) continue;
        return raw;
    }
}

/* QUERY status 0..3 (Complete/InProgress/Unknown/NotFound) or negative errno. */
static long prima_async_query(struct prima_session *session, uint64_t seq) {
    long raw = prima_async_control_ack(
        session,
        PRIMA_ASYNC_QUERY | prima_async_route(session) | (uint64_t)(uint32_t)seq);
    if (raw < 0) return raw;
    long status = (long)((uint64_t)raw & 0xff);
    if (status <= (long)PRIMA_QUERY_NOT_FOUND) return status;
    return -status;
}

static void prima_async_confirm(struct prima_session *session, uint64_t next_seq) {
    (void)prima_async_control_ack(
        session,
        PRIMA_ASYNC_CONFIRM | prima_async_route(session) |
            (uint64_t)(uint32_t)next_seq);
}

#ifdef PRIMA_JOINT_PROBE
/* Save the exact capability-free completion and kernel sender metadata.
 * A delayed duplicate enters the normal receive filter before a fresh reply. */
static long joint_complete;
static uint64_t joint_sender;
static int joint_replay, joint_rejected;
#endif

/* Wait until the Store reports COMPLETE covering `target` and re-read the
 * Store-owned control head to confirm it reached `target` (a replayed or
 * duplicate message alone never completes a request).
 * 0 = complete, 1 = ACK rejection (*detail = -errno), 2 = receive error. */
static int prima_async_wait_head(struct prima_session *session, uint64_t target,
                                 long *detail) {
    volatile unsigned char *control = (volatile unsigned char *)prima_async_address(session);
    for (;;) {
        uint64_t out[5] = {0};
        long raw;
#ifdef PRIMA_JOINT_PROBE
        int replay = joint_replay;
        if (replay) {
            joint_replay = 0;
            raw = joint_complete;
            out[3] = joint_sender;
        } else
#endif
        {
            raw = prima_receive_meta(out, 0, 0);
        }
        if (raw < 0) { *detail = raw; return 2; }
        for (unsigned i = 0; i < out[2] && i < 2; i++)
            (void)prima_raw(PRIMA_SYS_CAP_DROP, out[i], 0, 0, 0, 0, 0);
        if (out[3] != session->store_cookie) {
#ifdef PRIMA_JOINT_PROBE
            if (replay) joint_rejected = 1;
#endif
            continue;
        }
        uint64_t tag = (uint64_t)raw >> 48;
        if (tag == (PRIMA_ASYNC_ACK >> 48)) {
            long status = (long)((uint64_t)raw & 0xff);
            *detail = status ? -status : -PRIMA_ERRNO_EINVAL;
            return 1;
        }
        if (tag != (PRIMA_ASYNC_COMPLETE >> 48)) continue;
        if ((((uint64_t)raw >> PRIMA_ASYNC_SLOT_SHIFT) & PRIMA_ASYNC_SLOT_MASK) !=
            prima_async_slot(session))
            continue;
        __asm__ volatile("" ::: "memory");
        if (prima_bulk_get64(control + PRIMA_ASYNC_HEAD_OFFSET) >= target) return 0;
    }
}

/* Consume ordinals up to `target` with zero (invalid, effect-free) pages so a
 * fresh session's ordinal `target` maps to the current client sequence. */
static long prima_async_skip_to(struct prima_session *session, uint64_t target) {
    uint64_t address = prima_async_address(session);
    volatile unsigned char *control = (volatile unsigned char *)address;
    if (target < session->async_tail) return -PRIMA_ERRNO_EINVAL;
    if (!prima_async_skip_allowed(target + 1, session->async_tail))
        return -PRIMA_ERRNO_EAGAIN;
    while (session->async_tail < target) {
        uint64_t start = session->async_tail;
        uint64_t end = start + PRIMA_ASYNC_CREDITS;
        if (end > target) end = target;
        for (uint64_t ordinal = start; ordinal < end; ordinal++) {
            volatile unsigned char *page = (volatile unsigned char *)(
                address + (1 + ordinal % PRIMA_ASYNC_CREDITS) * UINT64_C(4096));
            for (unsigned i = 0; i < 4096; i++) page[i] = 0;
        }
        __asm__ volatile("" ::: "memory");
        prima_bulk_put(control + PRIMA_ASYNC_TAIL_OFFSET, end, 8);
        __asm__ volatile("" ::: "memory");
        long sent = prima_session_send(
            PRIMA_ASYNC_DOORBELL | prima_async_route(session) | (uint64_t)(uint32_t)end);
        if (sent < 0) return sent;
        long detail = 0;
        if (prima_async_wait_head(session, end, &detail) != 0) return detail;
        session->async_tail = end;
    }
    return 0;
}

/* Drop every local token of a dead/replaced Store so the next open performs
 * a fresh manager registration while keeping `async_next_seq` (identity). */
static void prima_async_forget_store(struct prima_session *session) {
    prima_async_abandon(session);
    if (session->store_cap)
        (void)prima_raw(PRIMA_SYS_CAP_DROP, session->store_cap, 0, 0, 0, 0, 0);
    session->cookie = 0;
    session->store_cookie = 0;
    session->store_cap = 0;
}

/* Re-register with the manager and open a fresh recovery generation while
 * keeping the stable client sequence (Task cookie + async_next_seq). */
static long prima_async_reopen_recovery(struct prima_session *session) {
    uint64_t slot = prima_async_slot(session);
    prima_async_forget_store(session);
    long opened = prima_async_open_tag(PRIMA_ASYNC_OPEN_RECOVERY);
    if (opened == -PRIMA_ERRNO_EAGAIN) {
        if (prima_session_send(PRIMA_ASYNC_CLOSE | (slot << PRIMA_ASYNC_SLOT_SHIFT)) >= 0)
            (void)prima_session_receive(PRIMA_ASYNC_ACK);
        opened = prima_async_open_tag(PRIMA_ASYNC_OPEN_RECOVERY);
    }
    return opened;
}

/* One v2 batch on the recovery session: the same ClientRequestId is kept
 * across reply loss and resolved by bounded QUERY; writes/syncs/external
 * effects never replay blindly after an unknown outcome. */
static long prima_async_transfer_batch(struct prima_session *session, int handle,
                                       unsigned char *bytes, unsigned long count,
                                       unsigned long done, uint64_t offset,
                                       int writing, int positional,
                                       long *result) {
    uint64_t seq = session->async_next_seq ? session->async_next_seq : 1;
    int readonly = 0;
    unsigned retries = 0;
    volatile unsigned char *page = 0;
    for (;;) {
        if (!session->async_cap) {
            long opened = prima_async_open_recovery();
            if (opened < 0) { *result = done ? (long)done : opened; return -1; }
        }
        if (!prima_async_skip_allowed(seq, session->async_tail)) {
            *result = done ? (long)done : -PRIMA_ERRNO_EAGAIN;
            return -1;
        }
        if (session->async_tail > seq - 1) {
            long again = prima_async_reopen_recovery(session);
            if (again < 0) { *result = done ? (long)done : again; return -1; }
        }
        long skipped = prima_async_skip_to(session, seq - 1);
        if (skipped < 0) { *result = done ? (long)done : skipped; return -1; }
        uint64_t address = prima_async_address(session);
        volatile unsigned char *control = (volatile unsigned char *)address;
        uint64_t ordinal = seq - 1;
        page = (volatile unsigned char *)(
            address + (1 + ordinal % PRIMA_ASYNC_CREDITS) * UINT64_C(4096));
        for (unsigned i = 0; i < 4096; i++) page[i] = 0;
        page[0]='P'; page[1]='B'; page[2]='I'; page[3]='O'; page[4]=1;
        prima_bulk_put(page + 8, seq, 8);
        prima_bulk_put(page + 16, 1, 4);
        page[32] = positional ? (writing ? PRIMA_FILE_OP_WRITE_AT : PRIMA_FILE_OP_READ_AT)
                              : (writing ? PRIMA_FILE_OP_WRITE : PRIMA_FILE_OP_READ);
        page[33] = (unsigned char)handle;
        prima_bulk_put(page + 40, positional ? offset + done : 0, 8);
        prima_bulk_put(page + 48, count, 4);
        prima_bulk_put(page + 52, PRIMA_BULK_DATA, 4);
        if (writing)
            for (unsigned long i = 0; i < count; i++)
                page[PRIMA_BULK_DATA + i] = bytes[done + i];
        readonly = prima_async_page_readonly(page);
        __asm__ volatile("" ::: "memory");
        prima_bulk_put(control + PRIMA_ASYNC_TAIL_OFFSET, seq, 8);
        __asm__ volatile("" ::: "memory");
        long sent = prima_session_send(
            PRIMA_ASYNC_DOORBELL | prima_async_route(session) | (uint64_t)(uint32_t)seq);
        if (sent < 0) {
            /* Not delivered: the Store never saw this identity; same seq is safe. */
            *result = done ? (long)done : sent;
            return -1;
        }
        long detail = 0;
        int waited = prima_async_wait_head(session, seq, &detail);
        if (waited == 0) {
            session->async_tail = seq;
            session->async_next_seq = seq + 1;
            prima_async_confirm(session, seq + 1);
            break;
        }
        if (waited == 1) {
            if (detail == -PRIMA_ERRNO_EACCES || detail == -PRIMA_ERRNO_ESTALE)
                prima_async_forget_store(session);
            *result = done ? (long)done : detail;
            return -1;
        }
        /* Reply lost / Store unavailable: resolve the same identity by QUERY. */
        long query = PRIMA_QUERY_IN_PROGRESS;
        unsigned polls = 0;
        for (;;) {
            long status = prima_async_query(session, seq);
            if (status < 0) { query = -PRIMA_ERRNO_EIO; break; }
            query = status;
            if (query != PRIMA_QUERY_IN_PROGRESS || polls == 8) break;
            polls++;
            (void)prima_raw(PRIMA_SYS_YIELD, 0, 0, 0, 0, 0, 0);
        }
        if (query == PRIMA_QUERY_COMPLETE) {
            page = (volatile unsigned char *)(address + UINT64_C(4096));
            session->async_tail = seq;
            session->async_next_seq = seq + 1;
            prima_async_confirm(session, seq + 1);
            break;
        }
        if (query == PRIMA_QUERY_IN_PROGRESS) {
            if (retries == 0) {
                retries = 1;
                long resent = prima_session_send(
                    PRIMA_ASYNC_DOORBELL | prima_async_route(session) |
                    (uint64_t)(uint32_t)seq);
                if (resent >= 0 && prima_async_wait_head(session, seq, &detail) == 0) {
                    session->async_tail = seq;
                    session->async_next_seq = seq + 1;
                    prima_async_confirm(session, seq + 1);
                    break;
                }
            }
            session->async_tail = seq;
            session->async_next_seq = seq + 1;
            prima_async_forget_store(session);
            *result = done ? (long)done : -PRIMA_ERRNO_EIO;
            return -1;
        }
        if (query == PRIMA_QUERY_UNKNOWN) {
            if (readonly && retries == 0) {
                retries = 1;
                long again = prima_async_reopen_recovery(session);
                if (again < 0) {
                    prima_async_forget_store(session);
                    *result = done ? (long)done : -PRIMA_ERRNO_EIO;
                    return -1;
                }
                continue;
            }
            /* Unknown write/sync/external effect: record identity consumed,
             * never replay; the explicit error is observable by the caller. */
            session->async_tail = seq;
            session->async_next_seq = seq + 1;
            prima_async_forget_store(session);
            *result = done ? (long)done : -PRIMA_ERRNO_EIO;
            return -1;
        }
        if (query == PRIMA_QUERY_NOT_FOUND) {
            if (retries == 0) {
                retries = 1;
                long again = prima_async_reopen_recovery(session);
                if (again < 0) {
                    prima_async_forget_store(session);
                    *result = done ? (long)done : -PRIMA_ERRNO_EIO;
                    return -1;
                }
                continue;
            }
            session->async_tail = seq;
            session->async_next_seq = seq + 1;
            prima_async_forget_store(session);
            *result = done ? (long)done : -PRIMA_ERRNO_EIO;
            return -1;
        }
        /* Query failed (e.g. receive error): outcome not provable. */
        session->async_next_seq = seq + 1;
        prima_async_forget_store(session);
        *result = done ? (long)done : -PRIMA_ERRNO_EIO;
        return -1;
    }
    uint32_t status = prima_bulk_get(page + 56);
    unsigned received = prima_bulk_get(page + 60);
    if (status || received > count) {
        *result = done ? (long)done : status ? -(long)status : -PRIMA_ERRNO_EINVAL;
        return -1;
    }
    if (!writing)
        for (unsigned i = 0; i < received; i++)
            bytes[done + i] = page[PRIMA_BULK_DATA + i];
    *result = (long)(done + received);
    /* A short transfer ends the loop; a full page continues. */
    return received == count ? 0 : -1;
}

/* Mask signals during ownership: a handler may issue I/O on this same Task. */
static long prima_bulk_transfer(int handle, void *buffer, unsigned long length,
                                uint64_t offset, int writing, int positional) {
    uint64_t mask, blocked = ~PRIMA_UNMASKABLE;
    long result = prima_rt_sigprocmask(PRIMA_SIG_SETMASK, &blocked, &mask, 8);
    if (result < 0) return result;
#ifdef PRIMA_ASYNC_PROBE
    /* The frozen v2 async probe image drives ordinary and recovery sessions
     * explicitly; its default fixture write keeps the legacy session so probe
     * sequence expectations stay byte-identical. Production builds use the
     * recovery session below. */
    result = prima_async_open();
#else
    result = prima_async_open_recovery();
#endif
    if (result < 0) goto restore;
    struct prima_session *session = prima_session_current();
    if (session->async_desync) { result = -PRIMA_ERRNO_EIO; goto restore; }
    unsigned char *bytes = buffer;
    unsigned long done = 0;
    do {
        unsigned long count = length - done;
        if (count > PRIMA_BULK_CAPACITY) count = PRIMA_BULK_CAPACITY;
        if (prima_async_transfer_batch(session, handle, bytes, count, done, offset,
                                       writing, positional, &result) < 0)
            break;
        done = (unsigned long)result;
    } while (done < length);
restore:
    (void)prima_rt_sigprocmask(PRIMA_SIG_SETMASK, &mask, 0, 8);
    return result;
}
