#!/bin/bash
set -Eeuo pipefail
error() {
	echo "build failed"
}
trap error ERR
rm -rf build
mkdir build

# Chromeos's stateful unlock
cd cros-stateful-unlock
cargo build --release
cp target/release/cros-stateful-unlock ../build/cros-stateful-unlock
cd ..

# Sysroot
cp -r sysroot build/sysroot
mkdir -p build/sysroot/usr/local/bin
cp build/cros-stateful-unlock build/sysroot/usr/local/bin/cros-stateful-unlock
cd build/sysroot
tar --owner root --group root -czvf ../sysroot.tar.gz .
cd ../..

# Kernel
cd kernel
INITCPIO_OVERLAY="$(pwd)/../build/sysroot" makepkg -sf "$@"
cp linux-aarch64*.pkg.tar.xz ../build/linux-aarch64.pkg.tar.xz
cd ..

# Rootfs
cp -r rootfs build/rootfs
mkdir -p build/rootfs/usr/local/arch
cp build/sysroot.tar.gz build/rootfs/usr/local/arch/sysroot.tar.gz
cp build/linux-aarch64.pkg.tar.xz build/rootfs/usr/local/arch/linux-aarch64.pkg.tar.xz
cd build/rootfs
tar --owner root --group root -czvf ../rootfs.tar.gz .
cd ../..
