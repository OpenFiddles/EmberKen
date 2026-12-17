# Darling kernel requirements and EmberKen hooks

This document records what the open-source Darling compatibility layer
needs from Linux, what EmberKen already provides, and the new kernel
interface EmberKen adds for Darling (part 3 of issue #1).

## What Darling needs from the kernel

Current Darling (since 2022, the `darlingserver` design) runs in
userspace without a kernel module. It still relies on Linux kernel
features. The historical Darling LKM (`src/lkm`, now dropped) and the
current docs (`docs.darlinghq.org`) list these needs:

| Darling need | Where it is documented | EmberKen today |
|---|---|---|
| 64-bit x86 Linux, 5.0+, SSE3 | Build instructions | Yes: Linux 6.12.121, x86_64 |
| Mount, UTS and PID namespaces (+ unprivileged user namespaces for rootless mode) | Containerization; `src/startup/darling.c` | Yes: `CONFIG_NAMESPACES`, `CONFIG_UTS_NS`, `CONFIG_PID_NS`, `CONFIG_USER_NS` |
| Overlayfs for the Darling root | Containerization | Yes: `CONFIG_OVERLAY_FS` |
| `personality(2)` flags (`READ_IMPLIES_EXEC`, `ADDR_NO_RANDOMIZE`) | `src/startup/mldr/exec_policy.c`, `mldr.c` | Yes: `sys_personality` and normal Linux personality bits |
| ptrace attach/interrupt/stop, register and debug-register read/write (`PTRACE_ATTACH`/`SEIZE`/`INTERRUPT`, `GETREGSET`/`SETREGSET`, `POKEUSER`, `GETREGS`) | Mach exceptions doc; `darlingserver` debugging | Yes: full ptrace in `kernel/ptrace.c`; `CONFIG_CHECKPOINT_RESTORE=y` |
| `process_vm_readv`/`process_vm_writev` for server memory access | Threads and friends doc | Yes: `sys_process_vm_readv/writev` |
| Yama ptrace scope note; `PR_SET_PTRACER` | `mldr.c`, `posix_spawn_fork_ptracer` test | Yes: Yama and `PR_SET_PTRACER` kept in the config |
| Hardware breakpoints/watchpoints via `perf_event_open` | Debugging doc | Yes: `CONFIG_PERF_EVENTS=y`; sysctl `kernel.perf_event_paranoid` |
| POSIX timers, `timerfd`, `eventfd`, `epoll`, Unix sockets with SCM_RIGHTS | darlingserver event loop / RPC docs | Yes: `eventfd`, `timerfd`, `epoll`, `CONFIG_UNIX=y` |
| Futex and `futex_waitv` | i386/arm64 emulation docs, `emu_syscall32.c` | Yes: `CONFIG_FUTEX=y`, `CONFIG_FUTEX_PI=y` (6.12 includes `futex_waitv`) |
| POSIX message queues and SysV IPC (shared with host for X11/MIT-SHM) | `src/lkm` history, architecture notes | Yes: `CONFIG_POSIX_MQUEUE=y`, `CONFIG_SYSVIPC=y` |
| 32-bit x86 guest support (`int 0x80`, `set_thread_area`, `modify_ldt`, GDT/LDT) | CPU emulation doc; `tests/mldr/emu_compat32.c` | Yes: `CONFIG_IA32_EMULATION=y`, `CONFIG_COMPAT=y` |
| `arch_prctl`/FSGSBASE for thread-local storage | Thread-local storage doc | Yes: `sys_arch_prctl`, FSGSBASE support |
| `vm.mmap_min_addr` lowering for 32-bit mappings | Common issues | Yes: normal sysctl `vm.mmap_min_addr` |
| Core dumps (`kernel.core_pattern`, `ulimit -c`) | Debugging doc | Yes: normal Linux coredump path |
| Task notification of fork/exec/exit (old LKM task registry via eventfd) | Historical `darling-newlkm` `task_registry.c`, `api.h` | **Missing** -> added below |
| Thread state snapshot for suspended/checkpointed threads (old LKM `thread_suspended`, `thread_get_state`/`set_state` paths) | Historical LKM `api.h`, Mach exceptions doc | ptrace covers ptrace-stopped tasks; **no small Darling-specific call** -> added below |
| Stable call to claim the Darling personality | Issue #1 part 3 requirement | **Missing** -> added below |
| Full in-kernel Mach traps / BSD threads (`_kernelrpc_*`, `psynch_*`, Mach ports) | Old LKM `api.h` | **Not added**: current Darling implements these in userspace `darlingserver`; EmberKen does not duplicate them |

Notes on the historical LKM: its syscalls `NR_ptrace_thupdate`,
`NR_ptrace_sigexc`, `NR_thread_suspended`, `NR_sigprocess` and the task
notification registry were removed when Darling moved to
`darlingserver`. Modern Darling uses userspace cooperative debugging
with real-time signals plus normal Linux ptrace only for host
debuggers. The EmberKen hooks below give Darling a native way to claim
the personality and to receive lifecycle notices and stopped-thread
state without adding a kernel module.

## New EmberKen kernel call

Implemented in:

- `include/uapi/linux/emberken_darling.h` - user ABI
- `kernel/emberken_darling.c` - implementation (C kernel glue; the
  kernel's `CONFIG_RUST` is intentionally off in EmberKen, so this is
  minimal existing-style kernel C, as the issue rules allow)
- `kernel/Makefile` - one line to build the new object
- `docs/darling-kernel-hooks.md` - this document
- `tools/testing/selftests/emberken/darling_hooks.rs` - Rust test

The interface is the ioctl(2) set on `/dev/emberken_darling`, a
misc device registered at boot. It does not add a new syscall number
and does not touch the syscall table, so it cannot collide with the NT
syscall/personality work in parts 1 and 2. All per-task state lives in a
small hash table inside `kernel/emberken_darling.c`; lifecycle events
come from the existing `sched_process_fork`, `sched_process_exec` and
`sched_process_exit` tracepoints. No fork/exec/exit/sched core file is
modified.

Open the device and call:

```
ioctl(fd, EMBERKEN_DARLING_IOCTL_<command>, arg)
```

Commands:

- `EMBERKEN_DARLING_IOCTL_QUERY` (arg = pointer to `__u32`): return the
  calling task's flags in `*arg`. `0` for a normal Linux task,
  `EMBERKEN_DARLING_FLAG_CLAIMED` = 1 after a claim. Off by default for
  every Linux process. Returns 0 or `-EFAULT`/`-EINVAL`.
- `EMBERKEN_DARLING_IOCTL_CLAIM` (arg must be 0): mark the calling task
  as a Darling task. New children and threads inherit the claim.
  Returns 0, or `-ENOMEM`. Calling it again is harmless.
- `EMBERKEN_DARLING_IOCTL_RELEASE` (arg must be 0): clear the claim on
  the calling task. Returns 0.
- `EMBERKEN_DARLING_IOCTL_NOTIFY` (arg = pointer to
  `struct emberken_darling_notify { __u32 fd; __u32 mask; }`):
  register an eventfd. `mask` selects `EMBERKEN_DARLING_EVENT_FORK`
  (1, any new child/thread), `_EXEC` (2), `_EXIT` (4) or `_ALL` (7).
  Every matching event adds 1 to the eventfd counter. The kernel holds
  its own reference to the eventfd file. Children/threads inherit the
  registration with their own reference, so a child exit signals the
  same eventfd. Returns 0, or `-EBADF` (bad fd), `-EINVAL` (not an
  eventfd or bad mask), `-ENOSYS` (no `CONFIG_EVENTFD`), `-ENOMEM`.
  A new registration replaces the old one.
- `EMBERKEN_DARLING_IOCTL_THREAD_STATE` (arg = pointer to
  `struct emberken_darling_thread_state`): checkpoint/thread-state
  snapshot. `tid = 0` reads the calling thread; another `tid` must
  belong to a Darling task that the caller may ptrace
  (`ptrace_may_access` with `PTRACE_MODE_ATTACH_REALCREDS`) and the
  target must be stopped (`SIGSTOP` or ptrace stop). A running foreign
  thread returns `-EBUSY`, a non-Darling target returns `-EACCES`.
  The call returns task state bits (`RUNNING`, `STOPPED`, `TRACED`),
  the Darling flags, and up to `EMBERKEN_DARLING_REGS_MAX * 8` bytes of
  the architecture's `struct pt_regs`. Register writes and resume still
  use existing `PTRACE_SETREGSET` and `SIGCONT`/`PTRACE_CONT`; this hook
  does not duplicate ptrace.

## Test on a real EmberKen boot

The test program is `tools/testing/selftests/emberken/darling_hooks.rs`
(Rust, static musl, no C). It uses raw `syscall(2)` for ioctl so kernel
error codes are visible, and checks default-off personality,
claim/query/release, eventfd notification for fork and exit,
stopped-child register snapshot, and that a released task is refused
with `-EACCES`.

Build the test program:

```sh
rustc -O --target x86_64-unknown-linux-musl \
      -C target-feature=+crt-static \
      -o darling_hooks_test \
      tools/testing/selftests/emberken/darling_hooks.rs
```

Put `darling_hooks_test` and a static busybox in an initramfs, with an
`/init` that mounts proc/sys/devtmpfs (so `/dev/emberken_darling`
exists), runs `/darling_hooks_test`, then `exec /bin/sh` on
`console=ttyS0`. Boot the rebuilt EmberKen x86_64 `bzImage` with QEMU:

```sh
qemu-system-x86_64 -kernel arch/x86/boot/bzImage \
  -initrd initramfs.cpio.gz -append "console=ttyS0 panic=-1" \
  -nographic -no-reboot -m 512
```

The kernel logs a normal Linux boot, `/init` prints `uname -a`, the
test prints its check lines ending in `emberken-darling-test: PASS`
(exit code 0), and then a normal shell runs (`uname -r`, `echo`, etc.).

## What is done and what is not

Done and tested on the rebuilt kernel in QEMU:

- Off-by-default Darling personality claim/query/release via
  `/dev/emberken_darling`.
- Real eventfd notification on fork/clone, exec and exit, inherited by
  children, delivered through the kernel tracepoint hooks.
- Real stopped-thread register snapshot and state query for Darling
  tasks, with ptrace permission checks.
- Normal Linux boot and shell still work; native processes never open
  the device and see no change.

Not done in this step (listed honestly):

- No in-kernel Mach traps, Mach ports, BSD threads or psynch calls.
  Modern Darling implements those in userspace `darlingserver`; the old
  LKM interface is intentionally not recreated.
- No register write or thread freeze/resume in the new ioctl; those use
  existing ptrace and signals.
- No per-thread-group state shared across existing threads: the claim
  is per task and inherited by new children/threads. A multi-threaded
  Darling process should claim in each existing thread (in practice the
  loader claims before creating threads).
- The thread-state register blob is the native architecture's
  `struct pt_regs`; a 32-bit compat caller gets the native kernel
  register layout (the ioctl struct layout itself is 32/64 compatible).
- If `CONFIG_TRACEPOINTS` is off in a build, registration fails and the
  hooks return an error instead of pretending to notify.
