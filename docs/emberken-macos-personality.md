# EmberKen macOS personality (Darling kernel layer)

This is the macOS kernel layer that sits beyond Darling's first hooks:
a per-process macOS syscall personality, Mach IPC basics, Mach VM basics
and kqueue. It is off by default: normal Linux processes use the unchanged
Linux syscall table and behaviour.

## Files

| Path | Purpose |
| --- | --- |
| `include/linux/emberken_macos.h` | personality flag and syscall hook declarations |
| `kernel/emberken/macos.h` | internal constants and functions (XNU numbers/structs) |
| `kernel/emberken/macos.c` | personality dispatch, Darwin BSD syscalls, CF errno ABI |
| `kernel/emberken/macos_ipc.c` | Mach ports, task/thread/host ports, `mach_msg` |
| `kernel/emberken/macos_vm.c` | `mach_vm_allocate`, `mach_vm_deallocate`, `mach_vm_map` |
| `kernel/emberken/macos_kqueue.c` | `kqueue`, `kevent`, `kevent64` |
| `tools/emberken-macos-test/` | freestanding Rust test program for QEMU |

The layer is built for `CONFIG_X86_64` only (`obj-$(CONFIG_X86_64) +=
emberken/` in `kernel/Makefile`); other architectures are untouched and
get inline no-op stubs. No Kconfig symbol is needed.

### Why C kernel glue instead of in-kernel Rust

