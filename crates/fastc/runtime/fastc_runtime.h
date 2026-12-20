/* FastC Runtime Header
 *
 * Portability: this header is C11 + a small slice of POSIX (`unistd.h`'s
 * `access`, `sys/stat.h`'s `stat`, `time.h`'s `time`, `stdlib.h`'s
 * `getenv`; for `mod fs` also `open`, `lstat`, `mkdir`, `rmdir`,
 * `unlink`, `rename` and `dirent.h`). All eight v1.9 cross-compile
 * targets (aarch64/x86_64 × linux-musl/linux-gnu, aarch64/x86_64-macos,
 * wasm32-wasi, riscv64-linux-musl) provide that surface via their
 * bundled libc. `posix_spawnp` (for `mod proc`) is used everywhere
 * except wasm32-wasi, which has no processes.
 *
 * The Windows-msvc target is deliberately *not* in the v1.9 set — its
 * different ABI (no POSIX `access`, `_stat` instead of `stat`) needs
 * its own `#ifdef _WIN32` wrappers and a real user request. See
 * docs/cross-compile.md for the current matrix.
 */
#ifndef FASTC_RUNTIME_H
#define FASTC_RUNTIME_H

/* glibc and musl hide the POSIX/XSI surface above (S_IFMT, getaddrinfo,
 * struct addrinfo) under strict -std=c11. Ask for it explicitly; this
 * must precede the first system include in the translation unit. */
#if (defined(__linux__) || defined(__wasi__)) && !defined(_DEFAULT_SOURCE)
#define _DEFAULT_SOURCE 1
#endif

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <stdio.h>

/* Trap handler - abort on safety violation (integer overflow,
 * out-of-bounds index, division by zero, failed unwrap). */
static inline _Noreturn void fc_trap(void) {
    fputs("fastc: runtime safety check failed (integer overflow, out-of-bounds "
          "index, division by zero or failed unwrap); aborting\n", stderr);
    abort();
}

/* A @requires / @ensures clause that was not proven at compile time
 * evaluated to false. `what` names the obligation ID (the one
 * `fastc prove` reports), the clause and the function. */
static inline _Noreturn void fc_contract_fail(const char* what) {
    fputs("fastc: contract violated: ", stderr);
    fputs(what, stderr);
    fputc('\n', stderr);
    abort();
}

/* Allocator stubs - users may replace */
static inline void* fc_alloc(size_t size, size_t align) {
    (void)align; /* C11 aligned_alloc if needed */
    return malloc(size);
}

static inline void fc_free(void* ptr) {
    free(ptr);
}

/* Stdout helpers: accept const uint8_t* so the prelude can keep its
 * raw(u8) signatures without triggering -Wpointer-sign under -Werror
 * when the underlying libc functions want plain `char*`. */
static inline int fc_puts_u8(const uint8_t* s) {
    return puts((const char*)s);
}

static inline int fc_putchar(int c) {
    return putchar(c);
}

/* Format and write a signed 32-bit integer in base 10. Returns the
 * number of bytes written, mirroring printf's return contract. Used
 * by the prelude's `io::print_int` helper. Manual loop instead of
 * snprintf because the latter pulls in a *lot* of libc surface; this
 * keeps the runtime header free of <inttypes.h> and friends. */
static inline int fc_print_i32(int32_t n) {
    if (n == 0) {
        putchar('0');
        return 1;
    }
    int written = 0;
    /* The magnitude, unsigned: -n overflows for INT32_MIN. */
    uint32_t u = (uint32_t)n;
    if (n < 0) {
        putchar('-');
        written++;
        u = 0u - u;
    }
    char buf[12]; /* INT32_MIN absolute value is 10 digits + sign */
    int len = 0;
    while (u > 0) {
        buf[len++] = (char)('0' + (u % 10));
        u /= 10;
    }
    while (len > 0) {
        putchar(buf[--len]);
        written++;
    }
    return written;
}

/* Format and write a signed 64-bit integer in base 10. Same shape
 * as fc_print_i32 but wide enough for sums that exceed INT32_MAX
 * (e.g. the T4 / T5 cross-language overflow benchmark). */
static inline int fc_print_i64(int64_t n) {
    if (n == 0) {
        putchar('0');
        return 1;
    }
    int written = 0;
    /* The magnitude, unsigned: -n overflows for INT64_MIN. */
    uint64_t v = (uint64_t)n;
    if (n < 0) {
        putchar('-');
        written++;
        v = 0u - v;
    }
    char buf[24]; /* INT64_MIN absolute value is 19 digits + sign */
    int len = 0;
    while (v > 0) {
        buf[len++] = (char)('0' + (v % 10));
        v /= 10;
    }
    while (len > 0) {
        putchar(buf[--len]);
        written++;
    }
    return written;
}

/* Read a signed 32-bit integer from stdin via libc scanf. Returns 0
 * on parse failure (which is indistinguishable from a successful "0"
 * read — callers needing finer granularity should use the
 * `fc_read_i32_ok` variant below). Closes the v1 gap that prevented
 * the benchmark's T2 (is_prime) and T3 (json_token) from being
 * solvable in fastC at all. Cap-free because stdin is treated as the
 * same kind of ambient resource as stdout via `io::println`. A
 * follow-up sub-slice will introduce `CapStdinRead` if the
 * capability story tightens. */
