/* P3-3 acceptance program for the direct v2 session matrix.
 *
 * Runs only in the V5 image (`PRIMA_ASYNC_PROBE`); each probe call prints one
 * `S9ASYNC|case=...;status=...` line so xtask can assert machine evidence for
 * queueing, rejection, cancellation and close without a Linux reference.
 * The first `write` opens the v2 session through the production data path. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdio.h>
#include <unistd.h>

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
#ifdef PRIMA_CRASH_POINT_PROBE
extern int prima_async_probe_crash_points(void);
#endif
#ifdef PRIMA_SUPERVISOR_DEATH_PROBE
extern int prima_async_probe_supervisor_death(void);
#endif
#ifdef PRIMA_SUPERVISOR_RESTART_PROBE
extern int prima_async_probe_supervisor_restart(void);
#endif
#ifdef PRIMA_SUPERVISOR_BUDGET_PROBE
extern int prima_async_probe_supervisor_budget(void);
#endif
#ifdef PRIMA_SUPERVISOR_HANDOFF_FAIL_PROBE
extern int prima_async_probe_supervisor_handoff_fail(void);
#endif
#ifdef PRIMA_SUPERVISOR_CRASH_PROBE
extern int prima_async_probe_supervisor_crash(void);
#endif
#ifdef PRIMA_SUPERVISOR_STORE_PROBE
extern int prima_async_probe_supervisor_store(void);
#endif
#ifdef PRIMA_MANAGER_RECOVERY_PROBE
extern int prima_async_probe_manager_recovery(void);
extern int prima_async_probe_manager_recovery_done(void);
#endif
extern int prima_async_probe_close(void);
#endif

extern int dynamic_recovery(int (*probe)(void));

#define ASYNC_PATH "/tmp/async-probe"

#define CASE(name, call) do { \
    int status = (call); \
    printf("S9ASYNC|case=%s;status=%d\n", name, status); \
    if (status) failed = 1; \
} while (0)

int main(void) {
    int failed = 0;
    int fd = open(ASYNC_PATH, O_CREAT | O_TRUNC | O_RDWR, 0600);
    if (fd < 0) {
        puts("S9ASYNC|case=fixture;status=1");
        return 1;
    }
    if (write(fd, "abcdef", 6) != 6)
        failed = 1;
#ifdef PRIMA_ASYNC_PROBE
#ifdef PRIMA_CRASH_POINT_PROBE
    CASE("crash_points_dynamic_tls", dynamic_recovery(prima_async_probe_crash_points));
#else
    CASE("open", prima_async_probe_open());
#ifdef PRIMA_SUPERVISOR_CRASH_PROBE
    CASE("supervisor_crash", prima_async_probe_supervisor_crash());
#endif
    CASE("merged", prima_async_probe_merged(fd));
    CASE("full", prima_async_probe_full());
    CASE("replay", prima_async_probe_replay());
    CASE("rewind", prima_async_probe_rewind());
    CASE("reserved", prima_async_probe_reserved(fd));
    CASE("cancel", prima_async_probe_cancel(fd));
    CASE("fair", prima_async_probe_fair(fd));
    CASE("death", prima_async_probe_death(fd));
    CASE("recovery", prima_async_probe_recovery());
    CASE("recovery_controls", prima_async_probe_recovery_controls());
    CASE("recovery_reconnect", prima_async_probe_recovery_reconnect());
#ifdef PRIMA_STORE_RESTART_PROBE
    CASE("recovery_restart", prima_async_probe_recovery_restart());
#endif
#ifdef PRIMA_MANAGER_RECOVERY_PROBE
    CASE("manager_restart_dynamic_tls", dynamic_recovery(prima_async_probe_manager_recovery));
#endif
#ifdef PRIMA_SUPERVISOR_STORE_PROBE
    CASE("supervisor_store", prima_async_probe_supervisor_store());
#endif
    CASE("close", prima_async_probe_close());
#endif
#else
    puts("S9ASYNC|case=build;status=1");
    failed = 1;
#endif
    printf("S9ASYNCDONE|fail=%d\n", failed);
#ifdef PRIMA_SUPERVISOR_DEATH_PROBE
    /* Manager self-destructs; supervisor death detection completes init. */
    (void)fd;
    return prima_async_probe_supervisor_death();
#elif defined(PRIMA_SUPERVISOR_RESTART_PROBE)
    (void)fd;
    return prima_async_probe_supervisor_restart();
#elif defined(PRIMA_SUPERVISOR_BUDGET_PROBE)
    (void)fd;
    return prima_async_probe_supervisor_budget();
#elif defined(PRIMA_SUPERVISOR_HANDOFF_FAIL_PROBE)
    (void)fd;
    return prima_async_probe_supervisor_handoff_fail();
#elif defined(PRIMA_MANAGER_RECOVERY_PROBE)
    /* The manager already restarted; notify the new manager and park while the
     * supervisor releases init with the FINISH marker. */
    (void)fd;
    if (failed)
        return failed;
    return prima_async_probe_manager_recovery_done();
#elif defined(PRIMA_STORE_RESTART_PROBE)
    /* The Store process is replaced in this image; the old local fd and path
     * cleanup belong to the pre-restart instance and are not asserted here. */
    (void)fd;
#else
    if (close(fd) != 0)
        failed = 1;
    if (unlink(ASYNC_PATH) != 0)
        failed = 1;
#endif
    return failed;
}