EmberKen now enables `CONFIG_RUST` in `config.d/20-rust-ready.config` for the
Rust syscall personality layer (issue #1 parts 1-2), and its CI workflow
installs a matched Rust/LLVM toolchain. Linux 6.12 still has no Rust kernel
abstractions for syscall entry (`pt_regs`), `task_struct` lifetime, user
copy, `vm_mmap`/`vm_munmap`, `anon_inode_getfd` or `file_operations` needed
here. So this layer is written as minimal, self-contained existing-style
kernel glue in new C files under `kernel/emberken/`. The test program is
Rust (`#![no_std]`).

## Personality

The flag `EMBERKEN_PERSONALITY_MACOS = 0x10000000` lives in
`task_struct::personality` above `PER_MASK`, so the low byte stays
`PER_LINUX` and all existing Linux personality checks keep working.
A process opts in with the existing Linux call:

```c
personality(0x10000000);   /* Linux syscall 135, one-way for this process */
```

`do_syscall_x64()` calls `emberken_macos_syscall()` before the Linux table
lookup. For a normal Linux process it returns false and dispatch is
unchanged. For a macOS process:

- negative syscall numbers are XNU Mach traps (`-number` from
  `osfmk/mach/syscall_sw.h`), returning `kern_return_t` in RAX;
- positive numbers use Darwin BSD numbers (`bsd/kern/syscalls.master`);
- BSD results follow Darwin's ABI: CF clear means RAX is the result, CF set
  means RAX is a positive Darwin errno (Linux errno values are translated).

The personality state (port namespace) is per task and is freed through
`emberken_macos_task_exit()` called from x86 `exit_thread()` (which runs
from `do_exit()` on every exit path, including signals).

## Implemented calls

### BSD syscalls

| Number | Call | Notes |
| --- | --- | --- |
| 1 | `exit` | calls `do_exit((status & 0xff) << 8)` |
| 3, 4 | `read`, `write` | delegated to `ksys_read`/`ksys_write` |
| 5 | `open` | Darwin open flags translated to Linux flags |
| 6 | `close` | `close_fd` |
| 20 | `getpid` | current thread group pid |
| 362 | `kqueue` | anonymous-inode kqueue fd |
| 363 | `kevent` | 32-byte Darwin `struct kevent` |
| 369 | `kevent64` | 48-byte `struct kevent64_s` changes/events; timeout arg not wired yet |
| 0 | `nosys` | returns ENOSYS (78) with CF set |
| others | - | ENOSYS (78) with CF set |

### Mach traps (negative numbers)

Ports/rights: `_kernelrpc_mach_port_allocate_trap` (-16, RECEIVE/SEND/
SEND_ONCE; PORT_SET returns `KERN_NOT_SUPPORTED` = 46),
`_kernelrpc_mach_port_deallocate_trap` (-18),
`_kernelrpc_mach_port_mod_refs_trap` (-19, SEND/SEND_ONCE),
`_kernelrpc_mach_port_insert_right_trap` (-21, MAKE_SEND/COPY_SEND/
MAKE_SEND_ONCE/MOVE_SEND).

Self ports: `mach_reply_port` (-26), `thread_self_trap` (-27),
`task_self_trap` (-28), `host_self_trap` (-29),
`thread_get_special_reply_port` (-50). `task_for_pid` (-45),
`task_name_for_pid` (-44) and `pid_for_task` (-46) work for the caller's own
task and return `KERN_FAILURE` otherwise.

Messages: `mach_msg_trap` (-31) with `MACH_SEND_MSG` and `MACH_RCV_MSG`
(`MACH_RCV_TIMEOUT` in milliseconds, `MACH_RCV_INTERRUPT`,
`MACH_RCV_LARGE` size check). Messages use the 24-byte
`mach_msg_header_t` layout, are queued on the destination port and copied
to the receiver. Errors use real XNU codes: `MACH_SEND_INVALID_DEST`
(0x10000003), `MACH_SEND_MSG_TOO_SMALL` (0x10000008),
`MACH_SEND_INVALID_MEMORY` (0x1000000c), `MACH_SEND_TOO_LARGE`
(0x1000000e), `MACH_SEND_INVALID_HEADER` (0x10000010),
`MACH_RCV_INVALID_NAME` (0x10004002), `MACH_RCV_TIMED_OUT`
(0x10004003), `MACH_RCV_TOO_LARGE` (0x10004004),
`MACH_RCV_INTERRUPTED` (0x10004005), `MACH_RCV_PORT_DIED` (0x10004009).

Known but not-ready traps return real Mach codes, never fake success:
`mach_msg_overwrite_trap` (-32), `mach_msg2_trap` (-47), port
move/construct/destruct (`-20`, `-24`, `-25`) and Mach semaphores return
`KERN_NOT_SUPPORTED` (46); unknown trap numbers return
`KERN_INVALID_ARGUMENT` (4) like XNU's `kern_invalid()`.

### Mach VM

- `_kernelrpc_mach_vm_allocate_trap` (-10): `VM_FLAGS_ANYWHERE` or fixed
  address, `VM_FLAGS_OVERWRITE`, anonymous read/write pages via `vm_mmap()`.
- `_kernelrpc_mach_vm_deallocate_trap` (-12): `vm_munmap()`.
- `_kernelrpc_mach_vm_map_trap` (-15): explicit `VM_PROT_READ/WRITE/EXECUTE`
  and flags; mask other than page alignment returns `KERN_NOT_SUPPORTED`.
- `_kernelrpc_mach_vm_protect_trap` (-14) and purgable control (-11) return
  `KERN_NOT_SUPPORTED` (46) for now.

Errors: `KERN_INVALID_ADDRESS` (1), `KERN_PROTECTION_FAILURE` (2),
`KERN_NO_SPACE` (3), `KERN_INVALID_ARGUMENT` (4).

### kqueue

Built on Linux poll wait queues and hrtimers. `emberk_kq_poll` and the
kevent wait loop register on the kqueue wait queue and target file wait
queues through the standard `poll_table` machinery.

- Filters: `EVFILT_READ` (-1), `EVFILT_WRITE` (-2), `EVFILT_TIMER` (-7,
  milliseconds by default plus `NOTE_SECONDS`/`NOTE_USECONDS`/
  `NOTE_NSECONDS`), `EVFILT_USER` (-10, `NOTE_TRIGGER` and FF flag
  operations).
- Flags: `EV_ADD`, `EV_DELETE`, `EV_ENABLE`, `EV_DISABLE`, `EV_ONESHOT`,
  `EV_CLEAR`, `EV_DISPATCH`; errors are delivered as `EV_ERROR` events with
  Darwin errno in `data` when event space exists.
- Not implemented: other filters (`EVFILT_VNODE`, `EVFILT_PROC`,
  `EVFILT_MACHPORT`, ...) return EINVAL; `EV_RECEIPT` returns EINVAL.

## Scope limits (honest)

- Port namespaces are per task and messages stay inside one task for now.
  Cross-task port transfer, port sets, vouchers, out-of-line descriptors,
  reply-port right transfer (`msgh_remote_port` is set to `MACH_PORT_NULL` on
  receive), fork and exec are not implemented yet.
- `kevent64` timeout argument is not read yet; pass 0 for no wait or use
  `kevent`.
- `vm_protect`, `mach_msg_overwrite`, `mach_msg2` and Mach semaphores are
  not ready and return real error codes listed above.

## Test

`tools/emberken-macos-test/macos_test.rs` is built with `build.sh` (Rust
`no_std`, static, no libc) and booted in a QEMU initramfs with a BusyBox
shell. It starts as a normal Linux process, prints a Linux shell check,
opts into the macOS personality, exercises BSD syscalls, Mach port/message,
Mach VM, kqueue and error codes, and exits with Darwin `exit` status 0.

The local QEMU run used a minimal x86_64 config built from a fresh clone
of EmberKen `main` with this change; the Alpine `base-alpine-lts.config`
plus `config.d/` fragments were also used earlier to compile the changed
objects (`kernel/emberken/`, `arch/x86/entry/common.o`) successfully.
The full Alpine config CI build was not run locally. Real QEMU serial
output:

```text
[init] normal Linux boot OK: 6.12.121+
[init] normal shell test: shell-ok
hello
[test] EmberKen macOS personality test (Rust no_std)
[linux] pipe() -> 0 fds=3,4
[linux] personality(0x10000000) old=0x0 (PER_LINUX low byte=0x0)
[macos] BSD write syscall 4 works (CF clear)
[macos] BSD write=45 carry=0
[macos] BSD getpid=32 carry=0
[macos] BSD nosys -> rax(errno)=78 carry=1
[mach] task_self_trap=0x100 mach_reply_port=0x101
[mach] mach_port_allocate(RECEIVE) kr=0 name=0x102
[mach] mach_port_insert_right(MAKE_SEND) kr=0
[mach] mach_msg_trap(SEND) kr=0x0 size=32 id=0x1234
[mach] mach_msg_trap(RCV) kr=0x0 id=0x1234 payload=0xdeadbeefcafef00d local_port=0x102
[vm] mach_vm_allocate(4096) kr=0 addr=0x7f8a35afb000
[vm] read back=0x1122334455667788
[vm] mach_vm_deallocate kr=0
[vm] mach_vm_map(8192, RW) kr=0 addr=0x7f8a35afa000
[vm] map read back=0xa5a55a5a
[mach] mach_vm_protect (not ready) kr=46 (KERN_NOT_SUPPORTED=46)
[kqueue] kqueue() fd=5 carry=0
[kqueue] pipe write=1 kevent(READ) n=1 carry=0 filter=-1 ident=3 flags=0x0 udata=0xaaaa
[macos] BSD read=1 byte=107 carry=0
[kqueue] kevent(TIMER 20ms) n=1 carry=0 filter=-7 udata=0xbbbb
[kqueue] kevent(USER add) n=0 carry=0 trigger n=1 filter=-10 udata=0xcccc
[mach] mach_port_deallocate kr=0
[test] RESULT: PASS
[init] macos_test exit status=0
[init] TEST-STATUS-OK
[init] normal shell still works after macOS personality test: post-test-shell-ok
```
