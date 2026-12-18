#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0
#
# Boot an arm64 EmberKen kernel in QEMU and smoke-test Android Binder support.

set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$HERE/../../.." && pwd)"
OUT="${OUT:-$PWD/out-arm64-android}"
KERNEL="${KERNEL:?set KERNEL to the built arm64 Image}"
QEMU="${QEMU:-qemu-system-aarch64}"
BUSYBOX="${BUSYBOX:-$(command -v busybox || true)}"
QEMU_DATA="${QEMU_DATA:-/usr/share/qemu}"
CPIO="${CPIO:-cpio}"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-480}"

if [ -z "$BUSYBOX" ] || [ ! -x "$BUSYBOX" ]; then
    echo "arm64-android-test: need a static busybox (set BUSYBOX=...)" >&2
    exit 2
fi
if [ ! -f "$KERNEL" ]; then
    echo "arm64-android-test: missing kernel image $KERNEL" >&2
    exit 2
fi

. "$REPO_ROOT/VERSION"
EXPECTED_UNAME="${KERNEL_VERSION}${LOCALVERSION}"

mkdir -p "$OUT"
ROOT="$OUT/initramfs"
rm -rf "$ROOT"
mkdir -p "$ROOT/bin" "$ROOT/proc" "$ROOT/sys" "$ROOT/dev" "$ROOT/tmp"

mkdir -p "$OUT/binderfs-build"
make -C "$HERE/../../testing/selftests/filesystems/binderfs" \
    OUTPUT="$OUT/binderfs-build/" LDFLAGS=-static

cp "$BUSYBOX" "$ROOT/bin/busybox"
cp "$OUT/binderfs-build/binderfs_test" "$ROOT/binderfs_test"
chmod 0755 "$ROOT/bin/busybox" "$ROOT/binderfs_test"

cat > "$ROOT/init" <<'EOF'
#!/bin/busybox sh
set -eu
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev 2>/dev/null || true
echo "EMBERKEN-ARM64-LINUX-BOOT-OK"
echo "EMBERKEN-ARM64-LINUX-UNAME=$(uname -r)"
echo "EMBERKEN-ARM64-LINUX-SHELL=$(echo shell-pipeline-ok | sed s/shell-pipeline-ok/LINUX-SHELL-OK/)"
for device in /dev/binder /dev/hwbinder /dev/vndbinder; do
    if [ ! -c "$device" ]; then
        echo "missing Android Binder character device: $device" >&2
        exit 1
    fi
done
echo "EMBERKEN-ARM64-ANDROID-BINDER-DEVICES=PASS"
/binderfs_test
echo "EMBERKEN-ARM64-ANDROID-BINDERFS=PASS"
poweroff -f
EOF
chmod 0755 "$ROOT/init"

( cd "$ROOT" && find . | "$CPIO" -o -H newc 2>/dev/null | gzip -9 ) \
    > "$OUT/initramfs.cpio.gz"

LOG="$OUT/qemu-serial.log"
rm -f "$LOG"
set +e
timeout "$BOOT_TIMEOUT" "$QEMU" \
    -machine virt -cpu max -accel tcg -m 1024 -smp 2 -no-reboot \
    -kernel "$KERNEL" -initrd "$OUT/initramfs.cpio.gz" \
    -L "$QEMU_DATA" \
    -append "console=ttyAMA0,115200 panic=-1 loglevel=4" \
    -nographic -monitor none -serial stdio \
    > "$LOG" 2>&1
QEMU_RC=$?
set -e

cat "$LOG"
echo "QEMU exited with status $QEMU_RC"

FAIL=0
check() {
    if grep -qF -- "$1" "$LOG"; then
        echo "PASS: $1"
    else
        echo "FAIL: missing: $1"
        FAIL=1
    fi
}

check "EMBERKEN-ARM64-LINUX-BOOT-OK"
check "EMBERKEN-ARM64-LINUX-UNAME=$EXPECTED_UNAME"
check "EMBERKEN-ARM64-LINUX-SHELL=LINUX-SHELL-OK"
check "EMBERKEN-ARM64-ANDROID-BINDER-DEVICES=PASS"
check "EMBERKEN-ARM64-ANDROID-BINDERFS=PASS"

if [ "$FAIL" -ne 0 ]; then
    echo "arm64-android-test: FAILED"
    exit 1
fi
echo "arm64-android-test: PASSED"