static inline int32_t fc_read_i32(void) {
    /* Read wide and range-check: `%d` on a value outside int32_t is
     * undefined. Out of range reads as a parse failure. */
    long long n = 0;
    if (scanf("%lld", &n) != 1) return 0;
    if (n < INT32_MIN || n > INT32_MAX) return 0;
    return (int32_t)n;
}

/* Read a signed 64-bit integer from stdin. Same cap-free policy as
 * fc_read_i32. */
static inline int64_t fc_read_i64(void) {
    long long n = 0;
    if (scanf("%lld", &n) != 1) return 0;
    return (int64_t)n;
}

/* Current Unix epoch in seconds. Wraps libc `time(NULL)` so the
 * fastC `time::now` binding doesn't need to construct a NULL raw
 * pointer (which the type system doesn't expose cleanly today).
 * Returns int64_t for cross-platform stability — libc `time_t` is
 * platform-defined and we widen here. Used by `mod time` in the
 * prelude; the capability check happens at the fastC level so this
 * helper itself is unprivileged. */
#include <time.h>
static inline int64_t fc_time_now(void) {
    return (int64_t)time(NULL);
}

/* Current Unix epoch in milliseconds, from CLOCK_REALTIME. Floors
 * correctly before 1970 because tv_nsec is always non-negative. Falls
 * back to whole seconds if the clock is unavailable. Used by
 * `time::now_ms`. */
static inline int64_t fc_time_now_ms(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0) {
        return (int64_t)time(NULL) * 1000;
    }
    return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000);
}

/* Nanoseconds from CLOCK_MONOTONIC: never goes backwards, unrelated
 * to the wall clock. Returns 0 if the clock is unavailable. Used by
 * `time::monotonic_ns`. */
static inline uint64_t fc_time_monotonic_ns(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
        return 0;
    }
    return (uint64_t)ts.tv_sec * 1000000000u + (uint64_t)ts.tv_nsec;
}

/* Look up an environment variable by null-terminated key. Returns
 * the raw byte pointer libc gives us (which may be NULL when the
 * variable isn't set). Used by `mod env::get`; the cap check
 * happens at the fastC level so this helper itself is unprivileged.
 *
 * `getenv` returns `char*`; we cast to `const uint8_t*` to match
 * the fastC `raw(u8)` surface and avoid -Wpointer-sign noise. */
static inline const uint8_t* fc_env_get(const uint8_t* key) {
    return (const uint8_t*)getenv((const char*)key);
}

/* File existence check. Returns 1 if the path is reachable via
 * libc `access(..., F_OK)`, 0 otherwise. Used by `mod fs::exists`;
 * the cap check happens at the fastC level. */
#include <unistd.h>
static inline int32_t fc_fs_exists(const uint8_t* path) {
    return access((const char*)path, F_OK) == 0 ? 1 : 0;
}

/* Byte-size of a regular file. Returns -1 if the path can't be
 * stat'd or isn't a regular file. Used by `mod fs::size_bytes`;
 * widens to int64_t so the fastC binding doesn't have to worry
 * about libc off_t portability. */
#include <sys/stat.h>
static inline int64_t fc_fs_size_bytes(const uint8_t* path) {
    struct stat st;
    if (stat((const char*)path, &st) != 0) return -1;
    /* Only count regular files; directories/sockets/etc are not
     * what callers asking for a byte count want. */
    if ((st.st_mode & S_IFMT) != S_IFREG) return -1;
    return (int64_t)st.st_size;
}

/* ---- Whole-file I/O, directories, stdio streams and process spawning
 * (fastC#66, #67, #73, #68). ----
 *
 * The fastC bindings are `mod fs`, `mod io` and `mod proc` in the
 * prelude. Every fs helper is reached only through a function that takes
 * `CapFsRead` or `CapFsWrite`, every proc helper through `CapProcSpawn`;
 * the capability check happens at the fastC level, so these helpers are
 * unprivileged. The stdio helpers are ambient, like `io::println`.
 *
 * Paths and buffers arrive as (pointer, length) pairs because a fastC
 * `Str` is not NUL-terminated. A path containing a NUL byte is rejected
 * (FC_FS_INVALID_PATH) instead of being silently truncated. Buffers
 * handed back through `uint8_t** out` are malloc'd: fastC wraps them in a
 * `Vec[u8]` that `vec::release` frees.
 *
 * Errors: each fs helper stores an FC_FS_* code in `fc_fs_err` (0 on
 * success), read back by `fs::last_error`; proc helpers do the same in
 * `fc_proc_err`. Both are process-wide, like errno before threads.
 *
 * POSIX open/opendir/lstat/mkdir/rmdir/unlink/rename exist on every
 * cross-compile target, wasm32-wasi included (wasi-libc). Spawning does
 * not exist on WASI: there `fc_proc_spawn` fails with FC_PROC_UNSUPPORTED. */
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <dirent.h>
#ifndef __wasi__
#include <spawn.h>
#include <sys/wait.h>
extern char** environ;
#endif

