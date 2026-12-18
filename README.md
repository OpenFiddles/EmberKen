<p align="center"><img src="assets/logo/ember-logo-256.png" width="160" alt="EmberKen logo — flame with a glowing ember-gem E, Alyshia design"></p>

# EmberKen 🔥🐧

**EmberKen is the kernel for [FlairiumOS](https://gitlab.com/openfiddles/FlairiumOS)**
(release name: **Ember**), an [OpenFiddles](https://github.com/OpenFiddles) project.
EmberKen is just the kernel — the OS itself lives in the separate
FlairiumOS project, which ships Alpine's prebuilt kernel and will
consume EmberKen's artifact once it proves itself on real hardware.

EmberKen is a fork of the Linux kernel: the full upstream LTS source
tree lives in this repository (imported from Linux **6.12.121**,
upstream commit `9d1a0a88d90a`; tree identical to upstream,
full upstream history not carried), built with Alpine Linux's
`linux-lts` configuration plus a small set of Flarium config
fragments — identity, boot shape, and desktop tuning. Source
patches, when a fragment can't express a change, land as ordinary
commits on top of the upstream merge, so `git log` shows exactly
what EmberKen changes versus upstream.

- **Pinned version:** Linux **6.12.121** (matches Alpine 3.22
  `linux-lts` in the FlairiumOS rootfs), `LOCALVERSION=-flarium-ember`,
  so `uname -r` reads `6.12.121-flarium-ember`. See [`VERSION`](VERSION).
- **Base config:** [`base-alpine-lts.config`](base-alpine-lts.config) —
  Alpine's `linux-lts` config, already a good desktop config
  (1000 Hz, dynamic preemption, zswap, MGLRU, binder/Waydroid-ready).
- **Our fragments:** [`config.d/`](config.d/) — merged over the base in
  filename order. One topic per file; comments say *why*, not just
  *what*. This is the whole customization surface.
- **Rationale & menu:** [`docs/custom-kernel.md`](docs/custom-kernel.md) —
  what we customize, what we deliberately don't, and the update cadence.
- **Profiles & trimming:** [`docs/kernel-profiles.md`](docs/kernel-profiles.md) —
  EmberKen is the base for every future OpenFiddles OS (desktop,
  Mobile, camera, TV); the base stays full, cuts are per profile,
  and AirCake delivers extra modules on demand.
- **Userland compatibility:** [`docs/userland-compatibility.md`](docs/userland-compatibility.md) —
  current Android, Windows, and macOS/Darling support boundaries and
  the QEMU smoke-test coverage.

## Building

GitHub Actions builds it — no local kernel compile needed:

- Push a change to `main` (kernel source, `VERSION`, `config.d/**`,
  or `base-alpine-lts.config`), or run an arch by hand:
  GitHub repo → **Actions → "Build EmberKen <arch>" → Run workflow**.
- Four per-arch workflows (`emberken-x86_64.yml`, `emberken-arm64.yml`,
  `emberken-arm.yml`, `emberken-riscv64.yml`) share identical triggers
  and call the reusable `emberken-build-arch.yml`, so **all archs
  build simultaneously** as independent runs (one failing never
  cancels the others), each with its own ccache. x86_64 uses Alpine's
  base config; other archs start from upstream defconfig; all merge
  the same `config.d/` fragments. arm and riscv64 are **experimental**
  until they boot on real hardware.
- `emberken-release.yml` collects every arch artifact for the commit
  and publishes **one GitHub Release**: a pre-release
  (`ember-<version>-<sha>`) on `main`, a full release on `v*` tags,
  with per-arch status in the notes. Assets are arch-suffixed
  (`vmlinuz-6.12.121-flarium-ember-<arch>`, modules, config, dtbs
  where applicable); x86_64 also ships the legacy unsuffixed names
  FlairiumOS pins, and legacy `SHA256SUMS` stays x86_64-only while
  `SHA256SUMS-all` covers every arch.

Source of truth is **GitLab** (`openfiddles/EmberKen`); **GitHub**
(`OpenFiddles/EmberKen`) is the push mirror where Actions runs.

## Tracking upstream

EmberKen tracks the upstream **6.12.y stable** series. When a new
6.12.y release lands (or Alpine bumps `linux-lts`), import the new
upstream release tree as a squashed commit, merge it into `main`,
resolve any conflicts with our commits, bump `VERSION`, and push —
GitLab first, mirror carries it to GitHub. Never float on "latest"; every build names its exact
upstream base in `VERSION`.

## Fallback rule

The FlairiumOS image always keeps Alpine's prebuilt `linux-lts` kernel
as a second GRUB entry. EmberKen is opt-in until it has earned
default by booting on real hardware. When Alpine bumps `linux-lts`,
we bump the pin within days — that's the price of our own kernel;
the fallback makes skipping safe, not silent.

## License

The Linux kernel is **GPL-2.0** (see [`LICENSE`](LICENSE)); EmberKen's
build artifacts are GPL-2.0 kernel binaries. Our own fragments, docs,
and workflow in this repo are MIT. Either way, per the **OpenFiddles
promise**: open and free — a service may be paid-only, but the code
always stays public.

## Branding

Solid Ember identity: `6.12.121-flarium-ember`, default hostname
`flarium`, EmberKen panic banner. No liquid glass. The boot logo is
on hold — Alyshia is designing it herself; the config hook in
[`config.d/00-branding.config`](config.d/00-branding.config) is ready
for her art (224-color PPM at
`drivers/video/logo/logo_linux_clut224.ppm`).
