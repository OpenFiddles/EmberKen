#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0
#
# Run the Linux, Android Binderfs, Windows NT, and macOS/Darling smoke tests
# against one built EmberKen kernel in QEMU.

set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
COMPAT_SUITE=1 exec bash "$HERE/../nt-personality/run-test.sh" "$@"