/* Mirrors `enum FsError` in the prelude, in declaration order. */
#define FC_FS_OK 0
#define FC_FS_NOT_FOUND 1
#define FC_FS_PERMISSION_DENIED 2
#define FC_FS_ALREADY_EXISTS 3
#define FC_FS_IS_DIRECTORY 4
#define FC_FS_NOT_DIRECTORY 5
#define FC_FS_NOT_EMPTY 6
#define FC_FS_TOO_LARGE 7
#define FC_FS_INVALID_PATH 8
#define FC_FS_UNSUPPORTED 9
#define FC_FS_OTHER 10

/* Mirrors `enum ProcError` in the prelude, in declaration order. */
#define FC_PROC_OK 0
#define FC_PROC_NOT_FOUND 1
#define FC_PROC_PERMISSION_DENIED 2
#define FC_PROC_TOO_LARGE 3
#define FC_PROC_INVALID_ARGUMENT 4
#define FC_PROC_UNSUPPORTED 5
#define FC_PROC_OTHER 6

static int32_t fc_fs_err = FC_FS_OK;
static int32_t fc_proc_err = FC_PROC_OK;

/* A null `uint8_t*`, to initialise the out-pointers below from fastC. */
static inline uint8_t* fc_rawm_null(void) {
    return (uint8_t*)0;
}

static inline int32_t fc_fs_last_error(void) {
    return fc_fs_err;
}

static inline int32_t fc_proc_last_error(void) {
    return fc_proc_err;
}

static inline int32_t fc_fs_code_of_errno(int e) {
    switch (e) {
    case ENOENT: return FC_FS_NOT_FOUND;
    case EACCES: return FC_FS_PERMISSION_DENIED;
    case EPERM: return FC_FS_PERMISSION_DENIED;
    case EEXIST: return FC_FS_ALREADY_EXISTS;
    case EISDIR: return FC_FS_IS_DIRECTORY;
    case ENOTDIR: return FC_FS_NOT_DIRECTORY;
#if defined(ENOTEMPTY) && ENOTEMPTY != EEXIST
    case ENOTEMPTY: return FC_FS_NOT_EMPTY;
#endif
    case EFBIG: return FC_FS_TOO_LARGE;
    case ENAMETOOLONG: return FC_FS_INVALID_PATH;
    case ENOSYS: return FC_FS_UNSUPPORTED;
    default: return FC_FS_OTHER;
    }
}

/* Record the outcome of an fs call: `ok` clears the error, otherwise
 * the current errno is mapped. Returns 0 / -1 for tail calls. */
static inline int32_t fc_fs_done(int ok) {
    if (ok) {
        fc_fs_err = FC_FS_OK;
        return 0;
    }
    fc_fs_err = fc_fs_code_of_errno(errno);
    return -1;
}

/* NUL-terminated copy of a (pointer, length) path, or NULL (with
 * fc_fs_err set) if it holds a NUL byte or memory runs out. Free with
 * free(). An empty path is passed through; the OS reports ENOENT. */
static inline char* fc_fs_cpath(const uint8_t* p, size_t n) {
    if (n > 0 && memchr(p, 0, n) != NULL) {
        fc_fs_err = FC_FS_INVALID_PATH;
        return NULL;
    }
    char* s = (char*)malloc(n + 1);
    if (s == NULL) {
        fc_fs_err = FC_FS_OTHER;
        return NULL;
    }
    if (n > 0) memcpy(s, p, n);
    s[n] = '\0';
    return s;
}

/* Read `f` to EOF into a fresh malloc'd buffer. Returns 0 on success,
 * 1 if more than `max` bytes are available (nothing is returned; the
 * stream is left part-read), -1 on a read or allocation error. */
static inline int32_t fc_read_stream(FILE* f, size_t max, uint8_t** out, size_t* out_len) {
    size_t cap = 4096;
    size_t len = 0;
    uint8_t* buf = (uint8_t*)malloc(cap);
    if (buf == NULL) return -1;
    for (;;) {
        if (len == cap) {
            size_t ncap = cap * 2;
            uint8_t* nb = (uint8_t*)realloc(buf, ncap);
            if (nb == NULL) {
                free(buf);
                return -1;
            }
            buf = nb;
            cap = ncap;
        }
        size_t got = fread(buf + len, 1, cap - len, f);
        len += got;
        if (len > max) {
            free(buf);
            return 1;
        }
        if (got == 0) {
            if (ferror(f)) {
                free(buf);
                return -1;
            }
            break;
        }
    }
    *out = buf;
    *out_len = len;
    return 0;
}

/* Read a whole file. 0 on success with *out / *out_len set, -1 with
 * fc_fs_err set otherwise (FC_FS_TOO_LARGE past `max` bytes). */
