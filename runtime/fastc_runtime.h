/* FastC Runtime Header
 *
 * Portability: this header is C11 plus, per platform:
 *
 *   POSIX (Linux, macOS, the BSDs, the cross-compile targets in
 *   docs/cross-compile.md): `access`, `stat`/`lstat`, `open`, `mkdir`,
 *   `rmdir`, `unlink`, `rename`, `dirent.h`, `clock_gettime`,
 *   `posix_spawnp` (not on wasm32-wasi, which has no processes), BSD
 *   sockets (not on wasm32-wasi) and `getrandom` / `arc4random_buf`.
 *
 *   Windows (since 1.4; MSVC `cl /std:c11`, clang-cl, and mingw-w64 gcc or
 *   clang): the same helpers over the CRT's wide-character functions
 *   (`_wstat64`, `_wfopen`, `_wopen`, `_wmkdir`, ...) and Win32
 *   (`FindFirstFileExW`, `MoveFileExW`, `CreateProcessW`,
 *   `QueryPerformanceCounter`, Winsock 2, `rand_s`). Paths, environment
 *   variables and arguments are UTF-8 on the fastC side and converted to
 *   and from UTF-16 here. Winsock needs `ws2_32`: MSVC and clang-cl link
 *   it through a `#pragma comment(lib)`, mingw needs `-lws2_32` (which
 *   `fastc build` passes).
 *
 * The capability checks are all at the fastC level; nothing here differs
 * in what a program may do, only in how the OS is asked to do it.
 */
#ifndef FASTC_RUNTIME_H
#define FASTC_RUNTIME_H

/* Process-wide runtime state (program arguments, the random generator,
 * ...). A program compiled as one translation unit keeps each variable
 * `static`. A program split into units (`fastc build`, RFC 0015) defines
 * FC_SPLIT_UNITS: each variable is then declared `extern` in every unit
 * and defined once, in the unit that also defines FC_RUNTIME_STATE_DEFINE,
 * so all units share it. */
#if defined(FC_SPLIT_UNITS)
#if defined(FC_RUNTIME_STATE_DEFINE)
#define FC_STATE(decl, init) decl = init
#else
#define FC_STATE(decl, init) extern decl
#endif
#else
#define FC_STATE(decl, init) static decl = init
#endif

/* glibc and musl hide the POSIX/XSI surface above (S_IFMT, getaddrinfo,
 * struct addrinfo) under strict -std=c11. Ask for it explicitly; this
 * must precede the first system include in the translation unit. */
#if (defined(__linux__) || defined(__wasi__)) && !defined(_DEFAULT_SOURCE)
#define _DEFAULT_SOURCE 1
#endif

#if defined(_WIN32)
/* Windows. <windows.h> and <winsock2.h> are deliberately not included:
 * they define thousands of macros and types (`DELETE`, `ERROR`, `IN`,
 * `MAX_PATH`, `BOOL`, `POINT`, ...) that would collide with fastC names
 * in the generated C. Instead the few Win32 and Winsock functions used
 * here are declared below with exactly the SDK's signatures (so
 * including <windows.h> as well still compiles), over layout-identical
 * private structs. `rand_s` needs `_CRT_RAND_S`; the CRT's
 * non-underscore POSIX aliases (`open`, `eof`, `itoa`, ...) and its "use
 * the _s variant" deprecations are switched off. */
#ifndef _CRT_SECURE_NO_WARNINGS
#define _CRT_SECURE_NO_WARNINGS 1
#endif
#ifndef _CRT_RAND_S
#define _CRT_RAND_S 1
#endif
#ifndef _CRT_DECLARE_NONSTDC_NAMES
#define _CRT_DECLARE_NONSTDC_NAMES 0
#endif
#ifndef NO_OLDNAMES
#define NO_OLDNAMES 1
#endif
#include <io.h>
#include <fcntl.h>
#include <sys/types.h>
#include <sys/stat.h>
#include <direct.h>
#include <wchar.h>
#if defined(_MSC_VER)
#pragma comment(lib, "ws2_32")
#endif
#endif

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <errno.h>
#include <limits.h>
#include <math.h>
#include <time.h>

#if defined(_WIN32)
/* ---- Win32 and Winsock declarations (see the note at the top). ---- */
#if defined(_M_IX86) || defined(__i386__)
#define FC_WINAPI __stdcall
#else
#define FC_WINAPI
#endif
#define FC_WINIMPORT __declspec(dllimport)

typedef unsigned long fc_win_dword; /* DWORD */
typedef int fc_win_bool;            /* BOOL */
typedef void* fc_win_handle;        /* HANDLE */

/* The SDK's own tags, never completed here: only pointers are passed. */
struct _FILETIME;
union _LARGE_INTEGER;
struct _WIN32_FIND_DATAW;
struct _SECURITY_ATTRIBUTES;
struct _STARTUPINFOW;
struct _PROCESS_INFORMATION;
struct WSAData;
struct sockaddr;
struct addrinfo;

FC_WINIMPORT fc_win_dword FC_WINAPI GetLastError(void);
FC_WINIMPORT int FC_WINAPI MultiByteToWideChar(unsigned int, fc_win_dword, const char*, int, wchar_t*, int);
FC_WINIMPORT int FC_WINAPI WideCharToMultiByte(unsigned int, fc_win_dword, const wchar_t*, int, char*, int, const char*, fc_win_bool*);
FC_WINIMPORT fc_win_dword FC_WINAPI GetFileAttributesW(const wchar_t*);
FC_WINIMPORT fc_win_bool FC_WINAPI MoveFileExW(const wchar_t*, const wchar_t*, fc_win_dword);
FC_WINIMPORT fc_win_handle FC_WINAPI FindFirstFileW(const wchar_t*, struct _WIN32_FIND_DATAW*);
FC_WINIMPORT fc_win_bool FC_WINAPI FindNextFileW(fc_win_handle, struct _WIN32_FIND_DATAW*);
FC_WINIMPORT fc_win_bool FC_WINAPI FindClose(fc_win_handle);
FC_WINIMPORT wchar_t* FC_WINAPI GetCommandLineW(void);
FC_WINIMPORT void FC_WINAPI GetSystemTimePreciseAsFileTime(struct _FILETIME*);
FC_WINIMPORT fc_win_bool FC_WINAPI QueryPerformanceCounter(union _LARGE_INTEGER*);
FC_WINIMPORT fc_win_bool FC_WINAPI QueryPerformanceFrequency(union _LARGE_INTEGER*);
FC_WINIMPORT fc_win_bool FC_WINAPI CreateProcessW(const wchar_t*, wchar_t*, struct _SECURITY_ATTRIBUTES*, struct _SECURITY_ATTRIBUTES*, fc_win_bool, fc_win_dword, void*, const wchar_t*, struct _STARTUPINFOW*, struct _PROCESS_INFORMATION*);
FC_WINIMPORT fc_win_bool FC_WINAPI CreatePipe(fc_win_handle*, fc_win_handle*, struct _SECURITY_ATTRIBUTES*, fc_win_dword);
FC_WINIMPORT fc_win_bool FC_WINAPI SetHandleInformation(fc_win_handle, fc_win_dword, fc_win_dword);
FC_WINIMPORT fc_win_handle FC_WINAPI GetStdHandle(fc_win_dword);
FC_WINIMPORT fc_win_handle FC_WINAPI GetCurrentProcess(void);
FC_WINIMPORT fc_win_bool FC_WINAPI DuplicateHandle(fc_win_handle, fc_win_handle, fc_win_handle, fc_win_handle*, fc_win_dword, fc_win_bool, fc_win_dword);
FC_WINIMPORT fc_win_dword FC_WINAPI WaitForSingleObject(fc_win_handle, fc_win_dword);
FC_WINIMPORT fc_win_bool FC_WINAPI GetExitCodeProcess(fc_win_handle, fc_win_dword*);
FC_WINIMPORT fc_win_bool FC_WINAPI CloseHandle(fc_win_handle);
/* Winsock 2 (ws2_32); a SOCKET is a UINT_PTR. */
FC_WINIMPORT int FC_WINAPI WSAStartup(unsigned short, struct WSAData*);
FC_WINIMPORT uintptr_t FC_WINAPI socket(int, int, int);
FC_WINIMPORT int FC_WINAPI connect(uintptr_t, const struct sockaddr*, int);
FC_WINIMPORT int FC_WINAPI send(uintptr_t, const char*, int, int);
FC_WINIMPORT int FC_WINAPI recv(uintptr_t, char*, int, int);
FC_WINIMPORT int FC_WINAPI closesocket(uintptr_t);
FC_WINIMPORT int FC_WINAPI getaddrinfo(const char*, const char*, const struct addrinfo*, struct addrinfo**);
FC_WINIMPORT void FC_WINAPI freeaddrinfo(struct addrinfo*);
FC_WINIMPORT int FC_WINAPI bind(uintptr_t, const struct sockaddr*, int);
FC_WINIMPORT int FC_WINAPI listen(uintptr_t, int);
FC_WINIMPORT uintptr_t FC_WINAPI accept(uintptr_t, struct sockaddr*, int*);
FC_WINIMPORT int FC_WINAPI getsockname(uintptr_t, struct sockaddr*, int*);
FC_WINIMPORT int FC_WINAPI setsockopt(uintptr_t, int, int, const char*, int);
FC_WINIMPORT int FC_WINAPI WSAGetLastError(void);

/* Layout-identical stand-ins for FILETIME, WIN32_FIND_DATAW,
 * SECURITY_ATTRIBUTES, STARTUPINFOW, PROCESS_INFORMATION and ADDRINFOA. */
typedef struct {
    fc_win_dword low;
    fc_win_dword high;
} fc_win_filetime;
typedef struct {
    fc_win_dword attrs;
    fc_win_filetime created, accessed, written;
    fc_win_dword size_high, size_low, reserved0, reserved1;
    wchar_t name[260];
    wchar_t alt_name[14];
} fc_win_find_data;
typedef struct {
    fc_win_dword length;
    void* descriptor;
    fc_win_bool inherit;
} fc_win_security_attributes;
typedef struct {
    fc_win_dword cb;
    wchar_t* reserved;
    wchar_t* desktop;
    wchar_t* title;
    fc_win_dword x, y, x_size, y_size, x_chars, y_chars, fill_attribute, flags;
    unsigned short show_window, reserved2_len;
    unsigned char* reserved2;
    fc_win_handle std_input, std_output, std_error;
} fc_win_startup_info;
typedef struct {
    fc_win_handle process, thread;
    fc_win_dword process_id, thread_id;
} fc_win_process_info;
typedef struct fc_win_addrinfo {
    int flags, family, socktype, protocol;
    size_t addrlen;
    char* canonname;
    struct sockaddr* addr;
    struct fc_win_addrinfo* next;
} fc_win_addrinfo;
_Static_assert(sizeof(fc_win_find_data) == 592, "WIN32_FIND_DATAW layout");
_Static_assert(sizeof(fc_win_startup_info) == (sizeof(void*) == 8 ? 104 : 68), "STARTUPINFOW layout");

#define FC_WIN_CP_UTF8 65001u
#define FC_WIN_MB_ERR_INVALID_CHARS 0x8ul
#define FC_WIN_INVALID_ATTRS 0xFFFFFFFFul
#define FC_WIN_ATTR_DIRECTORY 0x10ul
#define FC_WIN_ATTR_DEVICE 0x40ul
#define FC_WIN_ATTR_REPARSE_POINT 0x400ul
#define FC_WIN_TAG_SYMLINK 0xA000000Cul
#define FC_WIN_TAG_MOUNT_POINT 0xA0000003ul
#define FC_WIN_INVALID_HANDLE ((fc_win_handle)(intptr_t)-1)
#define FC_WIN_MOVEFILE_REPLACE_EXISTING 0x1ul
#define FC_WIN_STARTF_USESTDHANDLES 0x100ul
#define FC_WIN_STD_INPUT ((fc_win_dword)-10)
#define FC_WIN_STD_OUTPUT ((fc_win_dword)-11)
#define FC_WIN_STD_ERROR ((fc_win_dword)-12)
#define FC_WIN_HANDLE_FLAG_INHERIT 0x1ul
#define FC_WIN_DUPLICATE_SAME_ACCESS 0x2ul
#define FC_WIN_INFINITE 0xFFFFFFFFul
#define FC_WIN_WAIT_OBJECT_0 0ul
#define FC_WIN_INVALID_SOCKET (~(uintptr_t)0)
#define FC_WIN_AF_UNSPEC 0
#define FC_WIN_SOCK_STREAM 1
#define FC_WIN_AF_INET6 23
#define FC_WIN_AI_PASSIVE 0x1
#define FC_WIN_SOL_SOCKET 0xffff
#define FC_WIN_SO_EXCLUSIVEADDRUSE ((int)(~4))
#define FC_WIN_IPPROTO_IPV6 41
#define FC_WIN_IPV6_V6ONLY 27
#define FC_WIN_SOMAXCONN 0x7fffffff
/* GetLastError() codes. */
#define FC_WIN_ERROR_FILE_NOT_FOUND 2ul
#define FC_WIN_ERROR_PATH_NOT_FOUND 3ul
#define FC_WIN_ERROR_ACCESS_DENIED 5ul
#define FC_WIN_ERROR_INVALID_DRIVE 15ul
#define FC_WIN_ERROR_NO_MORE_FILES 18ul
#define FC_WIN_ERROR_WRITE_PROTECT 19ul
#define FC_WIN_ERROR_SHARING_VIOLATION 32ul
#define FC_WIN_ERROR_LOCK_VIOLATION 33ul
#define FC_WIN_ERROR_NOT_SUPPORTED 50ul
#define FC_WIN_ERROR_BAD_NETPATH 53ul
#define FC_WIN_ERROR_BAD_NET_NAME 67ul
#define FC_WIN_ERROR_FILE_EXISTS 80ul
#define FC_WIN_ERROR_CALL_NOT_IMPLEMENTED 120ul
#define FC_WIN_ERROR_INVALID_NAME 123ul
#define FC_WIN_ERROR_DIR_NOT_EMPTY 145ul
#define FC_WIN_ERROR_BAD_PATHNAME 161ul
#define FC_WIN_ERROR_ALREADY_EXISTS 183ul
#define FC_WIN_ERROR_FILENAME_EXCED_RANGE 206ul
#define FC_WIN_ERROR_FILE_TOO_LARGE 223ul
#define FC_WIN_ERROR_DIRECTORY 267ul
#define FC_WIN_ERROR_PRIVILEGE_NOT_HELD 1314ul
#endif

