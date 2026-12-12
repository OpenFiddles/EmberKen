# Custom kernel: what we'd actually customize, and why

Status: **workflow ready, kernel not yet default.** The image ships
Alpine's prebuilt `linux-lts` (6.12.121) and will keep doing so as the
fallback GRUB entry forever. The custom kernel is built by GitHub
Actions (`.github/workflows/build-kernel.yml`) because the sandbox
can't compile one in reasonable time and GitHub runners can, free.

## The honest starting point

Alpine's `linux-lts` config is already a good desktop config. Checked
against the rootfs `config-6.12.121-0-lts`, it already has:
`HZ=1000`, `PREEMPT_VOLUNTARY` + `PREEMPT_DYNAMIC`, `SCHED_AUTOGROUP`,
transparent hugepages, MGLRU, zswap, zram (module), schedutil governor,
DRM built-in, module signing, lockdown LSM (force-none), binder +
binderfs (Waydroid-ready!), KVM/virtio/NVMe/WiFi/Btrfs/F2FS as modules,
3598 modules / 2323 built-ins, 14 MB vmlinuz, 123 MB modules.

So a custom kernel is **not** about fixing a bad config. It's about
identity, boot shape, and owning our update cadence. Ranked menu:

## Ranked customization menu

### Tier 1 — do now (in `config.d/` already)

1. **Name it ours.** `CONFIG_LOCALVERSION="-flarium-ember"` →
   `uname -r` = `6.12.121-flarium-ember`. Shows in neofetch, dmesg,
   About screen, bug reports. Zero risk, pure identity.
2. **Built-in essentials.** Alpine modules almost everything
   (`EXT4_FS=m`, `NVME_CORE=m`, `VIRTIO=m`...), so boot depends on
   initramfs module-hunting. Building in ext4/Btrfs/F2FS/vfat/overlay/
   squashfs, NVMe, virtio (blk/net/gpu), xHCI USB means: smaller
   initramfs, same kernel boots bare metal *and* QEMU/FruitVM VMs,
   fewer "root device not found" failure modes.
3. **zram built-in + zstd default, PSI on.** Swap-on-RAM before modules
   load; real memory-pressure signals for a future Flarium task
   manager / oom handling. Matters on low-RAM machines and phones.
4. **Desktop preemption.** Keep `PREEMPT_DYNAMIC`, boot with
   `preempt=full` for lowest latency; flip back with a cmdline word if
   a workload hates it. No rebuild to experiment.

### Tier 2 — soon, each is a fragment + a test

5. **Boot logo.** Replace Tux with the Ember mark
   (`CONFIG_LOGO` + a PPM patch). Plymouth covers the pretty path;
   this covers early console and Plymouth-failed boots. Only source
   patch we'd carry, so it waits until the pipeline is proven.
6. **Trim for size/speed.** 3598 modules is a distro kernel: drivers
   for hardware nobody owns. A "flarium-lite" fragment can drop
   exotic staging/media/platform drivers. Careful: every dropped
   driver is a machine that won't boot. Trim by *profile* (VM image
   vs bare-metal image), never one-size. Build time drops a lot,
   which matters for CI minutes.
