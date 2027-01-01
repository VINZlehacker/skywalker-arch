# DISCLAIMER
**This project is still under development**

# Install in dualboot
Run the following command as root:
```bash
(bsdtar -xpmvf <path to rootfs.tar.gz> -C / || true) && arch-install
```
And now, it's installed in dualboot, see [Usage](#usage) to learn how to use it.

# Install in eMMC by replacing ChromeOS
First, install it in dualboot with the instructions above, then, execute this command as root in ChromeOS:
```bash
arch-boot
```
The Chromebook will imediately reboot on arch, then, after logging in, run as root in arch:
```bash
chromeos-uninstall
```
And now, it's installed in eMMC without ChromeOS.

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

## Always reboot on arch until further notice
Run the following command as root:
```bash
arch-boot-ufn
```
To reboot on ChromeOS after that, just run the following command as root in arch:
```bash
chromeos-boot
```

## Uninstall Arch
Run the following command as root:
```bash
arch-uninstall
```

## Uninstall ChromeOS
Run the following command as root in arch:
```bash
chromeos-uninstall
```
Please notice that if you do that, you will have to use a recovery USB stick if you want to reinstall it.

# Uninstall
See [Uninstall Arch](#uninstall-arch)

## Set the wifi region
In arch, uncomment your country in `/etc/conf.d/wireless-regdom`, then reboot. For example, for France:
```bash
WIRELESS_REGDOM="FR"
```

# Compatibility
- Has only been tested on `TARKIN_FUTR` boards. May not work perfectly with other skywalker boards. If you have an issue with another skywalker board, feel free to open an issue.
- Compatible with the wifi and the bluetooth (tested with a Bluetooth LE mouse)
- Graphic acceleration: OpenGL3.1, no Vulkan
- Integrated keyboard and mousepad are compatible
- Sound: internal speaker and internal microphone. The headphone jack and HDMI / USB-C audio are configured but have not been tested
- HDMI output, limited to a 300 MHz pixel clock by the driver (3440x1440 works at 50 Hz, not at 60 Hz)

# Known issues
- You can't enter chroot if you have never be connected to the internet since last reboot
- Screen's backlight is disabled after the computer exit sleep mode

# Desktop manager
KDE is installed by default but you're free to use arch-exec to install something else.

# IA
I hate vibecoding more than windows, so please, don't use AI to do forks, PR or anything involving my project. And before do a fork or something like that, please open an issue or ping me on discord before to ask me to implement the functionality.