/* The storage class of every generated function that is not part of a
 * library's interface (#307): the prelude's, a module's, a private one.
 * `static`, so several fastC libraries link into one program without
 * colliding; marked unused, so one nothing calls doesn't warn. */
#if defined(__GNUC__) || defined(__clang__)
#define FC_INTERNAL static __attribute__((unused))
#else
#define FC_INTERNAL static
#endif

/* A dev build split into translation units (RFC 0015 phase 3) defines a
 * function in one unit and may call it from another, so there the
 * functions FC_INTERNAL marks are FC_UNIT_INTERNAL instead: external
 * linkage, and hidden visibility where the object format has it, so they
 * stay out of the program's dynamic symbol table and a shared library it
 * loads never binds to them. A library and a release build compile the
 * single file, with FC_INTERNAL. */
#if (defined(__GNUC__) || defined(__clang__)) && !defined(_WIN32) && !defined(__CYGWIN__)
#define FC_UNIT_INTERNAL __attribute__((visibility("hidden")))
#else
#define FC_UNIT_INTERNAL
#endif

/* Overflow checks. The generated C calls GCC/Clang's
 * `__builtin_{add,sub,mul}_overflow(a, b, &r)` with `a`, `b` and `r` of
 * one integer type: signed, and since 1.6 unsigned too (RFC 0033), where
 * the check fails when the exact result is below 0 or above the maximum.
 * MSVC has no such builtins (clang-cl does), nor does TinyCC, so there
 * they are portable functions picked by the result's type. */
#if (defined(_MSC_VER) && !defined(__clang__)) || defined(__TINYC__)
#define FC_OVF_DEFINE_NARROW(T, name, lo, hi)                                    \
    static inline bool fc_add_ovf_##name(T a, T b, T* r) {                      \
        int64_t v = (int64_t)a + (int64_t)b;                                    \
        *r = (T)v;                                                              \
        return v < (lo) || v > (hi);                                            \
    }                                                                           \
    static inline bool fc_sub_ovf_##name(T a, T b, T* r) {                      \
        int64_t v = (int64_t)a - (int64_t)b;                                    \
        *r = (T)v;                                                              \
        return v < (lo) || v > (hi);                                            \
    }                                                                           \
    static inline bool fc_mul_ovf_##name(T a, T b, T* r) {                      \
        int64_t v = (int64_t)a * (int64_t)b;                                    \
        *r = (T)v;                                                              \
        return v < (lo) || v > (hi);                                            \
    }
FC_OVF_DEFINE_NARROW(int8_t, i8, INT8_MIN, INT8_MAX)
FC_OVF_DEFINE_NARROW(int16_t, i16, INT16_MIN, INT16_MAX)
FC_OVF_DEFINE_NARROW(int32_t, i32, INT32_MIN, INT32_MAX)
static inline bool fc_add_ovf_i64(int64_t a, int64_t b, int64_t* r) {
    *r = (int64_t)((uint64_t)a + (uint64_t)b);
    return (b > 0 && a > INT64_MAX - b) || (b < 0 && a < INT64_MIN - b);
}
static inline bool fc_sub_ovf_i64(int64_t a, int64_t b, int64_t* r) {
    *r = (int64_t)((uint64_t)a - (uint64_t)b);
    return (b < 0 && a > INT64_MAX + b) || (b > 0 && a < INT64_MIN + b);
}
static inline bool fc_mul_ovf_i64(int64_t a, int64_t b, int64_t* r) {
    *r = (int64_t)((uint64_t)a * (uint64_t)b);
    if (a == 0 || b == 0) return false;
    if (a == -1) return b == INT64_MIN;
    if (b == -1) return a == INT64_MIN;
    /* A wrapped product differs from a * b by a multiple of 2^64, more
     * than |b|, so dividing it back can't give `a`. */
    return *r / b != a;
}
/* Unsigned (RFC 0033): `a - b` overflows when `b > a`; `a + b` when the
 * wrapped sum is below `a`; `a * b` when dividing the wrapped product
 * back by a nonzero `a` doesn't give `b`. Narrow types compute in
 * `uint32_t` / `uint64_t`, where the exact result fits. */
#define FC_OVF_DEFINE_UNARROW(T, name, W, hi)                                    \
    static inline bool fc_add_ovf_##name(T a, T b, T* r) {                      \
        W v = (W)a + (W)b;                                                      \
        *r = (T)v;                                                              \
        return v > (hi);                                                        \
    }                                                                           \
    static inline bool fc_sub_ovf_##name(T a, T b, T* r) {                      \
        *r = (T)((W)a - (W)b);                                                  \
        return b > a;                                                           \
    }                                                                           \
    static inline bool fc_mul_ovf_##name(T a, T b, T* r) {                      \
        uint64_t v = (uint64_t)a * (uint64_t)b;                                 \
        *r = (T)v;                                                              \
        return v > (hi);                                                        \
    }
FC_OVF_DEFINE_UNARROW(uint8_t, u8, uint32_t, UINT8_MAX)
FC_OVF_DEFINE_UNARROW(uint16_t, u16, uint32_t, UINT16_MAX)
FC_OVF_DEFINE_UNARROW(uint32_t, u32, uint64_t, UINT32_MAX)
static inline bool fc_add_ovf_u64(uint64_t a, uint64_t b, uint64_t* r) {
    *r = a + b;
    return *r < a;
}
static inline bool fc_sub_ovf_u64(uint64_t a, uint64_t b, uint64_t* r) {
    *r = a - b;
    return b > a;
}
static inline bool fc_mul_ovf_u64(uint64_t a, uint64_t b, uint64_t* r) {
    *r = a * b;
    return a != 0 && *r / a != b;
}
/* `size_t` is `uint32_t` or `uint64_t` on every target fastC supports,
 * so it is one of the unsigned cases. */
#define FC_OVF_PICK(op, r)                                                      \
    _Generic(*(r), int8_t: fc_##op##_ovf_i8, int16_t: fc_##op##_ovf_i16,       \
             int32_t: fc_##op##_ovf_i32, int64_t: fc_##op##_ovf_i64,           \
             uint8_t: fc_##op##_ovf_u8, uint16_t: fc_##op##_ovf_u16,           \
             uint32_t: fc_##op##_ovf_u32, uint64_t: fc_##op##_ovf_u64)
#define __builtin_add_overflow(a, b, r) FC_OVF_PICK(add, r)((a), (b), (r))
#define __builtin_sub_overflow(a, b, r) FC_OVF_PICK(sub, r)((a), (b), (r))
#define __builtin_mul_overflow(a, b, r) FC_OVF_PICK(mul, r)((a), (b), (r))
#endif

/* Guaranteed tail calls (RFC 0024): `become f(args)` to another function
 * is `FC_MUSTTAIL return f(args);`. Defined only where the compiler makes
 * every such call a tail call or fails to compile (Clang 13+, GCC 15+);
 * a program that needs it has an `#error` otherwise. A self tail call is
 * a jump and needs nothing. */
#if defined(__has_attribute)
#if __has_attribute(musttail)
#define FC_MUSTTAIL __attribute__((musttail))
#endif
#endif

/* Integer building blocks (RFC 0024).
 *
 * `mul_hi(a, b)`: the high half of the exact double-width product of two
 * unsigned integers; `a * b` is the low half. A 64-bit product uses
 * `unsigned __int128` where the compiler has it (GCC, Clang, clang-cl),
 * `__umulh` on MSVC for x64 and ARM64, and 32-bit halves elsewhere; all
 * three give the same value.
 *
 * `bit_cast(iN, x)` of an unsigned `x`: the same bits read as a signed
 * value. A conversion would be implementation-defined above the signed
 * maximum; `memcpy` is exact on every two's-complement target. The other
 * direction is an ordinary conversion to an unsigned type (mod 2^N). */
static inline uint8_t fc_mul_hi_u8(uint8_t a, uint8_t b) {
    return (uint8_t)(((uint32_t)a * (uint32_t)b) >> 8);
}
static inline uint16_t fc_mul_hi_u16(uint16_t a, uint16_t b) {
    return (uint16_t)(((uint32_t)a * (uint32_t)b) >> 16);
}
static inline uint32_t fc_mul_hi_u32(uint32_t a, uint32_t b) {
    return (uint32_t)(((uint64_t)a * (uint64_t)b) >> 32);
}
#if defined(__SIZEOF_INT128__)
__extension__ typedef unsigned __int128 fc_u128;
static inline uint64_t fc_mul_hi_u64(uint64_t a, uint64_t b) {
    return (uint64_t)(((fc_u128)a * (fc_u128)b) >> 64);
}
#elif defined(_MSC_VER) && (defined(_M_X64) || defined(_M_ARM64))
#include <intrin.h>
static inline uint64_t fc_mul_hi_u64(uint64_t a, uint64_t b) {
    return __umulh(a, b);
}
#else
static inline uint64_t fc_mul_hi_u64(uint64_t a, uint64_t b) {
    uint64_t al = a & 0xFFFFFFFFu, ah = a >> 32;
    uint64_t bl = b & 0xFFFFFFFFu, bh = b >> 32;
    uint64_t p0 = al * bl, p1 = al * bh, p2 = ah * bl, p3 = ah * bh;
    uint64_t mid = (p0 >> 32) + (p1 & 0xFFFFFFFFu) + (p2 & 0xFFFFFFFFu);
    return p3 + (p1 >> 32) + (p2 >> 32) + (mid >> 32);
}
#endif
static inline int8_t fc_bits_as_i8(uint8_t x) {
    int8_t r;
    memcpy(&r, &x, sizeof r);
    return r;
}
static inline int16_t fc_bits_as_i16(uint16_t x) {
    int16_t r;
    memcpy(&r, &x, sizeof r);
    return r;
}
static inline int32_t fc_bits_as_i32(uint32_t x) {
    int32_t r;
    memcpy(&r, &x, sizeof r);
    return r;
}
static inline int64_t fc_bits_as_i64(uint64_t x) {
    int64_t r;
    memcpy(&r, &x, sizeof r);
    return r;
}

/* Trap handler - abort on safety violation (integer overflow,
 * out-of-bounds index, division by zero, failed unwrap). On Windows the
 * process exits with status 3, the code `abort()` uses there, without
 * the CRT's abort dialog or a Windows Error Reporting prompt. */
static inline _Noreturn void fc_abort(void) {
#if defined(_WIN32)
    fflush(stderr);
    _Exit(3);
#else
    abort();
#endif
}

static inline _Noreturn void fc_trap(void) {
    fputs("fastc: runtime safety check failed (integer overflow, out-of-bounds "
          "index, division by zero or failed unwrap); aborting\n", stderr);
    fc_abort();
}

/* A @requires / @ensures clause that was not proven at compile time
 * evaluated to false. `what` names the obligation ID (the one
 * `fastc prove` reports), the clause and the function. */
static inline _Noreturn void fc_contract_fail(const char* what) {
    fputs("fastc: contract violated: ", stderr);
    fputs(what, stderr);
    fputc('\n', stderr);
    fc_abort();
}

/* Shifts whose operand type the compiler can't see (a method call's
 * result, say; #163), checked by the C type of the value: a count outside
 * [0, width) traps, and so does a signed `<<` whose result doesn't fit;
 * that shift is done unsigned. `>>` of a negative value is arithmetic. */
#define FC_SHIFT_COUNT_OK(T, n) ((n) >= 0 && (n) < (long long)(sizeof(T) * 8))
#define FC_SHIFT_SIGNED(T, N, UT, MAX)                                      \
    static inline T fc_shl_##N(T a, long long n) {                          \
        if (!FC_SHIFT_COUNT_OK(T, n)) fc_trap();                            \
        if (a > (T)((MAX) >> n) || a < (T)(-((MAX) >> n) - 1)) fc_trap();   \
        return (T)((UT)a << n);                                             \
    }                                                                       \
    static inline T fc_shr_##N(T a, long long n) {                          \
        if (!FC_SHIFT_COUNT_OK(T, n)) fc_trap();                            \
        return (T)(a >> n);                                                 \
    }
#define FC_SHIFT_UNSIGNED(T, N)                                             \
    static inline T fc_shl_##N(T a, long long n) {                          \
        if (!FC_SHIFT_COUNT_OK(T, n)) fc_trap();                            \
        return (T)(a << n);                                                 \
    }                                                                       \
    static inline T fc_shr_##N(T a, long long n) {                          \
        if (!FC_SHIFT_COUNT_OK(T, n)) fc_trap();                            \
        return (T)(a >> n);                                                 \
    }
FC_SHIFT_SIGNED(signed char, sc, unsigned char, 127LL)
FC_SHIFT_UNSIGNED(unsigned char, uc)
FC_SHIFT_SIGNED(short, s, unsigned short, 32767LL)
FC_SHIFT_UNSIGNED(unsigned short, us)
FC_SHIFT_SIGNED(int, i, unsigned int, (long long)INT_MAX)
FC_SHIFT_UNSIGNED(unsigned int, ui)
FC_SHIFT_SIGNED(long, l, unsigned long, (long long)LONG_MAX)
FC_SHIFT_UNSIGNED(unsigned long, ul)
FC_SHIFT_SIGNED(long long, ll, unsigned long long, LLONG_MAX)
FC_SHIFT_UNSIGNED(unsigned long long, ull)
#undef FC_SHIFT_SIGNED
#undef FC_SHIFT_UNSIGNED

