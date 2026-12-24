# EmberKen profiles: one base, cut per device, AirCake on demand

EmberKen is the base kernel for **all** future OpenFiddles OSes —
desktop, Mobile, camera OS, TV OS, and whatever comes next. That
vision decides how trimming works:

1. **The base stays full.** The source tree in this repo is complete
   upstream Linux. Nothing is deleted from the repo to make a build
   smaller; a driver we cut today is still here tomorrow.
2. **Cut per profile, not from the base.** Each device class builds
   with its own config fragment on top of the common fragments, so a
   camera kernel doesn't carry TV tuners and a TV kernel doesn't
   carry desktop RAID drivers.
3. **AirCake delivers the rest on demand.** Extra kernel modules and
   drivers ship as AirCake packages, built from this same source for
   the exact running kernel, and install when hardware shows up —
   plug in something weird, AirCake fetches its module. That is why
   flashing a TV requires network: the flashed base is tiny, then
   AirCake pulls the TV profile, drivers, and apps for that exact
   hardware. Small images, nothing lost forever.

Honest mechanics: a module that is configured out of a profile build
does not exist until something builds it. On-demand modules are
therefore separate AirCake package builds from this source (same
`VERSION` pin, same config), not magic — the package repo carries
them, the kernel build here stays lean.

## Fragment layout

Merged in filename order by the workflow (`merge_config.sh`):

