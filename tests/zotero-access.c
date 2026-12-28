// Test-only macOS observation of the file entry points imported by our
// debug binaries. Emit labels, never filenames. Never open a sentinel.
#include <fcntl.h>
#include <sqlite3.h>
#include <stdarg.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define NOTE(s) ((void)write(STDERR_FILENO, "PDFX_ACCESS " s "\n", sizeof("PDFX_ACCESS " s "\n") - 1))
static void observe(const char *path, int access) {
    if (!path) return;
    const char *name = strrchr(path, '/');
    name = name ? name + 1 : path;
    if (!strncasecmp(name, "zotero.sqlite", 13)) {
        NOTE("forbidden");
    } else if (access == 1 && (!strcmp(name, "origin.pdf") ||
               !strcmp(name, "Copy 1.pdf") || !strcmp(name, "Other.pdf"))) {
        NOTE("pdf");
    } else if (access == 2 && !strcmp(name, "papers.sqlite")) {
        NOTE("catalog");
    } else if (access == 1 && !strcmp(name, "libpdfium.dylib")) {
        NOTE("engine");
    }
}
static int trace_open(const char *path, int flags, ...) {
    observe(path, 1);
    if (!(flags & O_CREAT)) return open(path, flags);
    va_list args;
    va_start(args, flags);
    int mode = va_arg(args, int);
    va_end(args);
    return open(path, flags, mode);
}
static int trace_stat(const char *path, struct stat *result) {
    observe(path, 0);
    return stat(path, result);
}
static int trace_lstat(const char *path, struct stat *result) {
    observe(path, 0);
    return lstat(path, result);
}
static int trace_sqlite(const char *path, sqlite3 **db, int flags, const char *vfs) {
    observe(path, 2);
    return sqlite3_open_v2(path, db, flags, vfs);
}
__attribute__((used, section("__DATA,__interpose")))
static const struct {const void *observer; const void *original;} bindings[] = {
    {trace_open, open}, {trace_stat, stat}, {trace_lstat, lstat}, {trace_sqlite, sqlite3_open_v2}
};