7. **Android ART apps.** Direction (Alyshia, 2026-12-12): Waydroid is
   study material, not the final answer; ART runs in userspace as
   `android-runtime.airp` and EmberKen carries the kernel bits
   (`config.d/40-android.config`). Binder/binderfs, memfd (ashmem is
   gone upstream; memfd replaced it), PSI, namespaces and seccomp
   were already in Alpine's base and are now asserted in CI so a
   base refresh can't drop them. The two real gaps are closed by the
   fragment: `CONFIG_SECURITY_SELINUX=y` (host boots **permissive**
   via `SECURITY_SELINUX_DEVELOP`, `selinux=0` escape hatch via
   `SECURITY_SELINUX_BOOTPARAM`, appended to Alpine's LSM list) and
   `CONFIG_DMABUF_HEAPS=y` + system heap for gralloc/SurfaceFlinger
   buffers (CMA heap waits for the mobile profile). Host enforcing
   mode is a later decision, once a host policy exists.
8. **Filesystems for install targets.** Btrfs (snapshots → the
   rollback story in `docs/update-system.md`), F2FS (flash/eMMC,
   phones), erofs (read-only system image, currently off), exFAT/NTFS3
   for Windows drives. All present as modules; Tier 1 builds the
   root-capable ones in.
9. **IOMMU / VFIO** for GPU passthrough in VMs, **KVM host** tuning.
   Niche, cheap to enable, modules stay modules.

### Tier 3 — deliberate, later

10. **Rust in kernel** (`CONFIG_RUST`). Needs matched rustc/bindgen/
    LLVM triplet. Nothing in FlairiumOS uses in-kernel Rust yet;
    enable when we write our first Rust driver, not before. Fragment
    is stubbed in `config.d/20-rust-ready.config`.
11. **Secure Boot signing.** Module signing already on (ephemeral CI
    key). Real Secure Boot = shim + our MOK key + signing vmlinuz,
    key custody is the hard part, not the config. Lockdown LSM is
    present (`FORCE_NONE`); forcing integrity waits for signing.
12. **Debug/tracing builds.** A second CI artifact with
    `DEBUG_INFO`, ftrace, lockdep for diagnosing hangs — never the
    shipped default. BTF is already on (eBPF tooling works).
13. **aarch64.** Same fragments, `ARCH=arm64` cross-build in the
    workflow matrix. Unlocks Pi / phone / AVF-guest images. Waits
    for the aarch64 image work.
14. **Scheduler experiments** (EEVDF is upstream default now; BORE/
    sched-ext patches exist). sched-ext (`CONFIG_SCHED_CLASS_EXT`,
    6.12+) lets us load a BPF scheduler for gaming latency *without*
    carrying patches — worth a look before any patchset.

## What NOT to touch

- **No patchsets** (Zen/XanMod/liquorix-style). Every patch is a
  rebase debt on every security bump. Fragments only; the one
  exception would be the boot logo.
- **No `=m` → `=y` spree** beyond Tier 1. Built-in GPU/WiFi drivers
  bloat vmlinuz and load firmware before rootfs exists. Modules +
  `linux-firmware` is the right shape.
- **Don't fork the version.** We track Alpine's LTS point releases.
  A kernel only we run is a kernel only we patch.
- **Don't remove the fallback.** Alpine prebuilt stays in the image
  as GRUB entry #2 permanently. Custom kernel earns default by
  booting on real hardware, repeatedly.

## How it's built

- **Base:** Alpine's exact config, committed as
  `base-alpine-lts.config` (refresh on version bump).
- **Fragments:** `config.d/*.config`, merged in filename order
  with the kernel's own `merge_config.sh`. One topic per file,
  comment the *why*. Fragments first; source patches only when a
  fragment can't express it, as commits on top of the upstream merge.
- **Source:** full Linux tree in this repo (EmberKen fork), imported
  from the upstream tag in `VERSION` (squashed import, tree
  identical). Track 6.12.y stable: import each new release tree,
  merge it, bump `VERSION`, never float on "latest".
- **CI:** `.github/workflows/build-kernel.yml` — triggers on
  main pushes + manual dispatch, builds in-repo source, ccache, artifact =
  `vmlinuz-<ver>-flarium-ember` + modules tarball + final `.config` +
  `SHA256SUMS`, 30-day retention. Full build on a GitHub runner is
  roughly 20–45 min cold, much less with ccache.
- **Packaging later:** kernel as an `.airp` (`kernel-flarium`
  package) so `flarium-update` can deliver it and AirCake ownership
  tracks `/boot/vmlinuz-flarium` + modules. Needs AirCake system-path
  support (see `docs/replacing-apk.md` Phase 1); artifact tarball
  until then.

## Security update cadence

The deal we sign by building our own: **when Alpine bumps linux-lts,
we bump within days.** Mechanically: update `VERSION`, refresh
`base-alpine-lts.config` from the new rootfs, push — CI builds, we
boot-test, image picks it up. LTS point releases are mostly CVE +
regression fixes; skipping them is how custom kernels become
liabilities. If we ever can't keep cadence, the fallback kernel is
already the default and nothing breaks — that's the point of Tier 0
being "prebuilt stays".

## Boot integration (next step, not done)

1. Image build copies custom `vmlinuz` + modules in *alongside*
   Alpine's; GRUB gets "FlairiumOS (Flarium kernel)" + "FlairiumOS
   (Alpine kernel, fallback)".
2. `mkinitfs` features list must match built-ins (fewer modules to
   pack once Tier 1 lands).
3. Only after bare-metal boots on Alyshia's hardware does the custom
   entry become GRUB default.