| Fragment | Applies to | What |
| --- | --- | --- |
| `config.d/00-branding.config` | all | `-flarium-ember` identity |
| `config.d/10-desktop.config` | all (for now) | boot shape, zram, built-in storage/virtio |
| `config.d/20-rust-ready.config` | all | Rust-in-kernel for the syscall personality layer |
| `config.d/25-windows-nt.config` | x86_64 | Windows NT kernel layer (`CONFIG_EMBER_NT`) |
| `config.d/26-android-art.config` | all | ART kernel pieces: DMA-BUF heaps + udmabuf (binder already in base; SELinux still an honest gap) |
| `config.d/27-controllers.config` | all | any-controller built in: USB/HID/xpad/PlayStation/Nintendo/Steam + evdev/joydev/uinput (Bluetooth pads still need the BT module stack) |
| `config.d/28-radios.config` | all | radio switches built in: rfkill + airplane key + cfg80211, so a blocked radio is visible/unblockable at installer/login (Wi-Fi drivers, mac80211 and BT stay modules) |
| `config.d/29-self-describing.config` | all | self-describing kernel: `IKCONFIG`/`IKCONFIG_PROC`/`IKHEADERS` built in, so `/proc/config.gz` + `/sys/kernel/kheaders.tar.xz` exist from first boot and AirCake can verify exact-kernel module builds (config+headers size paid on purpose; a too-small profile cuts it in its own fragment) |
| `config.d/30-trim-common.config` | all | dead for **every** profile (below) |
| `config.d/31-erofs-livecd.config` | all | EROFS built in: compressed read-only payload filesystem for the LiveCD/BootCD and file-backed `.airp` payload mounts, LZ4 + microLZMA (DEFLATE/ZSTD decoders stay off while upstream marks them experimental; squashfs stays as fallback) |
| `config.d/32-sched-ext.config` | all | sched-ext (`SCHED_CLASS_EXT`) built in: swappable BPF CPU scheduling policies for gaming latency on little hardware; inert until a policy loads (stock scheduler otherwise), policies ship later as AirCake `.airp` packages, not in the kernel |
| `config.d/33-root-storage.config` | all | root storage built in: SCSI disk + USB storage/UAS + libata/AHCI + MMC/SDHCI (PCI+ACPI), so a LiveCD stick, SD card or SATA disk root mounts without initramfs module hunting (legacy PATA and SoC MMC hosts stay modules/profile cuts) |
| `config.d/34-nvme-root.config` | all | NVMe root built in: `BLK_DEV_NVME` (the PCIe driver, not just `NVME_CORE` from 10-desktop), so an NVMe SSD root mounts without initramfs module hunting (NVMe-oF/target stay modules, Apple ANS2 is profile work) |
| `config.d/35-power-early.config` | all | power early: ACPI AC/battery/button/thermal/fan + WMI/video built in, so the installer can warn on battery, Settings' charge limit finds its knob, and lid/brightness keys work at login (vendor laptop extras, HWMON sensors and platform-profile stay modules/AirCake) |
| `config.d/36-trackpad-early.config` | all | trackpad early: I2C-HID (ACPI + OF) + HID multitouch + PS/2 mouse built in, so a laptop's own trackpad works at installer/login/LiveCD, not just a plugged-in USB mouse (vendor Elan/Synaptics I2C drivers and per-SoC Intel pinctrl stay modules/profile work) |
| `config.d/37-wired-early.config` | all | wired early: Intel e1000e + Realtek r8169 + USB CDC/ASIX/RTL8152 Ethernet built in, so the small setup ISO can download over a cable at installer/LiveCD time without module hunting (server/10G NICs and Wi-Fi drivers stay modules/AirCake) |
| `config.d/38-sound-early.config` | all | sound early: ALSA core + USB audio built in, so Flamer boot/login sounds and installer audio work on a USB headset/dongle/speaker from first boot (HD Audio codecs/DSP firmware and SoC audio stay modules/AirCake; built-in speakers not promised) |
| `config.d/39-bluetooth-early.config` | all | bluetooth early: BT core + USB/UART HCI + HIDP + UHID built in, so a Bluetooth keyboard/pad/remote can pair at installer/login/LiveCD (closes the gap named in 27/28; RFCOMM/BNEP/SDIO stay modules, radio firmware + BlueZ still required, pairing not promised without them) |
| `config.d/40-webcam-early.config` | all | webcam early: V4L2 core + videobuf2 + USB Video Class built in, so a UVC webcam exists at installer/first-login/LiveCD (GSPCA legacy cams and MIPI/IPU internal cameras stay modules/AirCake; userspace camera stack still required) |
| `config.d/41-rescue-fs-early.config` | all | rescue filesystems built in: exFAT + NTFS3 + ISO9660 + UDF, so the installer/LiveCD can read big USB sticks/SDXC cards, a Windows alongside partition, and install/recovery discs without module hunting (HFSPLUS/XFS and network filesystems stay modules/AirCake; NTFS write stays an installer policy choice, hibernated Windows volumes still refused/read-only) |
| `config.d/42-printer-early.config` | all | printer early: USB printer class (`USB_PRINTER`/usblp) built in, so a plugged-in USB printer exists at installer/first-login/LiveCD (parallel-port printing stays cut with PARPORT in 30-trim; network/IPP printing and the print queue are userspace/CUPS, still required) |
| `config.d/43-usb-serial-early.config` | all | usb serial early: CDC-ACM + usbserial core + CH341/CP210X/FTDI/PL2303 bridges built in, so a maker board / USB-UART dongle tty exists at installer/first-login/LiveCD (niche serial drivers stay modules/AirCake; USB_SERIAL_CONSOLE stays a boot/profile choice; userspace terminal/flasher + permissions still required) |
| `config.d/44-pen-tablet-early.config` | all | pen tablet early: Wacom Intuos/Graphire + UC-Logic/Huion built in, so a drawing tablet's pen (pressure/tilt on evdev) works at installer/first-login/LiveCD on the already-built-in HID/USB-HID/multitouch stack (signature pads + serial digitizers stay modules/AirCake; screen mapping/buttons/palm-rejection are userspace libinput/Plasma, BT Wacom still needs firmware + BlueZ) |
| `config.d/45-watchdog-early.config` | all | watchdog early: Intel TCO + AMD SP5100 + 6300ESB + IT87/W83627 Super I/O + software watchdog built in (plus `MFD_INTEL_PMC_BXT`, without which ITCO is capped at module), so `/dev/watchdog` exists at installer/first-boot/LiveCD on the already-built-in watchdog core and firmware-armed watchdogs are handled (board-specific/IPMI/ARM watchdogs stay modules/AirCake; `WATCHDOG_NOWAYOUT` stays off so the owner can disarm; userspace still has to pet it — init/installer daemon required before a hang resets the box) |
| `config.d/46-tpm-early.config` | all | TPM early: TPM core + TIS (1.2/2.0 FIFO) + CRB (2.0) + hwrng core built in, so `/dev/tpm0`/`/dev/tpmrm0` exist at installer/first-boot/LiveCD when disk-encryption choices are made and the firmware event log is readable (hwrng flipped too or `HW_RANDOM_TPM` would silently drop; SPI/I2C TPMs and vTPM proxy stay modules/AirCake, `TCG_TPM2_HMAC` stays off; sealing/enrolment is userspace and must always leave an owner passphrase/recovery path — TPM unlock is convenience, never the only key) |
| `config.d/47-efi-vars-early.config` | all | EFI variables early: efivarfs built in, so `/sys/firmware/efi/efivars` can mount at installer/LiveCD/first-boot and SecureBoot state + BootOrder can be read (and the FlairiumOS boot entry created) before module loading is proven, beside the already-built-in `EFI_ESRT` firmware table (`EFI_CAPSULE_LOADER` stays off — firmware-write door is an owner/fwupd choice; pstore-in-NVRAM stays a module; nothing writes variables or enrols keys, userspace must ask the owner; legacy/U-Boot boots simply have no variables) |
| `config.d/profiles/<name>.config` | one profile | per-device cuts; stubs today |