static inline int32_t fc_fs_read_file(const uint8_t* p, size_t n, size_t max, uint8_t** out, size_t* out_len) {
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    struct stat st;
    if (stat(path, &st) != 0) {
        free(path);
        return fc_fs_done(0);
    }
    if (S_ISDIR(st.st_mode)) {
        free(path);
        fc_fs_err = FC_FS_IS_DIRECTORY;
        return -1;
    }
    if (S_ISREG(st.st_mode) && (uint64_t)st.st_size > (uint64_t)max) {
        free(path);
        fc_fs_err = FC_FS_TOO_LARGE;
        return -1;
    }
    FILE* f = fopen(path, "rb");
    free(path);
    if (f == NULL) return fc_fs_done(0);
    errno = 0;
    int32_t r = fc_read_stream(f, max, out, out_len);
    int e = errno;
    fclose(f);
    if (r == 1) {
        fc_fs_err = FC_FS_TOO_LARGE;
        return -1;
    }
    if (r != 0) {
        errno = e;
        return fc_fs_done(0);
    }
    return fc_fs_done(1);
}

/* Write `len` bytes to a file: `append` 0 creates or truncates, 1
 * creates or appends. New files get mode 0666 & ~umask. */
static inline int32_t fc_fs_write_file(const uint8_t* p, size_t n, const uint8_t* data, size_t len, int32_t append) {
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int flags = O_WRONLY | O_CREAT | (append ? O_APPEND : O_TRUNC);
    int fd = open(path, flags, 0666);
    free(path);
    if (fd < 0) return fc_fs_done(0);
    size_t done = 0;
    while (done < len) {
        ssize_t w = write(fd, data + done, len - done);
        if (w < 0) {
            if (errno == EINTR) continue;
            int e = errno;
            close(fd);
            errno = e;
            return fc_fs_done(0);
        }
        done += (size_t)w;
    }
    if (close(fd) != 0) return fc_fs_done(0);
    return fc_fs_done(1);
}

/* lstat: symlinks are reported, not followed. *kind is 0 file,
 * 1 directory, 2 symlink, 3 other (mirrors `enum FileKind`). */
static inline int32_t fc_fs_stat(const uint8_t* p, size_t n, uint64_t* size, int32_t* kind) {
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    struct stat st;
    int r = lstat(path, &st);
    free(path);
    if (r != 0) return fc_fs_done(0);
    *size = (uint64_t)st.st_size;
    if (S_ISREG(st.st_mode)) {
        *kind = 0;
    } else if (S_ISDIR(st.st_mode)) {
        *kind = 1;
    } else if (S_ISLNK(st.st_mode)) {
        *kind = 2;
    } else {
        *kind = 3;
    }
    return fc_fs_done(1);
}

/* mkdir (mode 0777 & ~umask), rmdir (empty directories only), unlink
 * and rename. 0 on success, -1 with fc_fs_err set. */
static inline int32_t fc_fs_mkdir(const uint8_t* p, size_t n) {
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int r = mkdir(path, 0777);
    free(path);
    return fc_fs_done(r == 0);
}

static inline int32_t fc_fs_rmdir(const uint8_t* p, size_t n) {
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int r = rmdir(path);
    free(path);
    return fc_fs_done(r == 0);
}

static inline int32_t fc_fs_unlink(const uint8_t* p, size_t n) {
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int r = unlink(path);
    free(path);
    return fc_fs_done(r == 0);
}

static inline int32_t fc_fs_rename(const uint8_t* p, size_t n, const uint8_t* q, size_t m) {
    char* from = fc_fs_cpath(p, n);
    if (from == NULL) return -1;
    char* to = fc_fs_cpath(q, m);
    if (to == NULL) {
        free(from);
        return -1;
    }
    int r = rename(from, to);
    free(from);
    free(to);
    return fc_fs_done(r == 0);
}

static inline int fc_fs_cmp_names(const void* a, const void* b) {
    return strcmp(*(const char* const*)a, *(const char* const*)b);
}

/* Directory listing: the entry names except "." and "..", sorted by
 * byte value (strcmp), joined into one malloc'd buffer with a NUL after
 * each name. 0 on success, -1 with fc_fs_err set. */
static inline int32_t fc_fs_list_dir(const uint8_t* p, size_t n, uint8_t** out, size_t* out_len) {
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    DIR* d = opendir(path);
    free(path);
    if (d == NULL) return fc_fs_done(0);
    size_t count = 0;
    size_t cap = 16;
    size_t total = 0;
    char** names = (char**)malloc(cap * sizeof(char*));
    int ok = names != NULL;
    int e = 0;
    while (ok) {
        /* readdir leaves errno alone at the end of the directory; other
         * calls in this loop may change it even when they succeed. */
        errno = 0;
        struct dirent* ent = readdir(d);
        if (ent == NULL) {
            e = errno;
            break;
        }
        const char* nm = ent->d_name;
        if (strcmp(nm, ".") == 0 || strcmp(nm, "..") == 0) continue;
        if (count == cap) {
            char** nn = (char**)realloc(names, cap * 2 * sizeof(char*));
            if (nn == NULL) {
                ok = 0;
                break;
            }
            names = nn;
            cap *= 2;
        }
        size_t l = strlen(nm);
        char* copy = (char*)malloc(l + 1);
        if (copy == NULL) {
            ok = 0;
            break;
        }
        memcpy(copy, nm, l + 1);
        names[count++] = copy;
        total += l + 1;
    }
    closedir(d);
    uint8_t* buf = NULL;
    if (ok && e == 0) {
        qsort(names, count, sizeof(char*), fc_fs_cmp_names);
        buf = (uint8_t*)malloc(total + 1);
        if (buf != NULL) {
            size_t at = 0;
            for (size_t i = 0; i < count; i++) {
                size_t l = strlen(names[i]);
                memcpy(buf + at, names[i], l + 1);
                at += l + 1;
            }
        }
    }
    for (size_t i = 0; i < count; i++) free(names[i]);
    free(names);
    if (buf == NULL) {
        errno = e;
        if (e == 0) fc_fs_err = FC_FS_OTHER;
        return e == 0 ? -1 : fc_fs_done(0);
    }
    *out = buf;
    *out_len = total;
    return fc_fs_done(1);
}

