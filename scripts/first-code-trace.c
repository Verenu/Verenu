// Loaded into Verenu with LD_PRELOAD by scripts/first-code.mjs. Writes down each function
// of the program the first time it runs: every function starts with a breakpoint, which
// goes away when it is hit. x86-64 Linux only.
//
// FIRST_CODE_LIST: file with the 32-bit addresses of all functions, sorted.
// FIRST_CODE_OUT: where the addresses go, in the order they ran. The process number is
// added to the name. SIGUSR1 writes the file, and so does a normal end.
#define _GNU_SOURCE
#include <fcntl.h>
#include <link.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <ucontext.h>
#include <unistd.h>

#define BREAKPOINT 0xCC

static uintptr_t base, low, high;
static uint32_t *list, *order, count;
static uint8_t *first_byte;
static uint32_t used;
static char out[200];

static int find_program(struct dl_phdr_info *info, size_t size, void *data) {
    base = info->dlpi_addr;
    for (int i = 0; i < info->dlpi_phnum; i++) {
        const ElfW(Phdr) *part = &info->dlpi_phdr[i];
        if (part->p_type == PT_LOAD && (part->p_flags & PF_X)) {
            low = base + part->p_vaddr;
            high = low + part->p_memsz;
        }
    }
    return 1; // The program itself comes first.
}

static void write_down(int number) {
    char path[260];
    snprintf(path, sizeof path, "%s.%d", out, getpid());
    int file = open(path, O_CREAT | O_WRONLY | O_TRUNC, 0644);
    uint32_t ran = used < count ? used : count;
    if (file >= 0 && write(file, order, ran * 4) < 0) perror("first-code");
    close(file);
}

__attribute__((destructor)) static void end(void) {
    if (used) write_down(0);
}

static void hit(int number, siginfo_t *info, void *context) {
    greg_t *registers = ((ucontext_t *)context)->uc_mcontext.gregs;
    uintptr_t at = registers[REG_RIP] - 1;
    long from = 0, to = (long)count - 1;
    while (from <= to) {
        long middle = (from + to) / 2;
        if (list[middle] < at - base) from = middle + 1;
        else if (list[middle] > at - base) to = middle - 1;
        else {
            uint8_t was = __atomic_exchange_n((uint8_t *)at, first_byte[middle], __ATOMIC_SEQ_CST);
            if (was == BREAKPOINT && first_byte[middle] != BREAKPOINT) {
                uint32_t place = __atomic_fetch_add(&used, 1, __ATOMIC_SEQ_CST);
                if (place < count) order[place] = at - base;
            }
            registers[REG_RIP] = at;
            return;
        }
    }
    signal(SIGTRAP, SIG_DFL); // Not one of ours.
}

__attribute__((constructor)) static void begin(void) {
    char *path = getenv("FIRST_CODE_LIST"), program[300] = {0};
    if (!path || readlink("/proc/self/exe", program, sizeof program - 1) < 0 || !strcasestr(program, "verenu")) return;
    // The copy that shows the window. The one it turns into for the tray counts.
    if (getenv("FIRST_CODE_NEXT")) {
        unsetenv("FIRST_CODE_NEXT");
        return;
    }
    strncpy(out, getenv("FIRST_CODE_OUT"), sizeof out - 1);
    int file = open(path, O_RDONLY);
    struct stat info;
    if (file < 0 || fstat(file, &info)) return;
    count = info.st_size / 4;
    list = mmap(0, info.st_size, PROT_READ, MAP_PRIVATE, file, 0);
    order = mmap(0, info.st_size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    first_byte = malloc(count);
    close(file);
    dl_iterate_phdr(find_program, 0);
    struct sigaction action = {0};
    action.sa_sigaction = hit;
    action.sa_flags = SA_SIGINFO | SA_NODEFER | SA_RESTART;
    sigaction(SIGTRAP, &action, 0);
    signal(SIGUSR1, write_down);
    uintptr_t start = low & ~4095ul, end = (high + 4095) & ~4095ul;
    if (mprotect((void *)start, end - start, PROT_READ | PROT_WRITE | PROT_EXEC)) {
        perror("first-code");
        return;
    }
    for (uint32_t i = 0; i < count; i++) {
        uint8_t *at = (uint8_t *)(base + list[i]);
        first_byte[i] = *at;
        *at = BREAKPOINT;
    }
    unsetenv("FIRST_CODE_LIST");
    unsetenv("LD_PRELOAD");
}
