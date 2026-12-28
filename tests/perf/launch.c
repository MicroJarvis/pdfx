// Give each background diagnostic its own macOS responsible PID so that
// XPC services can be attributed independently of the terminal/IDE.
#include <spawn.h>
#include <stdio.h>
#include <unistd.h>
extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *, int);
extern char **environ;

int main(int argc, char **argv) {
    posix_spawnattr_t attr;
    if (argc < 2 || posix_spawnattr_init(&attr) ||
        posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETEXEC) ||
        responsibility_spawnattrs_setdisclaim(&attr, 1))
        return 2;
    return posix_spawn(NULL, argv[1], NULL, &attr, argv + 1, environ);
}