/* stdin: one byte (EOF -> -1), one line, or everything. They all read
 * through stdio's `stdin`, so they interleave correctly with
 * `io::read_int`. */
static inline int32_t fc_stdin_byte(void) {
    int c = getchar();
    return c == EOF ? -1 : (int32_t)c;
}

/* Next line without its "\n" or "\r\n". Returns 1 with *out set, 0 at
 * EOF (no bytes before it), -1 on a read or allocation error. A final
 * line without a newline is returned. Lines of any length are returned
 * whole. */
static inline int32_t fc_stdin_line(uint8_t** out, size_t* out_len) {
    size_t cap = 128;
    size_t len = 0;
    uint8_t* buf = (uint8_t*)malloc(cap);
    if (buf == NULL) return -1;
    int c;
    int any = 0;
    while ((c = getchar()) != EOF) {
        any = 1;
        if (c == '\n') break;
        if (len == cap) {
            uint8_t* nb = (uint8_t*)realloc(buf, cap * 2);
            if (nb == NULL) {
                free(buf);
                return -1;
            }
            buf = nb;
            cap *= 2;
        }
        buf[len++] = (uint8_t)c;
    }
    if (!any) {
        free(buf);
        return ferror(stdin) ? -1 : 0;
    }
    if (len > 0 && buf[len - 1] == '\r') len--;
    *out = buf;
    *out_len = len;
    return 1;
}

/* All of stdin: 0 with *out set, 1 past `max` bytes, -1 on error. */
static inline int32_t fc_stdin_all(size_t max, uint8_t** out, size_t* out_len) {
    return fc_read_stream(stdin, max, out, out_len);
}

/* Unformatted writes of (pointer, length) bytes and C strings. */
static inline void fc_stdout_write(const uint8_t* p, size_t n) {
    if (n > 0) fwrite(p, 1, n, stdout);
}

static inline void fc_stderr_write(const uint8_t* p, size_t n) {
    if (n > 0) fwrite(p, 1, n, stderr);
}

static inline void fc_stderr_puts(const uint8_t* s) {
    fputs((const char*)s, stderr);
}

static inline void fc_stderr_i64(int64_t n) {
    char buf[24];
    int len = 0;
    uint64_t v = n < 0 ? (uint64_t)0 - (uint64_t)n : (uint64_t)n;
    do {
        buf[len++] = (char)('0' + (int)(v % 10));
        v /= 10;
    } while (v > 0);
    if (n < 0) fputc('-', stderr);
    while (len > 0) fputc(buf[--len], stderr);
}

/* Spawn a program with an explicit argv, never through a shell.
 *
 * `argv_buf` holds `argc` NUL-terminated strings back to back; the
 * first is the program, looked up on PATH like execvp. stdin and
 * stderr are inherited. With `capture` 0 stdout is inherited too; with
 * 1 it is read into a malloc'd *out / *out_len, up to `max` bytes (the
 * rest is drained and discarded, and the call fails with
 * FC_PROC_TOO_LARGE after the child exits). Waits for the child. On
 * return 0, *code is the exit status (or -1) and *sig the terminating
 * signal (or 0). -1 with fc_proc_err set otherwise. Our stdout and
 * stderr are flushed first so output stays in order. */
