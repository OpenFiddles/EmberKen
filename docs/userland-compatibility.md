# Userland compatibility targets

EmberKen's goal is to make the Linux kernel layer predictable for
compatibility runtimes. It does not by itself provide Android, Windows,
or macOS userlands: those require their own runtimes, loaders, libraries,
and application packaging. Track each target separately and do not treat
one passing smoke test as general application compatibility.

| Target | Kernel support in this tree | Current verification | Major remaining work |
| --- | --- | --- | --- |
| Android | Binder IPC, Binderfs, default Binder devices, container namespaces, and the 32-bit compat ABI are configured for x86_64 and arm64. | QEMU Binderfs/device tests run on both x86_64 and arm64. | Boot Waydroid with its real userspace, exercise Binder transactions and service startup, verify 32-bit ARM apps, and validate graphics/audio/input on hardware. |
| Windows | Experimental x86_64 NT syscall personality; four NT calls are implemented. The PE test loader is userspace test code, not a general PE loader. | x86_64 QEMU test enters a PE32+ image, writes to the console, checks an honest `STATUS_NOT_IMPLEMENTED`, and exits. | The NT personality is x86_64-only. On arm64, Wine/Proton must use the native AArch64 Linux ABI for ARM64 Windows apps; x86 Windows apps additionally need user-mode CPU translation (for example FEX/Box64) and binfmt_misc integration. |
| macOS via Darling | x86_64 Darwin syscall personality, a subset of BSD syscalls, Mach IPC/VM and kqueue, plus Darling lifecycle/thread-state hooks. This is not Apple's XNU kernel or native macOS driver support. | x86_64 QEMU tests the implemented syscall/Mach/kqueue paths and Darling hooks. | The kernel layer is x86_64-only. Run Darling's own userspace tests and smoke-test actual macOS applications; expand ABI support only against those failures. |

## Branding boundary

EmberKen branding belongs in the kernel release suffix, panic messages,
boot artwork, and OS presentation. The kernel must continue to identify
its compatible ABI as Linux: `uname -s`, `/proc/version`, Linux UAPI
headers, syscall conventions, and internal `include/linux` names are
consumed by userland and upstream kernel tooling. Renaming those is not a
cosmetic change and would make compatibility runtimes less reliable.

The x86_64 workflow runs its Linux, Android, Windows, and macOS/Darling
smoke tests against one QEMU boot; arm64 runs Linux and Android Binder
smoke tests in QEMU. Linux AArch64 uses the native `svc #0` syscall ABI
(number in `x8`, arguments in `x0`-`x5`); it is not the x86_64 `syscall`
ABI used by the NT and Darwin prototypes. These checks catch regressions in implemented interfaces;
they do not claim that arbitrary applications already run. Real Waydroid
and Darling integration, and a defined Windows application target, remain
the next end-to-end gates.

For Windows desktop apps, the practical Linux route is Wine/Proton, which
uses Linux kernel interfaces; EmberKen's NT syscall personality is a
separate experiment and is not the Wine execution path. Work toward real
application support should start by running the target runtime's own test
suite and fixing measured Linux ABI/configuration gaps, rather than adding
NT syscall numbers speculatively.
