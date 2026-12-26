// The system calls the C library would ask a host for, answered here: the guest asks its host
// for nothing but the contract (ADR 0050). No file, no clock that moves, no randomness.
#include <string.h>
#include <wasi/wasip1.h>

__wasi_errno_t __wasi_args_get(uint8_t** argv, uint8_t* argv_buf) {
    (void)argv;
    (void)argv_buf;
    return 0;
}

__wasi_errno_t __wasi_args_sizes_get(__wasi_size_t* count, __wasi_size_t* bytes) {
    *count = 0;
    *bytes = 0;
    return 0;
}

__wasi_errno_t __wasi_environ_get(uint8_t** environ, uint8_t* environ_buf) {
    (void)environ;
    (void)environ_buf;
    return 0;
}

__wasi_errno_t __wasi_environ_sizes_get(__wasi_size_t* count, __wasi_size_t* bytes) {
    *count = 0;
    *bytes = 0;
    return 0;
}

__wasi_errno_t __wasi_clock_res_get(__wasi_clockid_t id, __wasi_timestamp_t* resolution) {
    (void)id;
    *resolution = 1;
    return 0;
}

__wasi_errno_t __wasi_clock_time_get(__wasi_clockid_t id, __wasi_timestamp_t precision,
                                     __wasi_timestamp_t* time) {
    (void)id;
    (void)precision;
    *time = 0;
    return 0;
}

__wasi_errno_t __wasi_fd_close(__wasi_fd_t fd) {
    (void)fd;
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_fd_fdstat_get(__wasi_fd_t fd, __wasi_fdstat_t* stat) {
    (void)fd;
    memset(stat, 0, sizeof(*stat));
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_fd_fdstat_set_flags(__wasi_fd_t fd, __wasi_fdflags_t flags) {
    (void)fd;
    (void)flags;
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_fd_prestat_get(__wasi_fd_t fd, __wasi_prestat_t* prestat) {
    (void)fd;
    (void)prestat;
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_fd_prestat_dir_name(__wasi_fd_t fd, uint8_t* path, __wasi_size_t len) {
    (void)fd;
    (void)path;
    (void)len;
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_fd_read(__wasi_fd_t fd, const __wasi_iovec_t* iovs, size_t iovs_len,
                              __wasi_size_t* read) {
    (void)fd;
    (void)iovs;
    (void)iovs_len;
    *read = 0;
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_fd_seek(__wasi_fd_t fd, __wasi_filedelta_t offset, __wasi_whence_t whence,
                              __wasi_filesize_t* position) {
    (void)fd;
    (void)offset;
    (void)whence;
    *position = 0;
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_fd_write(__wasi_fd_t fd, const __wasi_ciovec_t* iovs, size_t iovs_len,
                               __wasi_size_t* written) {
    (void)fd;
    (void)iovs;
    (void)iovs_len;
    *written = 0;
    return __WASI_ERRNO_BADF;
}

__wasi_errno_t __wasi_poll_oneoff(const __wasi_subscription_t* in, __wasi_event_t* out,
                                  __wasi_size_t count, __wasi_size_t* happened) {
    (void)in;
    (void)out;
    (void)count;
    *happened = 0;
    return __WASI_ERRNO_NOTSUP;
}

_Noreturn void __wasi_proc_exit(__wasi_exitcode_t code) {
    (void)code;
    __builtin_trap();
}

__wasi_errno_t __wasi_random_get(uint8_t* buffer, __wasi_size_t len) {
    memset(buffer, 0, len);
    return 0;
}

__wasi_errno_t __wasi_sched_yield(void) {
    return 0;
}