static inline int32_t fc_proc_spawn(const uint8_t* argv_buf, size_t argv_len, int32_t argc, int32_t capture, size_t max, uint8_t** out, size_t* out_len, int32_t* code, int32_t* sig) {
#ifdef __wasi__
    (void)argv_buf; (void)argv_len; (void)argc; (void)capture; (void)max;
    (void)out; (void)out_len; (void)code; (void)sig;
    fc_proc_err = FC_PROC_UNSUPPORTED;
    return -1;
#else
    if (argc < 1 || argv_len == 0 || argv_buf[argv_len - 1] != 0) {
        fc_proc_err = FC_PROC_INVALID_ARGUMENT;
        return -1;
    }
    char* strs = (char*)malloc(argv_len);
    char** argv = (char**)malloc(((size_t)argc + 1) * sizeof(char*));
    if (strs == NULL || argv == NULL) {
        free(strs);
        free(argv);
        fc_proc_err = FC_PROC_OTHER;
        return -1;
    }
    memcpy(strs, argv_buf, argv_len);
    size_t at = 0;
    for (int32_t i = 0; i < argc; i++) {
        if (at >= argv_len) {
            free(strs);
            free(argv);
            fc_proc_err = FC_PROC_INVALID_ARGUMENT;
            return -1;
        }
        argv[i] = strs + at;
        at += strlen(strs + at) + 1;
    }
    argv[argc] = NULL;
    if (at != argv_len || argv[0][0] == '\0') {
        fc_proc_err = argv[0][0] == '\0' ? FC_PROC_NOT_FOUND : FC_PROC_INVALID_ARGUMENT;
        free(strs);
        free(argv);
        return -1;
    }
    int fds[2] = {-1, -1};
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_t* fap = NULL;
    if (capture) {
        if (pipe(fds) != 0) {
            free(strs);
            free(argv);
            fc_proc_err = FC_PROC_OTHER;
            return -1;
        }
        posix_spawn_file_actions_init(&fa);
        posix_spawn_file_actions_addclose(&fa, fds[0]);
        posix_spawn_file_actions_adddup2(&fa, fds[1], 1);
        posix_spawn_file_actions_addclose(&fa, fds[1]);
        fap = &fa;
    }
    fflush(stdout);
    fflush(stderr);
    pid_t pid;
    int rc = posix_spawnp(&pid, argv[0], fap, NULL, argv, environ);
    free(strs);
    free(argv);
    if (fap != NULL) {
        posix_spawn_file_actions_destroy(&fa);
        close(fds[1]);
    }
    if (rc != 0) {
        if (capture) close(fds[0]);
        fc_proc_err = rc == ENOENT || rc == ENOTDIR ? FC_PROC_NOT_FOUND
                    : (rc == EACCES || rc == EPERM) ? FC_PROC_PERMISSION_DENIED
                    : FC_PROC_OTHER;
        return -1;
    }
    int32_t read_rc = 0;
    uint8_t* buf = NULL;
    size_t len = 0;
    if (capture) {
        FILE* f = fdopen(fds[0], "rb");
        if (f == NULL) {
            close(fds[0]);
            read_rc = -1;
        } else {
            read_rc = fc_read_stream(f, max, &buf, &len);
            if (read_rc == 1) {
                char sink[4096];
                while (fread(sink, 1, sizeof sink, f) > 0) {}
            }
            fclose(f);
        }
    }
    int status = 0;
    pid_t w;
    do {
        w = waitpid(pid, &status, 0);
    } while (w < 0 && errno == EINTR);
    if (w < 0 || read_rc != 0) {
        free(buf);
        fc_proc_err = read_rc == 1 ? FC_PROC_TOO_LARGE : FC_PROC_OTHER;
        return -1;
    }
    if (WIFEXITED(status)) {
        *code = (int32_t)WEXITSTATUS(status);
        *sig = 0;
    } else if (WIFSIGNALED(status)) {
        *code = -1;
        *sig = (int32_t)WTERMSIG(status);
    } else {
        *code = -1;
        *sig = 0;
    }
    if (capture) {
        *out = buf;
        *out_len = len;
    }
    fc_proc_err = FC_PROC_OK;
    return 0;
#endif
}

/* OS entropy. Fills `buf` with `n` bytes from the operating system's
 * cryptographically secure source and returns 0, or returns -1 if no
 * source is available or it fails. Used by `rand::fill_bytes` (and so
 * `uuid::v4`) and to seed the LCG below; the capability check is at
 * the fastC level.
 *
 *   Linux (glibc >= 2.25, musl):  getrandom(2)
 *   macOS, iOS, *BSD:             arc4random_buf(3)
 *   WASI:                         random_get
 *   anything else:                -1 (callers trap) */
#if defined(__wasi__)
#include <wasi/api.h>
#elif defined(__linux__)
#include <errno.h>
#include <sys/random.h>
#endif
static inline int32_t fc_os_entropy(uint8_t* buf, size_t n) {
#if defined(__wasi__)
    return __wasi_random_get(buf, (__wasi_size_t)n) == 0 ? 0 : -1;
#elif defined(__linux__)
    size_t done = 0;
    while (done < n) {
        ssize_t got = getrandom(buf + done, n - done, 0);
        if (got < 0) {
            if (errno == EINTR) continue;
            return -1;
        }
        done += (size_t)got;
    }
    return 0;
#elif defined(__APPLE__) || defined(__FreeBSD__) || defined(__OpenBSD__) || \
      defined(__NetBSD__) || defined(__DragonFly__)
    arc4random_buf(buf, n);
    return 0;
#else
    (void)buf;
    (void)n;
    return -1;
#endif
}

/* `fc_os_entropy`, trapping instead of returning on failure, so no
 * caller can mistake an unfilled buffer for random bytes. */
static inline void fc_os_entropy_fill(uint8_t* buf, size_t n) {
    if (fc_os_entropy(buf, n) != 0) {
        fc_trap();
    }
}

