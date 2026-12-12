# EmberKen 🔥🐧

**EmberKen is the kernel for [FlairiumOS](https://gitlab.com/openfiddles/FlairiumOS)**
(release name: **Ember**), an [OpenFiddles](https://github.com/OpenFiddles) project.
EmberKen is just the kernel — the OS itself lives in the separate
FlairiumOS project, which ships Alpine's prebuilt kernel and will
consume EmberKen's artifact once it proves itself on real hardware.

It is not a fork of Linux. It is a pinned upstream LTS kernel, built
with Alpine Linux's `linux-lts` configuration plus a small set of
Flarium config fragments — identity, boot shape, and desktop tuning,
with no carried source patches unless a fragment can't express it.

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

## Building

GitHub Actions builds it — no local kernel compile needed:

- Push a change to `VERSION`, `config.d/**`, or
  `base-alpine-lts.config` on `main`, or run it by hand:
  GitHub repo → **Actions → "Build EmberKen kernel" → Run workflow**.
- The workflow fetches the pinned tarball from kernel.org, verifies
  its SHA-256 against `VERSION` (fails closed on mismatch), merges
  the fragments with the kernel's own `merge_config.sh`, builds
  `bzImage` + modules with ccache, and uploads an artifact:
  `vmlinuz-6.12.121-flarium-ember`, modules tarball, final `.config`,
  and `SHA256SUMS` (30-day retention).

Source of truth is **GitLab** (`openfiddles/EmberKen`); **GitHub**
(`OpenFiddles/EmberKen`) is the push mirror where Actions runs.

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
