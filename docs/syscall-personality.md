# EmberKen syscall personality and first NT syscall set

This is part 1 and part 2 of issue #1 ("Add a native Windows API and Darling
kernel layer so apps run at full speed"). Part 3 (Darling hooks) is separate.

The implementation is in Rust (`rust/kernel/ember/`). The only C is small
glue in existing kernel seams: one syscall definition, the syscall entry
check, and the Makefile line (see "Files added and touched" below). With
`CONFIG_RUST=n` everything compiles out and Linux behavior is unchanged.

## 1. Syscall personality layer

Each task has a syscall personality that selects which syscall table the
x86-64 syscall entry path uses. The default is native Linux (the NT bit is
clear), so normal Linux tasks use the Linux syscall table exactly as before.

A process selects its table with one x86-64 syscall:

```c
#include <linux/ember_personality.h>   /* uapi: personalities, syscall number */

syscall(EMBER_SYSCALL_PERSONALITY, EMBER_PERSONALITY_NT);
```

* `EMBER_SYSCALL_PERSONALITY` = `463`, a new x86-64 syscall
  (`arch/x86/entry/syscalls/syscall_64.tbl`, `kernel/ember_personality.c`).
* Argument 1 is `EMBER_PERSONALITY_LINUX` (0, back to Linux) or
  `EMBER_PERSONALITY_NT` (1). Any other value returns `-EINVAL`.
* Returns 0 on success. When the kernel is built without `CONFIG_RUST` the
  call returns `-ENOSYS`.
* The switch applies immediately when the syscall returns to user mode. The
  caller (a loader) does its Linux work first, makes this its last Linux
  syscall, and then jumps straight to the target entry point. There is no
  arm-on-exec flag yet.
* The personality is per task (inherited by `fork()`/`clone()` because the
  whole `task_struct` is copied), so set it while single-threaded.

Storage: one spare high bit of the existing `task_struct::personality`
field (`EMBER_PERSONALITY_NT_BIT` = `0x20000000`; the macOS personality
uses `0x10000000`, and upstream uses bits 0-27 for Linux personality
flags). No `task_struct` layout change is needed. A
task that calls the Linux `personality(2)` syscall before selecting NT may
clear this bit, like any other personality flag.

Enabling `CONFIG_RUST` (config fragment `config.d/20-rust-ready.config`)
needs `!CONFIG_MODVERSIONS`, so module symbol versioning is off; modules from
the same tree still load.

## 2. First NT syscall set

Tasks in the NT personality use the x86-64 NT syscall ABI:

* service number in `RAX` (low 32 bits),
* arguments 1-4 in `R10`, `RDX`, `R8`, `R9`; arguments 5-9 at
  `[RSP+0x28]`, `[RSP+0x30]`, ... on the user stack,
* `NTSTATUS` result in `RAX`.

Service numbers are the published Windows 10/11 x64 numbers
(`j00ru/windows-syscalls`, `x64/csv/nt.csv`):

| Number | Syscall | Implemented behavior |
| --- | --- | --- |
| `0x08` | `NtWriteFile` | Console handles only: `0x8` = stdout (Linux fd 1), `0xC` = stderr (fd 2). Writes synchronously through `kernel_write()` on the task's fd (the real tty/console path), fills `IO_STATUS_BLOCK { Status, Information }`. Async (`Event`, APC), `ByteOffset` and `Key` return `STATUS_NOT_IMPLEMENTED`. `0x4`/unknown handles return `STATUS_INVALID_HANDLE`. Bad user pointers return `STATUS_ACCESS_VIOLATION`. |
| `0x18` | `NtAllocateVirtualMemory` | Current process (`HANDLE -1`) only. Anonymous private memory via `vm_mmap()` (`MEM_COMMIT`/`MEM_RESERVE`), page/64 KiB rounding, `MAP_FIXED_NOREPLACE` when a base address is requested. `ZeroBits` and extra allocation flags return `STATUS_NOT_IMPLEMENTED`. Updates `*BaseAddress` and `*RegionSize`. |
| `0x1E` | `NtFreeVirtualMemory` | Current process only. `MEM_DECOMMIT` and `MEM_RELEASE` with an explicit non-zero size via `vm_munmap()`. `MEM_RELEASE` with size 0 (`STATUS_NOT_IMPLEMENTED`) needs region tracking, which is not implemented yet. |
| `0x2C` | `NtTerminateProcess` | Current process (`HANDLE -1`) only. Exits through `do_exit()` with the exit code in bits 8-15 (same as Linux `sys_exit()`), so the parent sees the low 8 bits of `ExitStatus` as the exit code. Any other handle returns `STATUS_INVALID_HANDLE`. |
| other `< 0x1000` | published NT range | `STATUS_NOT_IMPLEMENTED` (`0xC0000002`), never a fake success. |
| other `>= 0x1000` | outside the NT range | `STATUS_INVALID_SYSTEM_SERVICE` (`0xC000001C`). |