/* Seedable linear-congruential PRNG behind `rand::next_u32`. Single
 * global state so the fastC binding doesn't have to thread a struct
 * around. Constants are Numerical Recipes' values (a=1664525,
 * c=1013904223), a full-period 2^32 cycle.
 *
 * NOT cryptographically secure: 32 bits of state, and each output
 * reveals the state. Until `rand::seed` is called, the state is seeded
 * from OS entropy on first use, so unseeded runs differ; after
 * `rand::seed(s)` the stream is reproducible. If no entropy source is
 * available the unseeded state falls back to the clock and a stack
 * address. */
static uint32_t fc_rand_state = 1;
static bool fc_rand_seeded = false;

static inline void fc_rand_seed(uint32_t seed) {
    fc_rand_state = seed;
    fc_rand_seeded = true;
}

static inline uint32_t fc_rand_u32(void) {
    if (!fc_rand_seeded) {
        uint32_t s = 0;
        if (fc_os_entropy((uint8_t*)&s, sizeof s) != 0) {
            s = (uint32_t)time(NULL) ^ (uint32_t)(uintptr_t)&s;
        }
        fc_rand_seed(s);
    }
    fc_rand_state = fc_rand_state * 1664525u + 1013904223u;
    return fc_rand_state;
}

/* Memory copy */
static inline void fc_memcpy(void* dst, const void* src, size_t n) {
    unsigned char* d = (unsigned char*)dst;
    const unsigned char* s = (const unsigned char*)src;
    while (n--) {
        *d++ = *s++;
    }
}

/* Unaligned read helpers - use memcpy for safe unaligned access */
static inline uint16_t fc_read_u16_unaligned(const void* ptr) {
    uint16_t val;
    fc_memcpy(&val, ptr, sizeof(val));
    return val;
}

static inline uint32_t fc_read_u32_unaligned(const void* ptr) {
    uint32_t val;
    fc_memcpy(&val, ptr, sizeof(val));
    return val;
}

static inline uint64_t fc_read_u64_unaligned(const void* ptr) {
    uint64_t val;
    fc_memcpy(&val, ptr, sizeof(val));
    return val;
}

/* Unaligned write helpers */
static inline void fc_write_u16_unaligned(void* ptr, uint16_t val) {
    fc_memcpy(ptr, &val, sizeof(val));
}

static inline void fc_write_u32_unaligned(void* ptr, uint32_t val) {
    fc_memcpy(ptr, &val, sizeof(val));
}

static inline void fc_write_u64_unaligned(void* ptr, uint64_t val) {
    fc_memcpy(ptr, &val, sizeof(val));
}

/* Command-line argv access.
 *
 * fastC's `fn main() -> i32` takes no arguments. To expose argv to user
 * code, the emit pass renames the user's body to `fc_user_main` and
 * generates a wrapper `int main(int argc, char** argv)` that calls
 * `fc_args_init` before invoking it. The user-facing surface lives in
 * `mod cli` in the prelude.
 *
 * `_fastc_argv` is a `char**` pointer to libc's argv array — its
 * lifetime matches the process, so we can stash the pointer for the
 * full run without copying. The lookup is bounds-checked to return
 * NULL for out-of-range indices, which `mod cli` translates to
 * "missing argument".
 */
static int _fastc_argc = 0;
static char** _fastc_argv = (char**)0;

static inline void fc_args_init(int argc, char** argv) {
    _fastc_argc = argc;
    _fastc_argv = argv;
}

static inline int32_t fc_args_count(void) {
    return (int32_t)_fastc_argc;
}

static inline const uint8_t* fc_args_at(int32_t i) {
    if (i < 0 || i >= _fastc_argc || _fastc_argv == (char**)0) {
        return (const uint8_t*)0;
    }
    return (const uint8_t*)_fastc_argv[i];
}

/* Advance a `const uint8_t*` by one byte. fastC's `raw(u8)` type
 * doesn't expose pointer-add directly today; `mod cli` uses this
 * helper to walk past a flag prefix to land on its value. */
static inline const uint8_t* fc_raw_step(const uint8_t* p) {
    if (p == (const uint8_t*)0) return p;
    return p + 1;
}

/* Null-pointer helpers. fastC has no `cast(raw(u8), 0)` syntax yet
 * (the type system rejects integer→pointer casts), so callers that
 * need to spell "NULL" or null-check a pointer go through these. */
static inline const uint8_t* fc_raw_null(void) {
    return (const uint8_t*)0;
}

static inline bool fc_raw_is_null(const uint8_t* p) {
    return p == (const uint8_t*)0;
}

