# EmberKen macOS personality test

`macos_test.rs` is a small freestanding Rust (`#![no_std]`) program for the
EmberKen macOS personality. It:

1. starts as a normal Linux process and creates a pipe with Linux syscall 22,
2. opts into the personality with Linux `personality(0x10000000)`,
3. calls Darwin BSD syscalls (`write` 4, `getpid` 20, `nosys` 0, `kqueue`
   362, `kevent` 363) and checks the Darwin carry-flag error convention,
4. calls XNU Mach traps (`task_self_trap` -28, `mach_reply_port` -26,
   `_kernelrpc_mach_port_allocate_trap` -16,
   `_kernelrpc_mach_port_insert_right_trap` -21, `mach_msg_trap` -31,
   `_kernelrpc_mach_vm_allocate_trap` -10, `_kernelrpc_mach_vm_map_trap`
   -15, `_kernelrpc_mach_vm_deallocate_trap` -12), sends and receives a real
   Mach message, allocates/frees memory the macOS way, and checks a
   not-ready trap returns `KERN_NOT_SUPPORTED` (46),
5. tests `kqueue` with `EVFILT_READ`, `EVFILT_TIMER` and `EVFILT_USER`,
6. exits through Darwin `exit` (1) with status 0 on PASS, 1 on FAIL.

Build it with `./build.sh` (needs `rustc`). The test was booted on QEMU with
the EmberKen kernel; see `docs/emberken-macos-personality.md` for the kernel
side and the recorded test output.
