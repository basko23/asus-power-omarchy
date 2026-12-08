#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-only
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
kernel=$(uname -r)
build=()
if [[ $(</proc/version) == *clang* ]]; then
  command -v clang >/dev/null
  build+=(LLVM=1)
fi

make KDIR="/usr/lib/modules/$kernel/build" "${build[@]}"
sudo install -Dm644 asus_smu.ko "/usr/lib/modules/$kernel/updates/asus_smu.ko"
sudo depmod "$kernel"
sudo modprobe asus_smu
printf 'asus_smu\n' | sudo tee /etc/modules-load.d/asus-power-omarchy.conf >/dev/null
sudo install -Dm644 /dev/null /etc/asus-power-omarchy/smu
