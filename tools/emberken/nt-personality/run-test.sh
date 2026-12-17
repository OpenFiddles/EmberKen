#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0
#
# Real QEMU boot test for the EmberKen NT syscall personality (issue #1).
#
# It builds a tiny real PE32+ test program (pe_builder.rs) and a static
# Linux loader (loader.rs), puts both in a busybox initramfs, boots the
# EmberKen kernel in QEMU and checks:
#   * normal Linux boot and a working shell (busybox),
#   * the NT loader switching to the NT personality,
#   * the PE's NtWriteFile output on the serial console,
#   * the PE's exit code 42 from NtTerminateProcess,
#   * an unimplemented NT service returns STATUS_NOT_IMPLEMENTED (the PE
#     exits 9 if not).
#
# Environment:
#   KERNEL=...     path to the built bzImage (required)
#   QEMU=...       qemu-system-x86_64 binary (default: from PATH)
#   BUSYBOX=...    static busybox binary (default: from PATH or sysroot)
#   RUSTC=...      rustc binary (default: rustc)
#   OUT=...        output directory for the initramfs/log (default: ./out)
#   BOOT_TIMEOUT=  seconds to wait for the boot (default: 240)
#
# Exits non-zero unless every check passes. The full serial log is printed.

set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="${OUT:-$PWD/out}"
KERNEL="${KERNEL:?set KERNEL to the built bzImage}"
QEMU="${QEMU:-qemu-system-x86_64}"
BUSYBOX="${BUSYBOX:-$(command -v busybox || true)}"
if [ -z "$BUSYBOX" ] && [ -n "${SYSROOT:-}" ]; then
    BUSYBOX="$SYSROOT/usr/bin/busybox"
fi
if [ -z "$BUSYBOX" ] || [ ! -x "$BUSYBOX" ]; then
    echo "run-test: need a static busybox (set BUSYBOX=...)" >&2
    exit 2
fi
RUSTC="${RUSTC:-rustc}"
QEMU_DATA="${QEMU_DATA:-/usr/share/qemu}"
CPIO="${CPIO:-cpio}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-240}"

mkdir -p "$OUT"
ROOT="$OUT/initramfs"
rm -rf "$ROOT"
mkdir -p "$ROOT/bin" "$ROOT/proc" "$ROOT/sys" "$ROOT/dev"

echo "== building PE test program and Linux loader"
"$RUSTC" -O "$HERE/pe_builder.rs" -o "$OUT/pe_builder"
"$OUT/pe_builder" "$OUT/hello.exe"
"$RUSTC" --edition=2021 -O -C panic=abort -C relocation-model=static \
    -C link-arg=-nostdlib -C link-arg=-static -C link-arg=-no-pie \
    "$HERE/loader.rs" -o "$OUT/nt-loader"

cp "$OUT/hello.exe" "$ROOT/hello.exe"
cp "$OUT/nt-loader" "$ROOT/nt-loader"
cp "$BUSYBOX" "$ROOT/bin/busybox"
chmod 0755 "$ROOT/nt-loader" "$ROOT/bin/busybox"

cat > "$ROOT/init" <<'EOF'
#!/bin/busybox sh
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev 2>/dev/null || true
echo "EMBERKEN-LINUX-BOOT-OK"
echo "EMBERKEN-LINUX-UNAME=$(uname -r)"
echo "EMBERKEN-LINUX-SHELL=$(echo shell-pipeline-ok | sed s/shell-pipeline-ok/LINUX-SHELL-OK/)"
echo "EMBERKEN-NT-BEGIN"
/nt-loader /hello.exe
rc=$?
echo "EMBERKEN-NT-EXIT=$rc"
echo "EMBERKEN-NT-END"
poweroff -f
EOF
chmod 0755 "$ROOT/init"

echo "== building initramfs"
( cd "$ROOT" && find . | "$CPIO" -o -H newc 2>/dev/null | gzip -9 ) > "$OUT/initramfs.cpio.gz"

echo "== booting $KERNEL in QEMU"
LOG="$OUT/qemu-serial.log"
rm -f "$LOG"
set +e
timeout "$BOOT_TIMEOUT" "$QEMU" \
    -machine pc -accel tcg -m 1024 -smp 2 -no-reboot \
    -kernel "$KERNEL" -initrd "$OUT/initramfs.cpio.gz" \
    -L "$QEMU_DATA" \
    -append "console=ttyS0,115200 panic=-1 loglevel=4" \
    -nographic -monitor none -serial stdio \
    > "$LOG" 2>&1
QEMU_RC=$?
set -e

echo "== serial log =="
cat "$LOG"
echo "== end serial log (qemu exit $QEMU_RC) =="

FAIL=0
check() {
    if grep -qF -- "$1" "$LOG"; then
        echo "PASS: $1"
    else
        echo "FAIL: missing: $1"
        FAIL=1
    fi
}

check "EMBERKEN-LINUX-BOOT-OK"
check "EMBERKEN-LINUX-UNAME=6.12.121-flarium-ember"
check "EMBERKEN-LINUX-SHELL=LINUX-SHELL-OK"
check "Hello from a real Windows PE on EmberKen!"
check "EMBERKEN-NT-EXIT=42"
check "EMBERKEN-NT-END"

if [ "$FAIL" -ne 0 ]; then
    echo "run-test: FAILED"
    exit 1
fi
echo "run-test: PASSED (NT PE printed its string and exited 42 on a real EmberKen QEMU boot)"
