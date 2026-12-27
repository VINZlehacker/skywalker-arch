# DISCLAIMER
**This project is still under development**

# Install
Run the following command as root:
```bash
bsdtar -xpvf <path to rootfs.tar.gz> -C / && arch-install
```

# Usage
## Enter arch in chroot
Run the following command as root:
```bash
arch-exec
```

## Execute a command in arch in chroot
Run the following command as root:
```bash
arch-exec <command>
```

## Reboot on arch
Run the following command as root:
```bash
arch-boot
```

# Uninstall
Run the following command as root:
```bash
rm -rf /mnt/stateful_partition/arch
```

# Compatibility
- Compatible with the wifi and bluetooth of the skywalker board
- Graphic acceleration: OpenGL3.1, no Vulkan
- Integrated keyboard and mousepad are compatible
- Sound don't work

# Known issues
- You can't enter chroot if you have never be connected to the internet since last reboot
- Kernel panics on 50% of boots. If a minute after you entered arch-boot the screen is still black, just force reboot and retry
- Screen's backlight is disabled after the computer exit sleep mode