/* TCP socket primitives for `mod http`.
 *
 * Thin POSIX-socket wrappers used by the stage-1.8 `fastc-core/http`
 * launch-set preview. The fastC bindings live in `mod http` and gate
 * every call on a `CapNetConnect` capability so the type system
 * tracks "this code reaches the network."
 *
 * Portability: POSIX `socket` / `connect` / `send` / `recv` /
 * `close` are available on every v1.9 cross-compile target EXCEPT
 * wasm32-wasi. wasi-libc ships `<sys/socket.h>` (since 2024) but the
 * actual `socket()` / `connect()` symbols aren't linkable — WASI
 * Preview 1 has no synchronous BSD-socket equivalent and Preview 2's
 * `wasi:sockets` is a different API that needs a separate binding.
 * For now we gate the body on `!__wasi__`; the fastC `mod http`
 * binding compiles fine for WASI but calling it links against weak
 * stubs (defined further down) that return -1.
 */
#ifndef __wasi__
#include <sys/socket.h>
#include <netinet/in.h>
#include <netdb.h>
#include <string.h>
#include <errno.h>
#endif
#include <unistd.h>

/* Open a TCP connection to `host:port`. Returns the socket fd, or
 * -1 on resolve/connect failure. `host` is a null-terminated cstr
 * (e.g. "example.com" or "127.0.0.1"); `port` is the IP port.
 *
 * On wasm32-wasi this is a stub that always returns -1 (see the
 * portability note above). User code can still link, and the
 * fastC `http::get_status` binding still type-checks; the call
 * just fails at runtime with status -1. */
#ifndef __wasi__
static inline int32_t fc_net_connect_tcp(const uint8_t* host, int32_t port) {
    struct addrinfo hints;
    struct addrinfo* res = (struct addrinfo*)0;
    struct addrinfo* p;
    memset(&hints, 0, sizeof(hints));
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    char port_str[8];
    snprintf(port_str, sizeof(port_str), "%d", (int)port);
    if (getaddrinfo((const char*)host, port_str, &hints, &res) != 0) {
        return -1;
    }
    int sock = -1;
    for (p = res; p != (struct addrinfo*)0; p = p->ai_next) {
        sock = socket(p->ai_family, p->ai_socktype, p->ai_protocol);
        if (sock < 0) continue;
        if (connect(sock, p->ai_addr, p->ai_addrlen) == 0) break;
        close(sock);
        sock = -1;
    }
    freeaddrinfo(res);
    return (int32_t)sock;
}

static inline int32_t fc_net_send(int32_t fd, const uint8_t* buf, int32_t len) {
    if (fd < 0 || len <= 0) return -1;
    ssize_t n = send((int)fd, buf, (size_t)len, 0);
    return (int32_t)n;
}

static inline int32_t fc_net_recv(int32_t fd, uint8_t* buf, int32_t cap) {
    if (fd < 0 || cap <= 0) return -1;
    ssize_t n = recv((int)fd, buf, (size_t)cap, 0);
    return (int32_t)n;
}

static inline void fc_net_close(int32_t fd) {
    if (fd >= 0) close((int)fd);
}
#else
/* wasm32-wasi stubs: same signatures, always-fail behaviour. The
 * `(void)<arg>` casts silence -Wunused-parameter under -Werror. */
static inline int32_t fc_net_connect_tcp(const uint8_t* host, int32_t port) {
    (void)host; (void)port; return -1;
}
static inline int32_t fc_net_send(int32_t fd, const uint8_t* buf, int32_t len) {
    (void)fd; (void)buf; (void)len; return -1;
}
static inline int32_t fc_net_recv(int32_t fd, uint8_t* buf, int32_t cap) {
    (void)fd; (void)buf; (void)cap; return -1;
}
static inline void fc_net_close(int32_t fd) {
    (void)fd;
}
#endif

/* Test-only accumulator used by examples that need a side-effect
 * sink before closures with captured state exist. Three helpers:
 *   - fc_test_acc_reset(): clear the slot
 *   - fc_test_acc_add(int32_t): add to the slot
 *   - fc_test_acc_get(): read the slot back
 * The state is a file-static int32_t so the helpers are self-contained.
 * Removed once closures land. */
static int32_t fc_test_accumulator_slot = 0;

static inline void fc_test_acc_reset(void) {
    fc_test_accumulator_slot = 0;
}

static inline void fc_test_acc_add(int32_t x) {
    fc_test_accumulator_slot += x;
}

static inline int32_t fc_test_acc_get(void) {
    return fc_test_accumulator_slot;
}

/* Slice type macro */
#define FC_DEFINE_SLICE(T, name) \
    typedef struct { T* data; size_t len; } name

/* Common slice types */
FC_DEFINE_SLICE(uint8_t, fc_slice_uint8_t);
FC_DEFINE_SLICE(int8_t, fc_slice_int8_t);
FC_DEFINE_SLICE(uint16_t, fc_slice_uint16_t);
FC_DEFINE_SLICE(int16_t, fc_slice_int16_t);
FC_DEFINE_SLICE(uint32_t, fc_slice_uint32_t);
FC_DEFINE_SLICE(int32_t, fc_slice_int32_t);
FC_DEFINE_SLICE(uint64_t, fc_slice_uint64_t);
FC_DEFINE_SLICE(int64_t, fc_slice_int64_t);
FC_DEFINE_SLICE(float, fc_slice_float);
FC_DEFINE_SLICE(double, fc_slice_double);

#endif /* FASTC_RUNTIME_H */
