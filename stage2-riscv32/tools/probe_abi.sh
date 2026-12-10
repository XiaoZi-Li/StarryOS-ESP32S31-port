#!/usr/bin/env bash
# Probe which syscall numbers the riscv32 musl toolchain actually emits,
# and dump the user-visible struct layouts StarryOS must match.
set -e
TC="$HOME/starry-esp32s31/toolchains/riscv32-linux-musl-cross/bin"
CC="$TC/riscv32-linux-musl-gcc"
OBJDUMP="$TC/riscv32-linux-musl-objdump"

cat > /tmp/probe.c <<'EOF'
#define _GNU_SOURCE
#include <stddef.h>
#include <stdio.h>
#include <signal.h>
#include <sys/stat.h>
#include <sys/resource.h>
#include <sys/vfs.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <fcntl.h>

int main(void)
{
    int st = 0;
    struct stat sb;
    struct timespec ts;
    struct rusage ru;
    struct statfs sf;

    waitpid(-1, &st, 0);
    stat("/", &sb);
    lstat("/", &sb);
    fstat(0, &sb);
    clock_gettime(CLOCK_MONOTONIC, &ts);
    getrusage(RUSAGE_SELF, &ru);
    statfs("/", &sf);
    fcntl(0, F_GETFD);
    lseek(0, 0, SEEK_SET);

    printf("long=%zu time_t=%zu timeval=%zu\n",
           sizeof(long), sizeof(time_t), sizeof(struct timeval));
    printf("stat=%zu atim=%zu size=%zu ino=%zu mode=%zu nlink=%zu\n",
           sizeof sb, offsetof(struct stat, st_atim), offsetof(struct stat, st_size),
           offsetof(struct stat, st_ino), offsetof(struct stat, st_mode),
           offsetof(struct stat, st_nlink));
    printf("timespec=%zu nsec=%zu\n", sizeof ts, offsetof(struct timespec, tv_nsec));
    printf("rusage=%zu utime=%zu stime=%zu maxrss=%zu nivcsw=%zu\n", sizeof ru,
           offsetof(struct rusage, ru_utime), offsetof(struct rusage, ru_stime),
           offsetof(struct rusage, ru_maxrss), offsetof(struct rusage, ru_nivcsw));
    printf("statfs=%zu blocks=%zu bfree=%zu namelen=%zu\n", sizeof sf,
           offsetof(struct statfs, f_blocks), offsetof(struct statfs, f_bfree),
           offsetof(struct statfs, f_namelen));
    printf("siginfo=%zu\n", sizeof(siginfo_t));
    return 0;
}
EOF

"$CC" -static -O2 -o /tmp/probe /tmp/probe.c
"$OBJDUMP" -d /tmp/probe | grep -E 'li\s+a7|ecall' | head -60
echo "--- build ok ---"