Profile fragments are **not** merged by the current workflow — the
glob is `config.d/*.config`, and `profiles/` sits below it on
purpose. They become real when the workflow grows a profile matrix
(desktop first, since FlairiumOS desktop is the proving ground).

## Common trim (`30-trim-common.config`)

Only what no profile can plausibly need, each justified in the
fragment itself:

- **Dead networking:** ISDN, ATM, FDDI, Phonet, InfiniBand/RDMA
  (datacenter fabric; Ethernet + WiFi cover every profile).
- **Dead buses:** PCMCIA/CardBus, parallel port, FireWire (old
  camcorders become an AirCake on-demand module if ever needed).
- **Filesystems nobody installs on:** ReiserFS, JFS, NILFS2,
  GFS2/OCFS2/Ceph/OrangeFS/Coda (clustered), HFS/EFS/OMFS/HPFS/
  SysV/UFS/Minix/ROMFS (museum), old NTFS (NTFS3 kept), ext2/ext3
  drivers (ext4 mounts them).
- **Debug weight:** `DEBUG_DEVRES`. `DEBUG_INFO`/BTF deliberately
  kept — BTF powers eBPF CO-RE and the future sched-ext scheduler;
  revisit at a dev/release split.

Kept on purpose: WiFi, GPU/DRM, audio, NVMe, USB, virtio, binder
(Waydroid), ext4/Btrfs/F2FS, touchscreen, Bluetooth, game
controllers, media/camera (camera + TV), IIO sensors, NFC, CAN.

Size of the cut, measured against `base-alpine-lts.config`
(3,598 modules): the killed roots cover **72 modules + 25 built-in
symbols** as an upper bound; dependent symbols drop at
`olddefconfig` in the Actions build. Modest on purpose — the big
wins are per-profile (a camera build sheds most of the tree), and
every common cut must be safe for hardware we haven't met yet.

## Profiles

- **desktop** — FlairiumOS Full/Light. Keeps webcam, KVM host,
  printers, controllers. Cuts TV/radio tuners; server RAID/NIC
  trimming measured before it lands.
- **mobile** — Plasma Mobile. Keeps touchscreen, sensors, NFC,
  binder, F2FS, USB gadget. Cuts wired-Ethernet vendor tree, PATA,
  RAID, tuners (after a real-hardware boot test).
- **camera** — smallest EmberKen: sensors, WiFi, SD/eMMC, preview
  GPU, gyro. Proves the model.
- **tv** — DVB tuner where present, HDMI-CEC, media decode,
  Bluetooth remote. Network required at flash/first boot by design
  (AirCake pulls the rest).

## Workflow matrix (planned, not yet)

`the per-arch workflows (`emberken-{x86_64,arm64,arm,riscv64}.yml`
calling reusable `emberken-build-arch.yml`) build every arch
simultaneously today, and `emberken-release.yml` publishes one
release per commit. The next axis is `profile` —
`arch × profile`, merging `config.d/profiles/<profile>.config`
after the common fragments, artifact named
`emberken-kernel-<version>-<profile>-<arch>`. Desktop lands first;
mobile/camera/TV join with their aarch64 image work. Until then the
profile fragments are reviewed stubs, and the fallback rule is
unchanged: Alpine's prebuilt kernel stays the second GRUB entry
until EmberKen boots on real hardware.
