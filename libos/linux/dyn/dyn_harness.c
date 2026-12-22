/* Linux guest exec harness for the 7-E dynamic contract. It asks the Linux
 * service to exec an unlisted dynamic path (must fail ENOENT), then execs the
 * whitelisted path whose service handler replaces this image with the frozen
 * dynamic interpreter. Raw Linux syscalls only; no libc. */
static long raw3(long number, long a0, long a1, long a2) {
    register long r10 __asm__("r10") = 0;
    register long r8 __asm__("r8") = 0;
    register long r9 __asm__("r9") = 0;
    __asm__ volatile("syscall"
                     : "+a"(number)
                     : "D"(a0), "S"(a1), "d"(a2), "r"(r10), "r"(r8), "r"(r9)
                     : "rcx", "r11", "memory");
    return number;
}

static char arg0[] = "dhello";
static char arg1[] = "dyn";
static char *argv[] = {arg0, arg1, 0};
static char env0[] = "LC_ALL=C";
static char *envp[] = {env0, 0};
static char unlisted[] = "/dyn/unlisted";
static char listed[] = "/dyn/dhello";

__asm__(
    ".global _start\n"
    ".type _start,@function\n"
    "_start:\n"
    "and $-16,%rsp\n"
    "call harness_main\n"
    "ud2\n"
);

void harness_main(void) {
    long bad = raw3(59, (long)unlisted, (long)argv, (long)envp);
    if (bad != -2) raw3(231, 101, 0, 0);
    long good = raw3(59, (long)listed, (long)argv, (long)envp);
    if (good != 0) raw3(231, 102, 0, 0);
    raw3(231, 103, 0, 0);
    for (;;) {}
}