Initial console handles for an NT task are `0x4` stdin, `0x8` stdout,
`0xC` stderr (Windows-style small handle values). There is no kernel handle
table yet; the console handles map directly to the task's Linux fds 0/1/2.

## 3. Test: real QEMU boot of the rebuilt kernel

`tools/emberken/nt-personality/` contains:

* `pe_builder.rs` - Rust generator for a real PE32+ x86-64 console executable
  (`hello.exe`, 1024 bytes) with one `.text` section. Its entry point calls
  `NtWriteFile(0x8, ...)` with the message, checks `RAX == 0` and
  `IO_STATUS_BLOCK.Information == length`, calls `NtQueryInformationProcess`
  (number `0x19`, not implemented) and checks for `STATUS_NOT_IMPLEMENTED`,
  then calls `NtTerminateProcess(-1, 42)`. A failed check exits 7 or 9.
* `loader.rs` - static no_std x86-64 Linux ELF. It reads the PE with Linux
  syscalls, maps it at `ImageBase` (`0x140000000`), calls
  `syscall(EMBER_SYSCALL_PERSONALITY, EMBER_PERSONALITY_NT)` as its last
  Linux syscall and jumps to the PE entry point.
* `run-test.sh` - builds both, packs a busybox initramfs (`/init` runs normal
  Linux checks, then `/nt-loader /hello.exe`), boots `KERNEL` in QEMU with
  `console=ttyS0` and checks the serial log for:
  `EMBERKEN-LINUX-BOOT-OK`, `EMBERKEN-LINUX-UNAME=6.12.121-flarium-ember`,
  `EMBERKEN-LINUX-SHELL=LINUX-SHELL-OK`, the PE message, and
  `EMBERKEN-NT-EXIT=42`.

Run the focused NT test with a built kernel:

```sh
KERNEL=/path/to/arch/x86/boot/bzImage \
QEMU=/path/to/qemu-system-x86_64 \
QEMU_DATA=/path/to/qemu/share \
BUSYBOX=/path/to/static/busybox \
RUSTC=/path/to/rustc \
tools/emberken/nt-personality/run-test.sh
```

The PE builder and loader are Rust; `run-test.sh` is only test orchestration
(cpio/initramfs/QEMU), not product code.

The full x86_64 compatibility smoke suite is
`tools/emberken/compat/run-qemu-suite.sh`. It additionally runs the Android
Binderfs kselftest, the Darling hooks test, and the macOS-personality
syscall/Mach/kqueue test. CI runs this suite after building the x86_64
kernel.

## Files added and touched

Rust (the logic):

* `rust/kernel/ember/mod.rs` - personality syscall handler.
* `rust/kernel/ember/nt.rs` - NT syscall table and handlers.
* `tools/emberken/nt-personality/{pe_builder.rs,loader.rs}` - test program
  generator and loader.

Minimal C/kernel glue (existing kernel seams):

* `include/uapi/linux/ember_personality.h` - uapi personality constants and
  syscall number.
* `include/linux/ember_personality.h` - C prototype/inline interface, empty
  when `!CONFIG_RUST`.
* `kernel/ember_personality.c` - `SYSCALL_DEFINE1(ember_syscall_personality)`
  calling the Rust function (8 lines).
* `kernel/Makefile` - builds that glue file.
* `arch/x86/entry/syscalls/syscall_64.tbl` - x86-64 syscall 463 entry.
* `arch/x86/entry/common.c` - one check in `do_syscall_x64()` calling
  `ember_nt_syscall()` for NT tasks.
* `rust/kernel/lib.rs` - `pub mod ember;`.
* `config.d/20-rust-ready.config` - enables `CONFIG_RUST`, disables
  `CONFIG_MODVERSIONS`.
* `.github/workflows/emberken-build-arch.yml` - installs the kernel.org
  LLVM+Rust toolchain for x86_64/arm64; disables Rust on arm/riscv64.
* `docs/syscall-personality.md` - this file.
* `tools/emberken/nt-personality/run-test.sh` - test orchestration.

## Not done yet

* No PE loader in the kernel; loading is done by the user-space test loader.
* No PEB/TEB, no imports/relocations, no handle table, no `NtCreateFile`
  file I/O, no threads, no `NtQueryInformationProcess`.
* `NtFreeVirtualMemory` cannot release a region with Windows' zero-size
  `MEM_RELEASE` yet (no region tracking).
* No arm-on-exec personality flag.
* Darling hooks (issue part 3) are not part of this change.