/* IEEE 754 floats (RFC 0020). fastC's `f32` / `f64` (and `f32ieee` /
 * `f64ieee`) are C's `float` / `double`, which must be IEEE 754 binary32
 * and binary64. `bit_cast` and the classification builtins read the bits
 * with `memcpy`, so they are exact under any floating-point option of the
 * C compiler (even `-ffinite-math-only`, which lets `x != x` be folded to
 * false). The compiler flags a program with floats needs are checked by
 * the block the generated C emits after its includes (`FC_IEEE_CHECKS`).
 */
#include <float.h>
#if FLT_RADIX != 2 || FLT_MANT_DIG != 24 || DBL_MANT_DIG != 53 || \
    FLT_MAX_EXP != 128 || DBL_MAX_EXP != 1024
#error "fastC needs IEEE 754 binary32 `float` and binary64 `double` (RFC 0020)"
#endif
static inline uint64_t fc_f64_bits(double x) {
    uint64_t b;
    memcpy(&b, &x, sizeof b);
    return b;
}
static inline double fc_f64_from_bits(uint64_t b) {
    double x;
    memcpy(&x, &b, sizeof x);
    return x;
}
static inline uint32_t fc_f32_bits(float x) {
    uint32_t b;
    memcpy(&b, &x, sizeof b);
    return b;
}
static inline float fc_f32_from_bits(uint32_t b) {
    float x;
    memcpy(&x, &b, sizeof x);
    return x;
}
static inline bool fc_f64_is_nan(double x) {
    uint64_t b = fc_f64_bits(x);
    return (b & UINT64_C(0x7ff0000000000000)) == UINT64_C(0x7ff0000000000000) &&
           (b & UINT64_C(0x000fffffffffffff)) != 0;
}
static inline bool fc_f64_is_finite(double x) {
    return (fc_f64_bits(x) & UINT64_C(0x7ff0000000000000)) != UINT64_C(0x7ff0000000000000);
}
static inline bool fc_f64_signbit(double x) {
    return (fc_f64_bits(x) >> 63) != 0;
}
static inline bool fc_f32_is_nan(float x) {
    uint32_t b = fc_f32_bits(x);
    return (b & UINT32_C(0x7f800000)) == UINT32_C(0x7f800000) &&
           (b & UINT32_C(0x007fffff)) != 0;
}
static inline bool fc_f32_is_finite(float x) {
    return (fc_f32_bits(x) & UINT32_C(0x7f800000)) != UINT32_C(0x7f800000);
}
static inline bool fc_f32_signbit(float x) {
    return (fc_f32_bits(x) >> 31) != 0;
}
#define FC_SHIFT_(op, a, n)                                                 \
    _Generic((a), signed char: fc_##op##_sc, unsigned char: fc_##op##_uc,   \
             short: fc_##op##_s, unsigned short: fc_##op##_us,              \
             int: fc_##op##_i, unsigned int: fc_##op##_ui,                  \
             long: fc_##op##_l, unsigned long: fc_##op##_ul,                \
             long long: fc_##op##_ll,                                       \
             unsigned long long: fc_##op##_ull)((a), (long long)(n))
#define fc_shl(a, n) FC_SHIFT_(shl, a, n)
#define fc_shr(a, n) FC_SHIFT_(shr, a, n)

/* Allocation (#336). Every allocation of the runtime and the prelude
 * (`Vec`, `Str`, `HashMap`, `mem::alloc`, the buffers `fs` and `proc`
 * return) goes through fc_malloc / fc_realloc / fc_free. Compile the
 * generated C with -DFC_CUSTOM_ALLOC and link definitions of
 *
 *     void* fc_custom_malloc(size_t size);
 *     void* fc_custom_realloc(void* ptr, size_t size);
 *     void fc_custom_free(void* ptr);
 *
 * (with malloc / realloc / free's contracts: NULL on failure, realloc of
 * NULL allocates, free of NULL does nothing) to use another allocator. */
#if defined(FC_CUSTOM_ALLOC)
void* fc_custom_malloc(size_t size);
void* fc_custom_realloc(void* ptr, size_t size);
void fc_custom_free(void* ptr);
static inline void* fc_malloc(size_t size) { return fc_custom_malloc(size); }
static inline void* fc_realloc(void* ptr, size_t size) { return fc_custom_realloc(ptr, size); }
static inline void fc_free(void* ptr) { fc_custom_free(ptr); }
#else
static inline void* fc_malloc(size_t size) { return malloc(size); }
static inline void* fc_realloc(void* ptr, size_t size) { return realloc(ptr, size); }
static inline void fc_free(void* ptr) { free(ptr); }
#endif

/* An allocation of `size` bytes; `align` is not used (malloc's alignment
 * suits every fastC type). */
static inline void* fc_alloc(size_t size, size_t align) {
    (void)align;
    return fc_malloc(size);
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

/* Read a decimal integer from stdin: leading whitespace, an optional
 * sign, then digits, like scanf's "%lld" but defined for every input
 * (#158). Returns 1 with *out set when the value lies in [lo, hi], 0
 * otherwise (no digits, or out of range). All the digits are consumed
 * either way; the first byte after them is left in the stream. */
static inline int fc_read_int_in(int64_t lo, int64_t hi, int64_t* out) {
    int c = getchar();
    while (c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\v' || c == '\f') {
        c = getchar();
    }
    int neg = 0;
    if (c == '+' || c == '-') {
        neg = c == '-';
        c = getchar();
    }
    if (c < '0' || c > '9') {
        if (c != EOF) ungetc(c, stdin);
        return 0;
    }
    /* The magnitude, saturating past 2^63 (one more than INT64_MAX). */
    const uint64_t cap = (uint64_t)INT64_MAX + 1u;
    uint64_t mag = 0;
    while (c >= '0' && c <= '9') {
        unsigned d = (unsigned)(c - '0');
        if (mag > (cap - d) / 10u) {
            mag = cap + 1u; /* out of range for every int64_t */
        } else {
            mag = mag * 10u + d;
        }
        c = getchar();
    }
    if (c != EOF) ungetc(c, stdin);
    int64_t v;
    if (neg) {
        if (mag > cap) return 0;
        v = mag == cap ? INT64_MIN : -(int64_t)mag;
    } else {
        if (mag > (uint64_t)INT64_MAX) return 0;
        v = (int64_t)mag;
    }
    if (v < lo || v > hi) return 0;
    *out = v;
    return 1;
}

/* Read a signed 32-bit integer from stdin. Returns 0 on parse failure
 * or a value out of range (which is indistinguishable from a
 * successful "0" read). Cap-free because stdin is treated as the same
 * kind of ambient resource as stdout via `io::println`. */
static inline int32_t fc_read_i32(void) {
    int64_t n = 0;
    if (!fc_read_int_in(INT32_MIN, INT32_MAX, &n)) return 0;
    return (int32_t)n;
}

/* Read a signed 64-bit integer from stdin. Same policy as
 * fc_read_i32: out of range reads as a parse failure, 0. */
static inline int64_t fc_read_i64(void) {
    int64_t n = 0;
    if (!fc_read_int_in(INT64_MIN, INT64_MAX, &n)) return 0;
    return n;
}

/* Current Unix epoch in seconds. Wraps libc `time(NULL)` so the
 * fastC `time::now` binding doesn't need to construct a NULL raw
 * pointer (which the type system doesn't expose cleanly today).
 * Returns int64_t for cross-platform stability — libc `time_t` is
 * platform-defined and we widen here. Used by `mod time` in the
 * prelude; the capability check happens at the fastC level so this
 * helper itself is unprivileged. */
static inline int64_t fc_time_now(void) {
    return (int64_t)time(NULL);
}

/* Current Unix epoch in milliseconds, from CLOCK_REALTIME (Windows: the
 * system time). Floors correctly before 1970 because tv_nsec is always
 * non-negative. Falls back to whole seconds if the clock is unavailable.
 * Used by `time::now_ms`. */
static inline int64_t fc_time_now_ms(void) {
#if defined(_WIN32)
    fc_win_filetime ft;
    GetSystemTimePreciseAsFileTime((struct _FILETIME*)&ft);
    /* 100 ns ticks since 1601-01-01. */
    int64_t ticks = (int64_t)(((uint64_t)ft.high << 32) | ft.low);
    return (ticks - INT64_C(116444736000000000)) / 10000;
#else
    struct timespec ts;
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0) {
        return (int64_t)time(NULL) * 1000;
    }
    return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000);
#endif
}

/* Nanoseconds from CLOCK_MONOTONIC (Windows: the performance counter):
 * never goes backwards, unrelated to the wall clock. Returns 0 if the
 * clock is unavailable. Used by `time::monotonic_ns`. */
static inline uint64_t fc_time_monotonic_ns(void) {
#if defined(_WIN32)
    int64_t count = 0;
    int64_t freq = 0;
    if (!QueryPerformanceFrequency((union _LARGE_INTEGER*)&freq) ||
        !QueryPerformanceCounter((union _LARGE_INTEGER*)&count) || freq <= 0 || count < 0) {
        return 0;
    }
    uint64_t c = (uint64_t)count;
    uint64_t f = (uint64_t)freq;
    return (c / f) * 1000000000u + (c % f) * 1000000000u / f;
#else
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) {
        return 0;
    }
    return (uint64_t)ts.tv_sec * 1000000000u + (uint64_t)ts.tv_nsec;
#endif
}

#if defined(_WIN32)
/* ---- UTF-8 <-> UTF-16 for the Windows helpers. ----
 *
 * `fc_win_wide` converts `n` bytes of UTF-8 to a malloc'd, NUL-terminated
 * UTF-16 string. It returns NULL for invalid UTF-8, an embedded NUL, a
 * length over INT_MAX or no memory; `*bad_input` tells the first three
 * from the last. `fc_win_utf8` converts a NUL-terminated UTF-16 string
 * to malloc'd UTF-8 (an unpaired surrogate becomes U+FFFD), or NULL. */
static inline wchar_t* fc_win_wide(const uint8_t* p, size_t n, int* bad_input) {
    *bad_input = 0;
    if (n > (size_t)INT_MAX || (n > 0 && memchr(p, 0, n) != NULL)) {
        *bad_input = 1;
        return NULL;
    }
    int wn = 0;
    if (n > 0) {
        wn = MultiByteToWideChar(FC_WIN_CP_UTF8, FC_WIN_MB_ERR_INVALID_CHARS, (const char*)p, (int)n, NULL, 0);
        if (wn <= 0) {
            *bad_input = 1;
            return NULL;
        }
    }
    wchar_t* w = (wchar_t*)fc_malloc(((size_t)wn + 1) * sizeof(wchar_t));
    if (w == NULL) return NULL;
    if (n > 0 &&
        MultiByteToWideChar(FC_WIN_CP_UTF8, FC_WIN_MB_ERR_INVALID_CHARS, (const char*)p, (int)n, w, wn) != wn) {
        fc_free(w);
        *bad_input = 1;
        return NULL;
    }
    w[wn] = 0;
    return w;
}

static inline char* fc_win_utf8(const wchar_t* w) {
    int n = WideCharToMultiByte(FC_WIN_CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    if (n <= 0) return NULL;
    char* s = (char*)fc_malloc((size_t)n);
    if (s == NULL) return NULL;
    if (WideCharToMultiByte(FC_WIN_CP_UTF8, 0, w, -1, s, n, NULL, NULL) != n) {
        fc_free(s);
        return NULL;
    }
    return s;
}
#endif

/* Look up an environment variable by null-terminated key. Returns
 * a pointer the caller must not free (NULL when the variable isn't
 * set). Used by `mod env::get`; the cap check happens at the fastC
 * level so this helper itself is unprivileged.
 *
 * On Windows the value is read as UTF-16 and converted to UTF-8. Each
 * distinct value is kept for the life of the process, so a pointer
 * stays valid like libc's (memory grows only with distinct values). */
#if defined(_WIN32)
typedef struct fc_env_value {
    struct fc_env_value* next;
    char* utf8;
} fc_env_value;
FC_STATE(fc_env_value* fc_env_values, NULL);
#endif

static inline const uint8_t* fc_env_get(const uint8_t* key) {
#if defined(_WIN32)
    if (key == NULL) return NULL;
    int bad = 0;
    wchar_t* wkey = fc_win_wide(key, strlen((const char*)key), &bad);
    if (wkey == NULL) return NULL;
    const wchar_t* wval = _wgetenv(wkey);
    fc_free(wkey);
    if (wval == NULL) return NULL;
    char* val = fc_win_utf8(wval);
    if (val == NULL) return NULL;
    for (fc_env_value* e = fc_env_values; e != NULL; e = e->next) {
        if (strcmp(e->utf8, val) == 0) {
            fc_free(val);
            return (const uint8_t*)e->utf8;
        }
    }
    fc_env_value* e = (fc_env_value*)fc_malloc(sizeof(fc_env_value));
    if (e == NULL) {
        fc_free(val);
        return NULL;
    }
    e->utf8 = val;
    e->next = fc_env_values;
    fc_env_values = e;
    return (const uint8_t*)val;
#else
    return (const uint8_t*)getenv((const char*)key);
#endif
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
 * (FC_FS_INVALID_PATH) instead of being silently truncated; on Windows
 * so is a path that is not valid UTF-8. Buffers handed back through
 * `uint8_t** out` are malloc'd: fastC wraps them in a `Vec[u8]` that
 * `vec::release` frees.
 *
 * Errors: each fs helper stores an FC_FS_* code in `fc_fs_err` (0 on
 * success), read back by `fs::last_error`; proc helpers do the same in
 * `fc_proc_err`. Both are process-wide, like errno before threads.
 *
 * POSIX open/opendir/lstat/mkdir/rmdir/unlink/rename exist on every
 * cross-compile target, wasm32-wasi included (wasi-libc). Spawning does
 * not exist on WASI: there `fc_proc_spawn` fails with FC_PROC_UNSUPPORTED.
 * Windows uses the CRT's wide-character equivalents and Win32. */
#if !defined(_WIN32)
#include <fcntl.h>
#include <unistd.h>
#include <sys/stat.h>
#include <dirent.h>
#ifndef __wasi__
#include <spawn.h>
#include <sys/wait.h>
extern char** environ;
#endif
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

FC_STATE(int32_t fc_fs_err, FC_FS_OK);
FC_STATE(int32_t fc_proc_err, FC_PROC_OK);

/* A null `uint8_t*`, to initialise the out-pointers below from the
 * prelude. Since 1.4 fastC code writes `null(rawm(u8))` instead (#176);
 * this helper stays for compatibility and is not a public API. */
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

/* Read `f` to EOF into a fresh malloc'd buffer. Returns 0 on success,
 * 1 if more than `max` bytes are available (nothing is returned; the
 * stream is left part-read), -1 on a read or allocation error. */
static inline int32_t fc_read_stream(FILE* f, size_t max, uint8_t** out, size_t* out_len) {
    size_t cap = 4096;
    size_t len = 0;
    uint8_t* buf = (uint8_t*)fc_malloc(cap);
    if (buf == NULL) return -1;
    for (;;) {
        if (len == cap) {
            size_t ncap = cap * 2;
            uint8_t* nb = (uint8_t*)fc_realloc(buf, ncap);
            if (nb == NULL) {
                fc_free(buf);
                return -1;
            }
            buf = nb;
            cap = ncap;
        }
        size_t got = fread(buf + len, 1, cap - len, f);
        len += got;
        if (len > max) {
            fc_free(buf);
            return 1;
        }
        if (got == 0) {
            if (ferror(f)) {
                fc_free(buf);
                return -1;
            }
            break;
        }
    }
    *out = buf;
    *out_len = len;
    return 0;
}

static inline int fc_fs_cmp_names(const void* a, const void* b) {
    return strcmp(*(const char* const*)a, *(const char* const*)b);
}

/* A growing list of malloc'd directory entry names. */
typedef struct {
    char** names;
    size_t count;
    size_t cap;
    size_t total; /* bytes of all names, each with its NUL */
} fc_fs_names;

/* Take ownership of `name` (malloc'd), skipping "." and "..". 0 on
 * success, -1 (and `name` freed) when memory runs out. */
static inline int fc_fs_names_push(fc_fs_names* l, char* name) {
    if (strcmp(name, ".") == 0 || strcmp(name, "..") == 0) {
        fc_free(name);
        return 0;
    }
    if (l->count == l->cap) {
        size_t ncap = l->cap == 0 ? 16 : l->cap * 2;
        char** nn = (char**)fc_realloc(l->names, ncap * sizeof(char*));
        if (nn == NULL) {
            fc_free(name);
            return -1;
        }
        l->names = nn;
        l->cap = ncap;
    }
    l->names[l->count++] = name;
    l->total += strlen(name) + 1;
    return 0;
}

/* Sort the names by byte value (strcmp) and join them into one malloc'd
 * buffer with a NUL after each; then free the list. NULL when `ok` is 0
 * or memory runs out. */
static inline uint8_t* fc_fs_names_finish(fc_fs_names* l, int ok, size_t* out_len) {
    uint8_t* buf = NULL;
    if (ok) {
        if (l->count > 0) qsort(l->names, l->count, sizeof(char*), fc_fs_cmp_names);
        buf = (uint8_t*)fc_malloc(l->total + 1);
        if (buf != NULL) {
            size_t at = 0;
            for (size_t i = 0; i < l->count; i++) {
                size_t n = strlen(l->names[i]);
                memcpy(buf + at, l->names[i], n + 1);
                at += n + 1;
            }
            *out_len = l->total;
        }
    }
    for (size_t i = 0; i < l->count; i++) fc_free(l->names[i]);
    fc_free(l->names);
    return buf;
}

#if defined(_WIN32)
/* ---- Windows file system ---- */

static inline int32_t fc_fs_code_of_win32(fc_win_dword e) {
    switch (e) {
    case FC_WIN_ERROR_FILE_NOT_FOUND:
    case FC_WIN_ERROR_PATH_NOT_FOUND:
    case FC_WIN_ERROR_INVALID_DRIVE:
    case FC_WIN_ERROR_BAD_NETPATH:
    case FC_WIN_ERROR_BAD_NET_NAME:
        return FC_FS_NOT_FOUND;
    case FC_WIN_ERROR_ACCESS_DENIED:
    case FC_WIN_ERROR_SHARING_VIOLATION:
    case FC_WIN_ERROR_LOCK_VIOLATION:
    case FC_WIN_ERROR_WRITE_PROTECT:
    case FC_WIN_ERROR_PRIVILEGE_NOT_HELD:
        return FC_FS_PERMISSION_DENIED;
    case FC_WIN_ERROR_FILE_EXISTS:
    case FC_WIN_ERROR_ALREADY_EXISTS:
        return FC_FS_ALREADY_EXISTS;
    case FC_WIN_ERROR_DIRECTORY:
        return FC_FS_NOT_DIRECTORY;
    case FC_WIN_ERROR_DIR_NOT_EMPTY:
        return FC_FS_NOT_EMPTY;
    case FC_WIN_ERROR_FILE_TOO_LARGE:
        return FC_FS_TOO_LARGE;
    case FC_WIN_ERROR_INVALID_NAME:
    case FC_WIN_ERROR_BAD_PATHNAME:
    case FC_WIN_ERROR_FILENAME_EXCED_RANGE:
        return FC_FS_INVALID_PATH;
    case FC_WIN_ERROR_NOT_SUPPORTED:
    case FC_WIN_ERROR_CALL_NOT_IMPLEMENTED:
        return FC_FS_UNSUPPORTED;
    default:
        return FC_FS_OTHER;
    }
}

/* Record a failed Win32 call's GetLastError(). Returns -1. */
static inline int32_t fc_fs_fail_win32(void) {
    fc_fs_err = fc_fs_code_of_win32(GetLastError());
    return -1;
}

/* The path as UTF-16, or NULL with fc_fs_err set. Free with fc_free(). An
 * empty path is passed through; the OS reports it not found. */
static inline wchar_t* fc_fs_wpath(const uint8_t* p, size_t n) {
    int bad = 0;
    wchar_t* w = fc_win_wide(p, n, &bad);
    if (w == NULL) fc_fs_err = bad ? FC_FS_INVALID_PATH : FC_FS_OTHER;
    return w;
}

/* The path's attributes, FC_WIN_INVALID_ATTRS if it can't be read. */
static inline fc_win_dword fc_fs_attrs(const wchar_t* w) {
    return GetFileAttributesW(w);
}

#define FC_WIN_IS_DIR(a) ((a) != FC_WIN_INVALID_ATTRS && ((a) & FC_WIN_ATTR_DIRECTORY) != 0)
#endif

/* File existence check. Returns 1 if the path is reachable, 0
 * otherwise (also for a null path, such as a missing `cli::arg_at`).
 * Used by `mod fs::exists`; the cap check happens at the fastC level. */
static inline int32_t fc_fs_exists(const uint8_t* path) {
    if (path == NULL) return 0;
#if defined(_WIN32)
    int bad = 0;
    wchar_t* w = fc_win_wide(path, strlen((const char*)path), &bad);
    if (w == NULL) return 0;
    fc_win_dword a = fc_fs_attrs(w);
    fc_free(w);
    return a != FC_WIN_INVALID_ATTRS ? 1 : 0;
#else
    return access((const char*)path, F_OK) == 0 ? 1 : 0;
#endif
}

/* Byte-size of a regular file. Returns -1 if the path is null, can't
 * be stat'd or isn't a regular file. Used by `mod fs::size_bytes`;
 * widens to int64_t so the fastC binding doesn't have to worry
 * about libc off_t portability. */
static inline int64_t fc_fs_size_bytes(const uint8_t* path) {
    if (path == NULL) return -1;
#if defined(_WIN32)
    int bad = 0;
    wchar_t* w = fc_win_wide(path, strlen((const char*)path), &bad);
    if (w == NULL) return -1;
    struct _stat64 st;
    int r = _wstat64(w, &st);
    fc_free(w);
    if (r != 0) return -1;
    if ((st.st_mode & _S_IFMT) != _S_IFREG) return -1;
    return (int64_t)st.st_size;
#else
    struct stat st;
    if (stat((const char*)path, &st) != 0) return -1;
    /* Only count regular files; directories/sockets/etc are not
     * what callers asking for a byte count want. */
    if ((st.st_mode & S_IFMT) != S_IFREG) return -1;
    return (int64_t)st.st_size;
#endif
}

#if !defined(_WIN32)
/* NUL-terminated copy of a (pointer, length) path, or NULL (with
 * fc_fs_err set) if it holds a NUL byte or memory runs out. Free with
 * fc_free(). An empty path is passed through; the OS reports ENOENT. */
static inline char* fc_fs_cpath(const uint8_t* p, size_t n) {
    if (n > 0 && memchr(p, 0, n) != NULL) {
        fc_fs_err = FC_FS_INVALID_PATH;
        return NULL;
    }
    char* s = (char*)fc_malloc(n + 1);
    if (s == NULL) {
        fc_fs_err = FC_FS_OTHER;
        return NULL;
    }
    if (n > 0) memcpy(s, p, n);
    s[n] = '\0';
    return s;
}
#endif

/* Read a whole file. 0 on success with *out / *out_len set, -1 with
 * fc_fs_err set otherwise (FC_FS_TOO_LARGE past `max` bytes). */
static inline int32_t fc_fs_read_file(const uint8_t* p, size_t n, size_t max, uint8_t** out, size_t* out_len) {
#if defined(_WIN32)
    wchar_t* path = fc_fs_wpath(p, n);
    if (path == NULL) return -1;
    struct _stat64 st;
    if (_wstat64(path, &st) != 0) {
        fc_free(path);
        return fc_fs_done(0);
    }
    if ((st.st_mode & _S_IFMT) == _S_IFDIR) {
        fc_free(path);
        fc_fs_err = FC_FS_IS_DIRECTORY;
        return -1;
    }
    if ((st.st_mode & _S_IFMT) == _S_IFREG && (uint64_t)st.st_size > (uint64_t)max) {
        fc_free(path);
        fc_fs_err = FC_FS_TOO_LARGE;
        return -1;
    }
    FILE* f = _wfopen(path, L"rb");
#else
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    struct stat st;
    if (stat(path, &st) != 0) {
        fc_free(path);
        return fc_fs_done(0);
    }
    if (S_ISDIR(st.st_mode)) {
        fc_free(path);
        fc_fs_err = FC_FS_IS_DIRECTORY;
        return -1;
    }
    if (S_ISREG(st.st_mode) && (uint64_t)st.st_size > (uint64_t)max) {
        fc_free(path);
        fc_fs_err = FC_FS_TOO_LARGE;
        return -1;
    }
    FILE* f = fopen(path, "rb");
#endif
    fc_free(path);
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
 * creates or appends. New files get mode 0666 & ~umask (Windows: a
 * normal, writable file). Sync the same descriptor before close when
 * requested, including for an empty file. */
static inline int32_t fc_fs_write_file(const uint8_t* p, size_t n, const uint8_t* data, size_t len, int32_t append, int32_t durable) {
#if defined(_WIN32)
    wchar_t* path = fc_fs_wpath(p, n);
    if (path == NULL) return -1;
    if (FC_WIN_IS_DIR(fc_fs_attrs(path))) {
        fc_free(path);
        fc_fs_err = FC_FS_IS_DIRECTORY;
        return -1;
    }
    int flags = _O_WRONLY | _O_CREAT | _O_BINARY | (append ? _O_APPEND : _O_TRUNC);
    int fd = _wopen(path, flags, _S_IREAD | _S_IWRITE);
    fc_free(path);
    if (fd < 0) return fc_fs_done(0);
    size_t done = 0;
    while (done < len) {
        size_t chunk = len - done;
        if (chunk > (size_t)0x40000000) chunk = (size_t)0x40000000;
        int w = _write(fd, data + done, (unsigned int)chunk);
        if (w <= 0) {
            int e = w == 0 ? EIO : errno;
            _close(fd);
            errno = e;
            return fc_fs_done(0);
        }
        done += (size_t)w;
    }
    /* _commit calls FlushFileBuffers on the underlying file handle. */
    if (durable && _commit(fd) != 0) {
        int e = errno;
        _close(fd);
        errno = e;
        return fc_fs_done(0);
    }
    if (_close(fd) != 0) return fc_fs_done(0);
    return fc_fs_done(1);
#else
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int flags = O_WRONLY | O_CREAT | (append ? O_APPEND : O_TRUNC);
    int fd = open(path, flags, 0666);
    fc_free(path);
    if (fd < 0) return fc_fs_done(0);
    size_t done = 0;
    while (done < len) {
        ssize_t w = write(fd, data + done, len - done);
        if (w <= 0) {
            if (w < 0 && errno == EINTR) continue;
            int e = w == 0 ? EIO : errno;
            close(fd);
            errno = e;
            return fc_fs_done(0);
        }
        done += (size_t)w;
    }
    if (durable) {
        while (fsync(fd) != 0) {
            if (errno == EINTR) continue;
            int e = errno;
            close(fd);
            errno = e;
            return fc_fs_done(0);
        }
    }
    if (close(fd) != 0) return fc_fs_done(0);
    return fc_fs_done(1);
#endif
}

/* lstat: symlinks are reported, not followed. *kind is 0 file,
 * 1 directory, 2 symlink, 3 other (mirrors `enum FileKind`). On Windows
 * a symbolic link or junction is a symlink; other reparse points (cloud
 * placeholders, deduplicated files) are files or directories. */
static inline int32_t fc_fs_stat(const uint8_t* p, size_t n, uint64_t* size, int32_t* kind) {
#if defined(_WIN32)
    wchar_t* path = fc_fs_wpath(p, n);
    if (path == NULL) return -1;
    fc_win_dword a = fc_fs_attrs(path);
    if (a == FC_WIN_INVALID_ATTRS) {
        fc_free(path);
        return fc_fs_fail_win32();
    }
    int link = 0;
    uint64_t sz = 0;
    if (a & FC_WIN_ATTR_REPARSE_POINT) {
        fc_win_find_data fd;
        fc_win_handle h = FindFirstFileW(path, (struct _WIN32_FIND_DATAW*)&fd);
        if (h != FC_WIN_INVALID_HANDLE) {
            link = fd.reserved0 == FC_WIN_TAG_SYMLINK || fd.reserved0 == FC_WIN_TAG_MOUNT_POINT;
            FindClose(h);
        }
    }
    if (!link && !(a & FC_WIN_ATTR_DIRECTORY)) {
        struct _stat64 st;
        if (_wstat64(path, &st) != 0) {
            fc_free(path);
            return fc_fs_done(0);
        }
        sz = (uint64_t)st.st_size;
    }
    fc_free(path);
    *size = sz;
    if (link) {
        *kind = 2;
    } else if (a & FC_WIN_ATTR_DIRECTORY) {
        *kind = 1;
    } else if (a & FC_WIN_ATTR_DEVICE) {
        *kind = 3;
    } else {
        *kind = 0;
    }
    return fc_fs_done(1);
#else
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    struct stat st;
    int r = lstat(path, &st);
    fc_free(path);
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
#endif
}

/* mkdir (mode 0777 & ~umask), rmdir (empty directories only), unlink
 * and rename (replacing an existing file). 0 on success, -1 with
 * fc_fs_err set. On Windows, unlink on a directory and rmdir on a file
 * report FC_FS_IS_DIRECTORY / FC_FS_NOT_DIRECTORY as on Linux. */
static inline int32_t fc_fs_mkdir(const uint8_t* p, size_t n) {
#if defined(_WIN32)
    wchar_t* path = fc_fs_wpath(p, n);
    if (path == NULL) return -1;
    int r = _wmkdir(path);
#else
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int r = mkdir(path, 0777);
#endif
    fc_free(path);
    return fc_fs_done(r == 0);
}

static inline int32_t fc_fs_rmdir(const uint8_t* p, size_t n) {
#if defined(_WIN32)
    wchar_t* path = fc_fs_wpath(p, n);
    if (path == NULL) return -1;
    fc_win_dword a = fc_fs_attrs(path);
    if (a != FC_WIN_INVALID_ATTRS && !(a & FC_WIN_ATTR_DIRECTORY)) {
        fc_free(path);
        fc_fs_err = FC_FS_NOT_DIRECTORY;
        return -1;
    }
    int r = _wrmdir(path);
#else
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int r = rmdir(path);
#endif
    fc_free(path);
    return fc_fs_done(r == 0);
}

static inline int32_t fc_fs_unlink(const uint8_t* p, size_t n) {
#if defined(_WIN32)
    wchar_t* path = fc_fs_wpath(p, n);
    if (path == NULL) return -1;
    if (FC_WIN_IS_DIR(fc_fs_attrs(path))) {
        fc_free(path);
        fc_fs_err = FC_FS_IS_DIRECTORY;
        return -1;
    }
    int r = _wunlink(path);
#else
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    int r = unlink(path);
#endif
    fc_free(path);
    return fc_fs_done(r == 0);
}

static inline int32_t fc_fs_rename(const uint8_t* p, size_t n, const uint8_t* q, size_t m) {
#if defined(_WIN32)
    wchar_t* from = fc_fs_wpath(p, n);
    if (from == NULL) return -1;
    wchar_t* to = fc_fs_wpath(q, m);
    if (to == NULL) {
        fc_free(from);
        return -1;
    }
    fc_win_bool ok = MoveFileExW(from, to, FC_WIN_MOVEFILE_REPLACE_EXISTING);
    fc_free(from);
    fc_free(to);
    if (!ok) return fc_fs_fail_win32();
    return fc_fs_done(1);
#else
    char* from = fc_fs_cpath(p, n);
    if (from == NULL) return -1;
    char* to = fc_fs_cpath(q, m);
    if (to == NULL) {
        fc_free(from);
        return -1;
    }
    int r = rename(from, to);
    fc_free(from);
    fc_free(to);
    return fc_fs_done(r == 0);
#endif
}

/* Directory listing: the entry names except "." and "..", sorted by
 * byte value (strcmp), joined into one malloc'd buffer with a NUL after
 * each name. 0 on success, -1 with fc_fs_err set. */
static inline int32_t fc_fs_list_dir(const uint8_t* p, size_t n, uint8_t** out, size_t* out_len) {
    fc_fs_names names = {NULL, 0, 0, 0};
    int ok = 1;
#if defined(_WIN32)
    wchar_t* path = fc_fs_wpath(p, n);
    if (path == NULL) return -1;
    fc_win_dword a = fc_fs_attrs(path);
    if (a == FC_WIN_INVALID_ATTRS) {
        fc_free(path);
        return fc_fs_fail_win32();
    }
    if (!(a & FC_WIN_ATTR_DIRECTORY)) {
        fc_free(path);
        fc_fs_err = FC_FS_NOT_DIRECTORY;
        return -1;
    }
    size_t wl = wcslen(path);
    wchar_t* pattern = (wchar_t*)fc_malloc((wl + 3) * sizeof(wchar_t));
    if (pattern == NULL) {
        fc_free(path);
        fc_fs_err = FC_FS_OTHER;
        return -1;
    }
    memcpy(pattern, path, wl * sizeof(wchar_t));
    size_t at = wl;
    if (wl > 0 && pattern[wl - 1] != L'\\' && pattern[wl - 1] != L'/') pattern[at++] = L'\\';
    pattern[at++] = L'*';
    pattern[at] = 0;
    fc_free(path);
    fc_win_find_data fd;
    fc_win_handle h = FindFirstFileW(pattern, (struct _WIN32_FIND_DATAW*)&fd);
    fc_free(pattern);
    fc_win_dword err = 0;
    if (h == FC_WIN_INVALID_HANDLE) {
        err = GetLastError();
        if (err == FC_WIN_ERROR_FILE_NOT_FOUND) err = 0; /* no entries at all */
    } else {
        for (;;) {
            char* name = fc_win_utf8(fd.name);
            if (name == NULL || fc_fs_names_push(&names, name) != 0) {
                ok = 0;
                break;
            }
            if (!FindNextFileW(h, (struct _WIN32_FIND_DATAW*)&fd)) {
                err = GetLastError();
                if (err == FC_WIN_ERROR_NO_MORE_FILES) err = 0;
                break;
            }
        }
        FindClose(h);
    }
    uint8_t* buf = fc_fs_names_finish(&names, ok && err == 0, out_len);
    if (buf == NULL) {
        fc_fs_err = err != 0 ? fc_fs_code_of_win32(err) : FC_FS_OTHER;
        return -1;
    }
#else
    char* path = fc_fs_cpath(p, n);
    if (path == NULL) return -1;
    DIR* d = opendir(path);
    fc_free(path);
    if (d == NULL) return fc_fs_done(0);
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
        size_t l = strlen(ent->d_name);
        char* copy = (char*)fc_malloc(l + 1);
        if (copy == NULL) {
            ok = 0;
            break;
        }
        memcpy(copy, ent->d_name, l + 1);
        if (fc_fs_names_push(&names, copy) != 0) {
            ok = 0;
            break;
        }
    }
    closedir(d);
    uint8_t* buf = fc_fs_names_finish(&names, ok && e == 0, out_len);
    if (buf == NULL) {
        errno = e;
        if (e == 0) fc_fs_err = FC_FS_OTHER;
        return e == 0 ? -1 : fc_fs_done(0);
    }
#endif
    *out = buf;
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
    uint8_t* buf = (uint8_t*)fc_malloc(cap);
    if (buf == NULL) return -1;
    int c;
    int any = 0;
    while ((c = getchar()) != EOF) {
        any = 1;
        if (c == '\n') break;
        if (len == cap) {
            uint8_t* nb = (uint8_t*)fc_realloc(buf, cap * 2);
            if (nb == NULL) {
                fc_free(buf);
                return -1;
            }
            buf = nb;
            cap *= 2;
        }
        buf[len++] = (uint8_t)c;
    }
    if (!any) {
        fc_free(buf);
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

#if defined(_WIN32)
/* ---- Windows process spawning helpers ---- */

/* Append `arg` to `cmd` (which has room) quoted so that the Microsoft C
 * runtime's argv parsing (and CommandLineToArgvW) gives `arg` back
 * exactly. Returns the new end. */
static inline char* fc_win_quote_arg(char* cmd, const char* arg) {
    int plain = arg[0] != 0;
    for (const char* c = arg; *c && plain; c++) {
        if (*c == ' ' || *c == '\t' || *c == '\n' || *c == '\v' || *c == '"') plain = 0;
    }
    if (plain) {
        size_t l = strlen(arg);
        memcpy(cmd, arg, l);
        return cmd + l;
    }
    *cmd++ = '"';
    for (const char* c = arg;; c++) {
        size_t slashes = 0;
        while (*c == '\\') {
            slashes++;
            c++;
        }
        if (*c == 0) {
            /* Double the trailing backslashes: the closing quote follows. */
            for (size_t i = 0; i < slashes * 2; i++) *cmd++ = '\\';
            break;
        }
        if (*c == '"') {
            for (size_t i = 0; i < slashes * 2 + 1; i++) *cmd++ = '\\';
        } else {
            for (size_t i = 0; i < slashes; i++) *cmd++ = '\\';
        }
        *cmd++ = *c;
    }
    *cmd++ = '"';
    return cmd;
}

/* `w` is an existing file (not a directory). */
static inline int fc_win_is_file(const wchar_t* w) {
    fc_win_dword a = GetFileAttributesW(w);
    return a != FC_WIN_INVALID_ATTRS && !(a & FC_WIN_ATTR_DIRECTORY);
}

/* `dir` + "\" + `name` + `ext` as a malloc'd UTF-16 string, or NULL. */
static inline wchar_t* fc_win_join(const wchar_t* dir, size_t dl, const wchar_t* name, const wchar_t* ext) {
    size_t nl = wcslen(name);
    size_t el = wcslen(ext);
    wchar_t* r = (wchar_t*)fc_malloc((dl + nl + el + 2) * sizeof(wchar_t));
    if (r == NULL) return NULL;
    size_t at = 0;
    if (dl > 0) {
        memcpy(r, dir, dl * sizeof(wchar_t));
        at = dl;
        if (dir[dl - 1] != L'\\' && dir[dl - 1] != L'/') r[at++] = L'\\';
    }
    memcpy(r + at, name, nl * sizeof(wchar_t));
    at += nl;
    memcpy(r + at, ext, el * sizeof(wchar_t));
    r[at + el] = 0;
    return r;
}

/* Find the program like execvp: a name with a path separator is used
 * as given, anything else is looked up in each PATH directory (the
 * current directory is not searched unless PATH names it). Only `.exe`
 * and `.com` files run, never `.bat` / `.cmd` (those go through
 * cmd.exe, which re-parses the arguments); `name` gets `.exe` appended
 * when it has no extension. NULL when not found. */
static inline wchar_t* fc_win_find_program(const wchar_t* name) {
    const wchar_t* ext = L"";
    const wchar_t* base = name;
    int has_sep = 0;
    for (const wchar_t* c = name; *c; c++) {
        if (*c == L'\\' || *c == L'/' || *c == L':') {
            has_sep = 1;
            base = c + 1;
        }
    }
    const wchar_t* dot = wcsrchr(base, L'.');
    if (dot == NULL) {
        ext = L".exe";
    } else if (_wcsicmp(dot, L".exe") != 0 && _wcsicmp(dot, L".com") != 0) {
        return NULL;
    }
    if (has_sep) {
        wchar_t* c = fc_win_join(L"", 0, name, ext);
        if (c != NULL && fc_win_is_file(c)) return c;
        fc_free(c);
        return NULL;
    }
    const wchar_t* path = _wgetenv(L"PATH");
    if (path == NULL) return NULL;
    wchar_t* found = NULL;
    const wchar_t* start = path;
    while (found == NULL) {
        const wchar_t* end = wcschr(start, L';');
        size_t dl = end != NULL ? (size_t)(end - start) : wcslen(start);
        const wchar_t* dir = start;
        if (dl >= 2 && dir[0] == L'"' && dir[dl - 1] == L'"') {
            dir++;
            dl -= 2;
        }
        if (dl > 0) {
            wchar_t* c = fc_win_join(dir, dl, name, ext);
            if (c != NULL && fc_win_is_file(c)) {
                found = c;
            } else {
                fc_free(c);
            }
        }
        if (end == NULL) break;
        start = end + 1;
    }
    return found;
}

/* A duplicate of one of our standard handles that the child inherits,
 * or NULL when we have none. */
static inline fc_win_handle fc_win_inheritable_std(fc_win_dword which) {
    fc_win_handle h = GetStdHandle(which);
    fc_win_handle d = NULL;
    if (h == NULL || h == FC_WIN_INVALID_HANDLE) return NULL;
    if (!DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &d, 0, 1,
                         FC_WIN_DUPLICATE_SAME_ACCESS)) {
        return NULL;
    }
    return d;
}
#endif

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
 * stderr are flushed first so output stays in order.
 *
 * Windows: the arguments are quoted into one command line for
 * CreateProcessW so the child's C runtime splits it back into the same
 * argv; only `.exe` / `.com` programs run (no batch files, which would
 * go through cmd.exe). *code is the exit code and *sig always 0. */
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
    char* strs = (char*)fc_malloc(argv_len);
    char** argv = (char**)fc_malloc(((size_t)argc + 1) * sizeof(char*));
    if (strs == NULL || argv == NULL) {
        fc_free(strs);
        fc_free(argv);
        fc_proc_err = FC_PROC_OTHER;
        return -1;
    }
    memcpy(strs, argv_buf, argv_len);
    size_t at = 0;
    for (int32_t i = 0; i < argc; i++) {
        if (at >= argv_len) {
            fc_free(strs);
            fc_free(argv);
            fc_proc_err = FC_PROC_INVALID_ARGUMENT;
            return -1;
        }
        argv[i] = strs + at;
        at += strlen(strs + at) + 1;
    }
    argv[argc] = NULL;
    if (at != argv_len || argv[0][0] == '\0') {
        fc_proc_err = argv[0][0] == '\0' ? FC_PROC_NOT_FOUND : FC_PROC_INVALID_ARGUMENT;
        fc_free(strs);
        fc_free(argv);
        return -1;
    }
#if defined(_WIN32)
    /* Each byte may need a backslash, plus quotes and a separator. */
    char* line = (char*)fc_malloc(argv_len * 2 + (size_t)argc * 3 + 1);
    int bad = 0;
    wchar_t* app = NULL;
    wchar_t* wline = NULL;
    int32_t err = FC_PROC_OTHER;
    if (line != NULL) {
        char* end = line;
        for (int32_t i = 0; i < argc; i++) {
            if (i > 0) *end++ = ' ';
            end = fc_win_quote_arg(end, argv[i]);
        }
        *end = 0;
        wline = fc_win_wide((const uint8_t*)line, (size_t)(end - line), &bad);
        wchar_t* wprog = wline == NULL ? NULL : fc_win_wide((const uint8_t*)argv[0], strlen(argv[0]), &bad);
        if (bad) {
            err = FC_PROC_INVALID_ARGUMENT; /* not UTF-8 */
        } else if (wprog != NULL) {
            app = fc_win_find_program(wprog);
            err = FC_PROC_NOT_FOUND;
        }
        fc_free(wprog);
    }
    fc_free(line);
    fc_free(strs);
    fc_free(argv);
    if (app == NULL) {
        fc_proc_err = err;
        fc_free(wline);
        return -1;
    }
    fc_win_handle rd = NULL;
    fc_win_handle wr = NULL;
    if (capture) {
        fc_win_security_attributes sa;
        sa.length = (fc_win_dword)sizeof sa;
        sa.descriptor = NULL;
        sa.inherit = 1;
        if (!CreatePipe(&rd, &wr, (struct _SECURITY_ATTRIBUTES*)&sa, 0) ||
            !SetHandleInformation(rd, FC_WIN_HANDLE_FLAG_INHERIT, 0)) {
            if (rd != NULL) CloseHandle(rd);
            if (wr != NULL) CloseHandle(wr);
            fc_free(app);
            fc_free(wline);
            fc_proc_err = FC_PROC_OTHER;
            return -1;
        }
    }
    fc_win_startup_info si;
    memset(&si, 0, sizeof si);
    si.cb = (fc_win_dword)sizeof si;
    si.flags = FC_WIN_STARTF_USESTDHANDLES;
    si.std_input = fc_win_inheritable_std(FC_WIN_STD_INPUT);
    si.std_output = capture ? wr : fc_win_inheritable_std(FC_WIN_STD_OUTPUT);
    si.std_error = fc_win_inheritable_std(FC_WIN_STD_ERROR);
    fc_win_process_info pi;
    memset(&pi, 0, sizeof pi);
    fflush(stdout);
    fflush(stderr);
    fc_win_bool created = CreateProcessW(app, wline, NULL, NULL, 1, 0, NULL, NULL,
                                         (struct _STARTUPINFOW*)&si,
                                         (struct _PROCESS_INFORMATION*)&pi);
    fc_win_dword spawn_err = created ? 0 : GetLastError();
    fc_free(app);
    fc_free(wline);
    if (si.std_input != NULL) CloseHandle(si.std_input);
    if (si.std_output != NULL) CloseHandle(si.std_output); /* `wr` when capturing */
    if (si.std_error != NULL) CloseHandle(si.std_error);
    if (!created) {
        if (rd != NULL) CloseHandle(rd);
        fc_proc_err = (spawn_err == FC_WIN_ERROR_FILE_NOT_FOUND || spawn_err == FC_WIN_ERROR_PATH_NOT_FOUND)
                          ? FC_PROC_NOT_FOUND
                      : spawn_err == FC_WIN_ERROR_ACCESS_DENIED ? FC_PROC_PERMISSION_DENIED
                                                                : FC_PROC_OTHER;
        return -1;
    }
    CloseHandle(pi.thread);
    int32_t read_rc = 0;
    uint8_t* buf = NULL;
    size_t len = 0;
    if (capture) {
        int fd = _open_osfhandle((intptr_t)rd, _O_RDONLY | _O_BINARY);
        FILE* f = fd < 0 ? NULL : _fdopen(fd, "rb");
        if (f == NULL) {
            if (fd >= 0) {
                _close(fd);
            } else {
                CloseHandle(rd);
            }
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
    fc_win_dword status = 0;
    int waited = WaitForSingleObject(pi.process, FC_WIN_INFINITE) == FC_WIN_WAIT_OBJECT_0 &&
                 GetExitCodeProcess(pi.process, &status);
    CloseHandle(pi.process);
    if (!waited || read_rc != 0) {
        fc_free(buf);
        fc_proc_err = read_rc == 1 ? FC_PROC_TOO_LARGE : FC_PROC_OTHER;
        return -1;
    }
    *code = (int32_t)status;
    *sig = 0;
#else
    int fds[2] = {-1, -1};
    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_t* fap = NULL;
    if (capture) {
        if (pipe(fds) != 0) {
            fc_free(strs);
            fc_free(argv);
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
    fc_free(strs);
    fc_free(argv);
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
        fc_free(buf);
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
#endif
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
 *   Windows:                      rand_s (the CRT's RtlGenRandom)
 *   anything else:                -1 (callers trap) */
#if defined(__wasi__)
#include <wasi/api.h>
#elif defined(__linux__)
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
#elif defined(_WIN32)
    size_t done = 0;
    while (done < n) {
        unsigned int v = 0;
        if (rand_s(&v) != 0) return -1;
        size_t k = n - done < sizeof v ? n - done : sizeof v;
        memcpy(buf + done, &v, k);
        done += k;
    }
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

/* Like fc_rand_state, this belongs to the single-threaded runtime (and
 * is process-wide state, shared by the units of a split program).
 * Initialize both words together, independent of argument evaluation
 * order. Only requesting the first word advances the map counter. */
FC_STATE(uint64_t fc_hm_key[2], {0});
FC_STATE(uint64_t fc_hm_counter, 0);
FC_STATE(bool fc_hm_initialized, false);

static inline uint64_t fc_hm_seed(bool second) {
    if (!fc_hm_initialized) {
        if (fc_os_entropy((uint8_t *)fc_hm_key, sizeof fc_hm_key) != 0) {
            /* Best effort only. random_map requires real OS entropy. */
            fc_hm_key[0] = (uint64_t)time(NULL) ^ (uint64_t)(uintptr_t)&second;
            /* No clock(): WASI marks it deprecated, and -Werror makes that fatal. */
            fc_hm_key[1] = ((uint64_t)time(NULL) * UINT64_C(0x9E3779B97F4A7C15)) ^ (uint64_t)(uintptr_t)&fc_hm_counter;
        }
        fc_hm_initialized = true;
    }
    return second ? fc_hm_key[1] : fc_hm_key[0] + fc_hm_counter++;
}

static inline uint64_t fc_secure_u64(void) {
    uint64_t key;
    fc_os_entropy_fill((uint8_t *)&key, sizeof key);
    return key;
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
FC_STATE(uint32_t fc_rand_state, 1);
FC_STATE(bool fc_rand_seeded, false);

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

/* libm, for the prelude's `math::floor` / `ceil` / `round` / `trunc` /
 * `fmod` (#308). <math.h> is included above, so an `extern "C"` block
 * may declare libm functions too. */
static inline double fc_math_floor(double x) { return floor(x); }
static inline double fc_math_ceil(double x) { return ceil(x); }
static inline double fc_math_round(double x) { return round(x); }
static inline double fc_math_trunc(double x) { return trunc(x); }
static inline double fc_math_fmod(double x, double y) { return fmod(x, y); }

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
 *
 * Windows: `main`'s argv is in the ANSI code page, so the arguments are
 * re-read from the UTF-16 command line (split by the C runtime's rules)
 * and converted to UTF-8, kept for the life of the process. stdin,
 * stdout and stderr are also switched to binary mode, so bytes pass
 * through unchanged ("\n" is not written as "\r\n"), as on POSIX.
 */
FC_STATE(int _fastc_argc, 0);
FC_STATE(char** _fastc_argv, (char**)0);

#if defined(_WIN32)
/* Split a command line like the Microsoft C runtime (2008 and later)
 * does for argv, into UTF-8. Returns argc, or -1 when memory runs out. */
static inline int fc_win_split_args(const wchar_t* cmd, char*** out) {
    size_t cl = wcslen(cmd);
    wchar_t* arg = (wchar_t*)fc_malloc((cl + 1) * sizeof(wchar_t));
    size_t cap = 8;
    int argc = 0;
    char** argv = (char**)fc_malloc(cap * sizeof(char*));
    if (arg == NULL || argv == NULL) {
        fc_free(arg);
        fc_free(argv);
        return -1;
    }
    const wchar_t* c = cmd;
    int first = 1;
    for (;;) {
        while (*c == L' ' || *c == L'\t') c++;
        if (*c == 0) break;
        size_t len = 0;
        if (first) {
            /* The program name: quotes group, backslashes are literal. */
            int quoted = 0;
            while (*c && (quoted || (*c != L' ' && *c != L'\t'))) {
                if (*c == L'"') {
                    quoted = !quoted;
                } else {
                    arg[len++] = *c;
                }
                c++;
            }
            first = 0;
        } else {
            int quoted = 0;
            while (*c && (quoted || (*c != L' ' && *c != L'\t'))) {
                size_t slashes = 0;
                while (*c == L'\\') {
                    slashes++;
                    c++;
                }
                if (*c == L'"') {
                    for (size_t i = 0; i < slashes / 2; i++) arg[len++] = L'\\';
                    if (slashes % 2 == 1) {
                        arg[len++] = L'"';
                    } else if (quoted && c[1] == L'"') {
                        arg[len++] = L'"'; /* "" inside quotes is a quote */
                        c++;
                    } else {
                        quoted = !quoted;
                    }
                    c++;
                } else {
                    for (size_t i = 0; i < slashes; i++) arg[len++] = L'\\';
                    if (*c == 0 || (!quoted && (*c == L' ' || *c == L'\t'))) break;
                    arg[len++] = *c++;
                }
            }
        }
        arg[len] = 0;
        if ((size_t)argc + 1 >= cap) {
            char** nv = (char**)fc_realloc(argv, cap * 2 * sizeof(char*));
            if (nv == NULL) break;
            argv = nv;
            cap *= 2;
        }
        char* s = fc_win_utf8(arg);
        if (s == NULL) break;
        argv[argc++] = s;
    }
    fc_free(arg);
    argv[argc] = NULL;
    *out = argv;
    return argc;
}
#endif

static inline void fc_args_init(int argc, char** argv) {
    _fastc_argc = argc;
    _fastc_argv = argv;
#if defined(_WIN32)
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
    _setmode(_fileno(stderr), _O_BINARY);
    char** wargv = NULL;
    int wargc = fc_win_split_args(GetCommandLineW(), &wargv);
    if (wargc == argc) {
        _fastc_argv = wargv;
    } else if (wargv != NULL) {
        /* Not the command line `main` saw (a custom startup): keep its argv. */
        for (int i = 0; i < wargc; i++) fc_free(wargv[i]);
        fc_free(wargv);
    }
#endif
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

/* `mem::failed` (#295): did a `try_` allocation return null? */
static inline bool fc_rawm_is_null(uint8_t* p) {
    return p == (uint8_t*)0;
}

static inline bool fc_raw_is_null(const uint8_t* p) {
    return p == (const uint8_t*)0;
}

/* The prelude's allocator (`mem::alloc_array` / `mem::resize_array`, since
 * 1.5): room for `n` elements of `size` bytes. A byte count that
 * overflows `size_t`, or an allocation that fails, traps instead of
 * returning a buffer smaller than asked for, or null. Never null: a
 * request for 0 bytes gets 1. */
/* A failing allocator for tests (since 1.6, #295): compiled with
 * -DFASTC_ALLOC_FAIL_HOOK, every allocation of the prelude after the
 * first N fails, where N is the environment variable
 * FASTC_ALLOC_FAIL_AFTER (unset: none fails). The trapping allocators
 * then trap and the `try_` ones return null, so tests can drive the
 * error paths. Ordinary builds compile none of it. */
static inline int fc_alloc_should_fail(void) {
#if defined(FASTC_ALLOC_FAIL_HOOK)
    static long budget = -2;
    if (budget == -2) {
        const char* e = getenv("FASTC_ALLOC_FAIL_AFTER");
        budget = (e != NULL) ? atol(e) : -1;
        if (budget < 0) {
            budget = -1;
        }
    }
    if (budget < 0) {
        return 0;
    }
    if (budget == 0) {
        return 1;
    }
    budget--;
#endif
    return 0;
}

static inline uint8_t* fc_alloc_array(size_t n, size_t size) {
    if (size != 0 && n > SIZE_MAX / size) {
        fc_trap();
    }
    if (fc_alloc_should_fail()) {
        fc_trap();
    }
    size_t bytes = n * size;
    uint8_t* p = (uint8_t*)fc_malloc(bytes == 0 ? 1 : bytes);
    if (p == NULL) {
        fc_trap();
    }
    return p;
}

/* A container was asked to hold more than `PTRDIFF_MAX` elements
 * (`SIZE_MAX / 2`, Rust's capacity limit too; since 1.6, RFC 0033):
 * `vec::push` or `vec::reserve` past that length, a `Deque` growing past
 * it. No allocator grants that many bytes, so this is an allocation
 * failure, like `fc_alloc_array`'s, and it traps the same way. */
static inline void fc_capacity_overflow(void) {
    fc_trap();
}

/* A C string a safe prelude function is about to read (since 1.5): a
 * null pointer traps instead of being dereferenced. Safe fastC code
 * only gets C strings from `cstr("...")`, the prelude and `null(...)`
 * (casting a reference to a raw pointer needs `unsafe`), so a non-null
 * one is NUL-terminated. */
static inline void fc_cstr_check(const uint8_t* p) {
    if (p == NULL) {
        fc_trap();
    }
}

/* The prelude found one of its values in a state its functions can't
 * handle safely (a `Sha256` used after `sha256_finish`; since 1.5). */
static inline void fc_prelude_trap(void) {
    fc_trap();
}

/* Traps unless `p` is a C string with at least `n` bytes before its NUL
 * (an alphabet `base64::encode_radix` indexes). */
static inline void fc_cstr_check_len(const uint8_t* p, size_t n) {
    if (p == NULL) {
        fc_trap();
    }
    for (size_t i = 0; i < n; i++) {
        if (p[i] == 0) {
            fc_trap();
        }
    }
}

static inline uint8_t* fc_resize_array(uint8_t* ptr, size_t n, size_t size) {
    if (size != 0 && n > SIZE_MAX / size) {
        fc_trap();
    }
    if (fc_alloc_should_fail()) {
        fc_trap();
    }
    size_t bytes = n * size;
    uint8_t* p = (uint8_t*)fc_realloc(ptr, bytes == 0 ? 1 : bytes);
    if (p == NULL) {
        fc_trap();
    }
    return p;
}

/* The fallible allocators (`mem::try_alloc_array` / `try_resize_array`,
 * since 1.6, #295): like the two above, but a byte count that overflows
 * `size_t` or an allocation that fails gives null instead of a trap. On
 * null, `ptr` is untouched and still owned by the caller. */
static inline uint8_t* fc_try_alloc_array(size_t n, size_t size) {
    if (size != 0 && n > SIZE_MAX / size) {
        return NULL;
    }
    if (fc_alloc_should_fail()) {
        return NULL;
    }
    size_t bytes = n * size;
    return (uint8_t*)malloc(bytes == 0 ? 1 : bytes);
}

static inline uint8_t* fc_try_resize_array(uint8_t* ptr, size_t n, size_t size) {
    if (size != 0 && n > SIZE_MAX / size) {
        return NULL;
    }
    if (fc_alloc_should_fail()) {
        return NULL;
    }
    size_t bytes = n * size;
    return (uint8_t*)realloc(ptr, bytes == 0 ? 1 : bytes);
}

/* TCP socket primitives for `mod http`.
 *
 * Thin socket wrappers used by the stage-1.8 `fastc-core/http`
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
 *
 * Windows uses Winsock 2: `WSAStartup` once on first use, `closesocket`,
 * and a SOCKET handle passed through fastC's i32 (Windows handle values
 * fit in 32 bits; one that doesn't is closed and reported as -1).
 */
#if !defined(__wasi__) && !defined(_WIN32)
#include <sys/socket.h>
#include <netinet/in.h>
#include <netdb.h>
#endif

#if defined(_WIN32)
FC_STATE(int fc_net_wsa_ready, 0);

static inline int fc_net_wsa_init(void) {
    if (!fc_net_wsa_ready) {
        union {
            void* align;
            char bytes[1024];
        } data; /* WSADATA is about 400 bytes */
        if (WSAStartup((unsigned short)0x0202, (struct WSAData*)&data) != 0) return -1;
        fc_net_wsa_ready = 1;
    }
    return 0;
}
#endif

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
    char port_str[12];
    snprintf(port_str, sizeof(port_str), "%d", (int)port);
    int32_t sock = -1;
#if defined(_WIN32)
    if (fc_net_wsa_init() != 0) return -1;
    fc_win_addrinfo hints;
    fc_win_addrinfo* res = NULL;
    memset(&hints, 0, sizeof(hints));
    hints.family = FC_WIN_AF_UNSPEC;
    hints.socktype = FC_WIN_SOCK_STREAM;
    if (getaddrinfo((const char*)host, port_str, (const struct addrinfo*)&hints,
                    (struct addrinfo**)&res) != 0) {
        return -1;
    }
    for (fc_win_addrinfo* p = res; p != NULL; p = p->next) {
        uintptr_t s = socket(p->family, p->socktype, p->protocol);
        if (s == FC_WIN_INVALID_SOCKET) continue;
        if (s > (uintptr_t)INT32_MAX) {
            closesocket(s);
            continue;
        }
        if (connect(s, p->addr, (int)p->addrlen) == 0) {
            sock = (int32_t)s;
            break;
        }
        closesocket(s);
    }
    freeaddrinfo((struct addrinfo*)res);
#else
    struct addrinfo hints;
    struct addrinfo* res = (struct addrinfo*)0;
    memset(&hints, 0, sizeof(hints));
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    if (getaddrinfo((const char*)host, port_str, &hints, &res) != 0) {
        return -1;
    }
    for (struct addrinfo* p = res; p != (struct addrinfo*)0; p = p->ai_next) {
        int s = socket(p->ai_family, p->ai_socktype, p->ai_protocol);
        if (s < 0) continue;
        if (connect(s, p->ai_addr, p->ai_addrlen) == 0) {
            sock = (int32_t)s;
            break;
        }
        close(s);
    }
    freeaddrinfo(res);
#endif
    return sock;
}

static inline int32_t fc_net_send(int32_t fd, const uint8_t* buf, int32_t len) {
    if (fd < 0 || len <= 0) return -1;
#if defined(_WIN32)
    return (int32_t)send((uintptr_t)fd, (const char*)buf, (int)len, 0);
#else
    ssize_t n = send((int)fd, buf, (size_t)len, 0);
    return (int32_t)n;
#endif
}

static inline int32_t fc_net_recv(int32_t fd, uint8_t* buf, int32_t cap) {
    if (fd < 0 || cap <= 0) return -1;
#if defined(_WIN32)
    return (int32_t)recv((uintptr_t)fd, (char*)buf, (int)cap, 0);
#else
    ssize_t n = recv((int)fd, buf, (size_t)cap, 0);
    return (int32_t)n;
#endif
}

static inline void fc_net_close(int32_t fd) {
#if defined(_WIN32)
    if (fd >= 0) closesocket((uintptr_t)fd);
#else
    if (fd >= 0) close((int)fd);
#endif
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

/* TCP server and client sockets for `mod net` (since 1.5, fastC#69).
 *
 * `net::listen_tcp` is gated on `CapNetListen` and `net::connect_tcp` on
 * `CapNetConnect` at the fastC level; these helpers are unprivileged.
 * A socket travels through fastC as an int64_t handle (a POSIX fd, or a
 * Windows SOCKET, which is pointer-sized); -1 means "no socket".
 *
 * Each helper returns an FC_NET_* code (0 on success) and hands results
 * back through out-pointers. Hosts arrive as (pointer, length) because a
 * fastC `Str` is not NUL-terminated; a host containing a NUL byte is
 * FC_NET_INVALID_ADDRESS rather than being cut short.
 *
 * Listening sockets set SO_REUSEADDR on POSIX, so a restarted server can
 * bind its port while old connections sit in TIME_WAIT. Windows gets
 * SO_EXCLUSIVEADDRUSE instead: there SO_REUSEADDR would let another
 * process bind the same port and take over its connections. An IPv6
 * listener has IPV6_V6ONLY cleared, so `::` accepts IPv4 clients too on
 * every platform (Windows defaults to IPv6 only).
 *
 * No SIGPIPE: sends use MSG_NOSIGNAL where it exists (Linux, the BSDs)
 * and SO_NOSIGPIPE on every new socket where that exists (macOS), so a
 * peer that hung up is FC_NET_CONNECTION_RESET, not a dead process.
 *
 * `fc_net_close_socket` closes only a handle that is a socket (POSIX:
 * getsockopt(SO_TYPE) succeeds), so a handle that was overwritten in
 * fastC code cannot close stdout or a file.
 *
 * wasm32-wasi has no BSD sockets (see `mod http` above): every helper
 * fails with FC_NET_UNSUPPORTED. */

/* Mirrors `enum NetError` in the prelude, in declaration order. */
#define FC_NET_OK 0
#define FC_NET_ADDR_IN_USE 1
#define FC_NET_ADDR_NOT_AVAILABLE 2
#define FC_NET_PERMISSION_DENIED 3
#define FC_NET_INVALID_ADDRESS 4
#define FC_NET_CONNECTION_REFUSED 5
#define FC_NET_CONNECTION_RESET 6
#define FC_NET_TIMED_OUT 7
#define FC_NET_INVALID_HANDLE 8
#define FC_NET_UNSUPPORTED 9
#define FC_NET_OTHER 10

#ifndef __wasi__
/* A NUL-terminated, malloc'd copy of host[0..n), or NULL when it holds a
 * NUL byte, is empty, or memory runs out. */
static inline char* fc_net_host_cstr(const uint8_t* host, size_t n) {
    if (n == 0 || n > 1024 || memchr(host, 0, n) != NULL) return NULL;
    char* s = (char*)fc_malloc(n + 1);
    if (s == NULL) return NULL;
    memcpy(s, host, n);
    s[n] = '\0';
    return s;
}

#if defined(_WIN32)
static inline int32_t fc_net_code_of(int e) {
    switch (e) {
    case 10048: return FC_NET_ADDR_IN_USE;        /* WSAEADDRINUSE */
    case 10049: return FC_NET_ADDR_NOT_AVAILABLE; /* WSAEADDRNOTAVAIL */
    case 10013: return FC_NET_PERMISSION_DENIED;  /* WSAEACCES */
    case 10061: return FC_NET_CONNECTION_REFUSED; /* WSAECONNREFUSED */
    case 10054:                                   /* WSAECONNRESET */
    case 10053:                                   /* WSAECONNABORTED */
    case 10058:                                   /* WSAESHUTDOWN */
    case 10057: return FC_NET_CONNECTION_RESET;   /* WSAENOTCONN */
    case 10060: return FC_NET_TIMED_OUT;          /* WSAETIMEDOUT */
    case 10038:                                   /* WSAENOTSOCK */
    case 10022:                                   /* WSAEINVAL */
    case 10045: return FC_NET_INVALID_HANDLE;     /* WSAEOPNOTSUPP */
    default: return FC_NET_OTHER;
    }
}
#define FC_NET_LAST_CODE() fc_net_code_of(WSAGetLastError())
#else
static inline int32_t fc_net_code_of(int e) {
    switch (e) {
    case EADDRINUSE: return FC_NET_ADDR_IN_USE;
    case EADDRNOTAVAIL: return FC_NET_ADDR_NOT_AVAILABLE;
    case EACCES:
    case EPERM: return FC_NET_PERMISSION_DENIED;
    case ECONNREFUSED: return FC_NET_CONNECTION_REFUSED;
    case ECONNRESET:
    case ECONNABORTED:
    case ENOTCONN:
    case EPIPE: return FC_NET_CONNECTION_RESET;
    case ETIMEDOUT: return FC_NET_TIMED_OUT;
    case ENOTSOCK:
    case EBADF:
    case EINVAL:
    case EOPNOTSUPP: return FC_NET_INVALID_HANDLE;
    default: return FC_NET_OTHER;
    }
}
#define FC_NET_LAST_CODE() fc_net_code_of(errno)
#endif

/* Per-socket options every new socket gets. */
static inline void fc_net_prepare(int64_t h) {
#if defined(SO_NOSIGPIPE) && !defined(_WIN32)
    int one = 1;
    (void)setsockopt((int)h, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));
#else
    (void)h;
#endif
}

#if defined(_WIN32)
#define FC_NET_BAD(s) ((s) == FC_WIN_INVALID_SOCKET)
#else
#define FC_NET_BAD(s) ((s) < 0)
#endif

/* Resolve host:port (passive for a listener) and return the list. */
static inline int32_t fc_net_resolve(const uint8_t* host, size_t host_len, int32_t port,
                                     int passive, void** list) {
    if (port < 0 || port > 65535) return FC_NET_INVALID_ADDRESS;
    char* h = fc_net_host_cstr(host, host_len);
    if (h == NULL) return FC_NET_INVALID_ADDRESS;
    char port_str[12];
    snprintf(port_str, sizeof(port_str), "%d", (int)port);
    int rc;
#if defined(_WIN32)
    if (fc_net_wsa_init() != 0) {
        fc_free(h);
        return FC_NET_OTHER;
    }
    fc_win_addrinfo hints;
    memset(&hints, 0, sizeof(hints));
    hints.family = FC_WIN_AF_UNSPEC;
    hints.socktype = FC_WIN_SOCK_STREAM;
    hints.flags = passive ? FC_WIN_AI_PASSIVE : 0;
    rc = getaddrinfo(h, port_str, (const struct addrinfo*)&hints, (struct addrinfo**)list);
#else
    struct addrinfo hints;
    memset(&hints, 0, sizeof(hints));
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = passive ? AI_PASSIVE : 0;
    rc = getaddrinfo(h, port_str, &hints, (struct addrinfo**)list);
#endif
    fc_free(h);
    return rc == 0 ? FC_NET_OK : FC_NET_INVALID_ADDRESS;
}

/* Bind and listen on host:port. `*out` is the listening socket. */
static inline int32_t fc_net_listen(const uint8_t* host, size_t host_len, int32_t port,
                                    int64_t* out) {
    *out = -1;
    void* list = NULL;
    int32_t code = fc_net_resolve(host, host_len, port, 1, &list);
    if (code != FC_NET_OK) return code;
    code = FC_NET_ADDR_NOT_AVAILABLE;
#if defined(_WIN32)
    for (fc_win_addrinfo* p = (fc_win_addrinfo*)list; p != NULL; p = p->next) {
        uintptr_t s = socket(p->family, p->socktype, p->protocol);
        if (FC_NET_BAD(s)) {
            code = FC_NET_LAST_CODE();
            continue;
        }
        int one = 1, zero = 0;
        (void)setsockopt(s, FC_WIN_SOL_SOCKET, FC_WIN_SO_EXCLUSIVEADDRUSE, (const char*)&one, sizeof(one));
        if (p->family == FC_WIN_AF_INET6) {
            (void)setsockopt(s, FC_WIN_IPPROTO_IPV6, FC_WIN_IPV6_V6ONLY, (const char*)&zero, sizeof(zero));
        }
        if (bind(s, p->addr, (int)p->addrlen) == 0 && listen(s, FC_WIN_SOMAXCONN) == 0) {
            *out = (int64_t)s;
            code = FC_NET_OK;
            break;
        }
        code = FC_NET_LAST_CODE();
        closesocket(s);
    }
    freeaddrinfo((struct addrinfo*)list);
#else
    for (struct addrinfo* p = (struct addrinfo*)list; p != NULL; p = p->ai_next) {
        int s = socket(p->ai_family, p->ai_socktype, p->ai_protocol);
        if (s < 0) {
            code = FC_NET_LAST_CODE();
            continue;
        }
        int one = 1;
        (void)setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
#if defined(IPV6_V6ONLY)
        if (p->ai_family == AF_INET6) {
            int zero = 0;
            (void)setsockopt(s, IPPROTO_IPV6, IPV6_V6ONLY, &zero, sizeof(zero));
        }
#endif
        if (bind(s, p->ai_addr, p->ai_addrlen) == 0 && listen(s, SOMAXCONN) == 0) {
            *out = (int64_t)s;
            code = FC_NET_OK;
            break;
        }
        code = FC_NET_LAST_CODE();
        close(s);
    }
    freeaddrinfo((struct addrinfo*)list);
#endif
    return code;
}

/* Connect to host:port, trying each resolved address in turn. */
static inline int32_t fc_net_dial(const uint8_t* host, size_t host_len, int32_t port,
                                  int64_t* out) {
    *out = -1;
    void* list = NULL;
    int32_t code = fc_net_resolve(host, host_len, port, 0, &list);
    if (code != FC_NET_OK) return code;
    code = FC_NET_CONNECTION_REFUSED;
#if defined(_WIN32)
    for (fc_win_addrinfo* p = (fc_win_addrinfo*)list; p != NULL; p = p->next) {
        uintptr_t s = socket(p->family, p->socktype, p->protocol);
        if (FC_NET_BAD(s)) {
            code = FC_NET_LAST_CODE();
            continue;
        }
        if (connect(s, p->addr, (int)p->addrlen) == 0) {
            *out = (int64_t)s;
            code = FC_NET_OK;
            break;
        }
        code = FC_NET_LAST_CODE();
        closesocket(s);
    }
    freeaddrinfo((struct addrinfo*)list);
#else
    for (struct addrinfo* p = (struct addrinfo*)list; p != NULL; p = p->ai_next) {
        int s = socket(p->ai_family, p->ai_socktype, p->ai_protocol);
        if (s < 0) {
            code = FC_NET_LAST_CODE();
            continue;
        }
        int r;
        do {
            r = connect(s, p->ai_addr, p->ai_addrlen);
        } while (r != 0 && errno == EINTR);
        if (r == 0) {
            *out = (int64_t)s;
            fc_net_prepare(*out);
            code = FC_NET_OK;
            break;
        }
        code = FC_NET_LAST_CODE();
        close(s);
    }
    freeaddrinfo((struct addrinfo*)list);
#endif
    return code;
}

/* The local port a socket is bound to (after binding port 0). The port
 * sits at bytes 2..3, big-endian, of both sockaddr_in and sockaddr_in6
 * on every platform. */
static inline int32_t fc_net_local_port(int64_t h, int32_t* port) {
    *port = 0;
    if (h < 0) return FC_NET_INVALID_HANDLE;
    union {
        struct sockaddr* align;
        unsigned char bytes[128];
    } addr;
    memset(&addr, 0, sizeof(addr));
#if defined(_WIN32)
    int len = (int)sizeof(addr);
    if (getsockname((uintptr_t)h, (struct sockaddr*)addr.bytes, &len) != 0) return FC_NET_LAST_CODE();
#else
    socklen_t len = (socklen_t)sizeof(addr);
    if (getsockname((int)h, (struct sockaddr*)addr.bytes, &len) != 0) return FC_NET_LAST_CODE();
#endif
    if (len < 4) return FC_NET_OTHER;
    *port = ((int32_t)addr.bytes[2] << 8) | (int32_t)addr.bytes[3];
    return FC_NET_OK;
}

/* Wait for the next connection on a listening socket. */
static inline int32_t fc_net_accept(int64_t h, int64_t* out) {
    *out = -1;
    if (h < 0) return FC_NET_INVALID_HANDLE;
#if defined(_WIN32)
    uintptr_t s = accept((uintptr_t)h, NULL, NULL);
    if (FC_NET_BAD(s)) return FC_NET_LAST_CODE();
#else
    int s;
    do {
        s = accept((int)h, NULL, NULL);
    } while (s < 0 && errno == EINTR);
    if (s < 0) return FC_NET_LAST_CODE();
#endif
    *out = (int64_t)s;
    fc_net_prepare(*out);
    return FC_NET_OK;
}

/* Send all `len` bytes. `*sent` is how many went out before an error. */
static inline int32_t fc_net_send_all(int64_t h, const uint8_t* buf, size_t len, size_t* sent) {
    *sent = 0;
    if (h < 0) return FC_NET_INVALID_HANDLE;
    while (*sent < len) {
        size_t chunk = len - *sent;
        if (chunk > (size_t)1 << 30) chunk = (size_t)1 << 30;
#if defined(_WIN32)
        int n = send((uintptr_t)h, (const char*)buf + *sent, (int)chunk, 0);
        if (n < 0) return FC_NET_LAST_CODE();
#else
#if defined(MSG_NOSIGNAL)
        ssize_t n = send((int)h, buf + *sent, chunk, MSG_NOSIGNAL);
#else
        ssize_t n = send((int)h, buf + *sent, chunk, 0);
#endif
        if (n < 0) {
            if (errno == EINTR) continue;
            return FC_NET_LAST_CODE();
        }
#endif
        *sent += (size_t)n;
    }
    return FC_NET_OK;
}

/* Receive up to `max` bytes into a malloc'd buffer (`*out`, `*out_len`;
 * the caller frees it). `*out_len == 0` means the peer closed. */
static inline int32_t fc_net_recv_some(int64_t h, size_t max, uint8_t** out, size_t* out_len) {
    *out = NULL;
    *out_len = 0;
    if (h < 0) return FC_NET_INVALID_HANDLE;
    if (max == 0) return FC_NET_OTHER;
    if (max > (size_t)1 << 30) max = (size_t)1 << 30;
    uint8_t* buf = (uint8_t*)fc_malloc(max);
    if (buf == NULL) return FC_NET_OTHER;
#if defined(_WIN32)
    int n = recv((uintptr_t)h, (char*)buf, (int)max, 0);
    if (n < 0) {
        int32_t code = FC_NET_LAST_CODE();
        fc_free(buf);
        return code;
    }
#else
    ssize_t n;
    do {
        n = recv((int)h, buf, max, 0);
    } while (n < 0 && errno == EINTR);
    if (n < 0) {
        int32_t code = FC_NET_LAST_CODE();
        fc_free(buf);
        return code;
    }
#endif
    if ((size_t)n < max) {
        uint8_t* shrunk = (uint8_t*)fc_realloc(buf, n > 0 ? (size_t)n : 1);
        if (shrunk != NULL) buf = shrunk;
    }
    *out = buf;
    *out_len = (size_t)n;
    return FC_NET_OK;
}

/* Close `h` if it is a socket; anything else is left alone. */
static inline void fc_net_close_socket(int64_t h) {
    if (h < 0) return;
#if defined(_WIN32)
    closesocket((uintptr_t)h);
#else
    int type = 0;
    socklen_t len = (socklen_t)sizeof(type);
    if (getsockopt((int)h, SOL_SOCKET, SO_TYPE, &type, &len) == 0) close((int)h);
#endif
}
#else
static inline int32_t fc_net_listen(const uint8_t* host, size_t host_len, int32_t port, int64_t* out) {
    (void)host; (void)host_len; (void)port; *out = -1; return FC_NET_UNSUPPORTED;
}
static inline int32_t fc_net_dial(const uint8_t* host, size_t host_len, int32_t port, int64_t* out) {
    (void)host; (void)host_len; (void)port; *out = -1; return FC_NET_UNSUPPORTED;
}
static inline int32_t fc_net_local_port(int64_t h, int32_t* port) {
    (void)h; *port = 0; return FC_NET_UNSUPPORTED;
}
static inline int32_t fc_net_accept(int64_t h, int64_t* out) {
    (void)h; *out = -1; return FC_NET_UNSUPPORTED;
}
static inline int32_t fc_net_send_all(int64_t h, const uint8_t* buf, size_t len, size_t* sent) {
    (void)h; (void)buf; (void)len; *sent = 0; return FC_NET_UNSUPPORTED;
}
static inline int32_t fc_net_recv_some(int64_t h, size_t max, uint8_t** out, size_t* out_len) {
    (void)h; (void)max; *out = NULL; *out_len = 0; return FC_NET_UNSUPPORTED;
}
static inline void fc_net_close_socket(int64_t h) {
    (void)h;
}
#endif

/* Test-only accumulator used by examples that need a side-effect
 * sink before closures with captured state exist. Three helpers:
 *   - fc_test_acc_reset(): clear the slot
 *   - fc_test_acc_add(int32_t): add to the slot
 *   - fc_test_acc_get(): read the slot back
 * The state is one int32_t (shared by the units of a split program).
 * Removed once closures land. */
FC_STATE(int32_t fc_test_accumulator_slot, 0);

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

/* `vec::as_bytes` / `str::as_bytes` (RFC 0017, since 1.6): a slice over
 * a vector's buffer. A null buffer (an empty vector) gives an empty slice. */
static inline fc_slice_uint8_t fc_vec_view_u8(uint8_t* data, size_t len) {
    fc_slice_uint8_t s;
    s.data = data;
    s.len = len;
    return s;
}
FC_DEFINE_SLICE(int8_t, fc_slice_int8_t);
FC_DEFINE_SLICE(uint16_t, fc_slice_uint16_t);
FC_DEFINE_SLICE(int16_t, fc_slice_int16_t);
FC_DEFINE_SLICE(uint32_t, fc_slice_uint32_t);
FC_DEFINE_SLICE(int32_t, fc_slice_int32_t);
FC_DEFINE_SLICE(uint64_t, fc_slice_uint64_t);
FC_DEFINE_SLICE(int64_t, fc_slice_int64_t);
FC_DEFINE_SLICE(float, fc_slice_float);
FC_DEFINE_SLICE(double, fc_slice_double);

/* SipHash-1-3 for hash table placement. All additions wrap in uint64_t.
 * Assemble little endian words bytewise, including on unaligned slices. */
static inline uint64_t fc_hm_rot(uint64_t x, unsigned n) {
    return (x << n) | (x >> (64 - n));
}

static inline void fc_hm_round(uint64_t v[4]) {
    v[0] += v[1]; v[1] = fc_hm_rot(v[1], 13) ^ v[0];
    v[0] = fc_hm_rot(v[0], 32);
    v[2] += v[3]; v[3] = fc_hm_rot(v[3], 16) ^ v[2];
    v[0] += v[3]; v[3] = fc_hm_rot(v[3], 21) ^ v[0];
    v[2] += v[1]; v[1] = fc_hm_rot(v[1], 17) ^ v[2];
    v[2] = fc_hm_rot(v[2], 32);
}

static inline size_t fc_hm_bytes(uint8_t *p, size_t n, uint64_t a, uint64_t b) {
    uint64_t v[4] = {
        UINT64_C(0x736f6d6570736575) ^ a, UINT64_C(0x646f72616e646f6d) ^ b,
        UINT64_C(0x6c7967656e657261) ^ a, UINT64_C(0x7465646279746573) ^ b
    };
    uint64_t tail = (uint64_t)n << 56;
    while (n >= 8) {
        uint64_t word = 0;
        for (unsigned i = 0; i < 8; ++i) word |= (uint64_t)p[i] << (8 * i);
        v[3] ^= word;
        fc_hm_round(v);
        v[0] ^= word;
        p += 8;
        n -= 8;
    }
    for (unsigned i = 0; i < n; ++i) tail |= (uint64_t)p[i] << (8 * i);
    v[3] ^= tail;
    fc_hm_round(v);
    v[0] ^= tail;
    v[2] ^= 255;
    for (unsigned i = 0; i < 3; ++i) fc_hm_round(v);
    return (size_t)(v[0] ^ v[1] ^ v[2] ^ v[3]);
}

static inline size_t fc_hm_word(uint64_t x, uint64_t a, uint64_t b) {
    uint8_t bytes[8];
    for (unsigned i = 0; i < 8; ++i) bytes[i] = (uint8_t)(x >> (8 * i));
    return fc_hm_bytes(bytes, 8, a, b);
}

static inline uint8_t *fc_hm_data(fc_slice_uint8_t view) {
    return view.data;
}

/* Slices over the buffers of the prelude's text types (RFC 0021): a
 * `Str`'s or `unicode::Latin1`'s bytes, a `unicode::Str16`'s units. Only
 * the prelude calls these, inside one function, while nothing changes
 * the buffer. */
static inline fc_slice_uint8_t fc_text_view_u8(uint8_t* data, size_t len) {
    fc_slice_uint8_t s = { data, len };
    return s;
}

static inline fc_slice_uint16_t fc_text_view_u16(uint16_t* data, size_t len) {
    fc_slice_uint16_t s = { data, len };
    return s;
}

#endif /* FASTC_RUNTIME_H */
