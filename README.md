# mcumgr-client

This is a Rust program to run mcumgr commands, used for example for Zephyr, for uploading firmware updates from a PC to an embedded device. It is a faster alternative to [the mcumgr Go program](https://github.com/apache/mynewt-mcumgr-cli).

## Download

Released builds for x86-64 Windows, Linux, and MacOS are [here](https://github.com/vouch-opensource/mcumgr-client/releases).

### Quick Install (Linux)

```bash
# Download and extract
wget https://github.com/vouch-opensource/mcumgr-client/releases/latest/download/mcumgr-client-linux-x86.zip
wget -O - https://github.com/vouch-opensource/mcumgr-client/releases/latest/download/mcumgr-client-linux-x86.zip.sha256sum | sha256sum --check
unzip mcumgr-client-linux-x86.zip
cd mcumgr-client-linux-x86

# Make executable
chmod +x mcumgr-client

# Optional: Install to system path
sudo cp mcumgr-client /usr/local/bin/
```

**Note:** The Linux release uses statically-linked binaries (musl) that work across different distributions without dependencies.

### Linux Permissions

To access serial and I2C devices, add your user to the required groups:

```bash
# For serial ports (/dev/ttyUSB*, /dev/ttyACM*)
sudo usermod -a -G dialout $USER

# For I2C devices (/dev/i2c-*)
sudo usermod -a -G i2c $USER

# Log out and back in for changes to take effect
# Or run: newgrp dialout && newgrp i2c
```

Verify your groups: `groups` or `id`

Without these permissions, you'll get "Permission denied" errors when accessing devices.

## Build Dependencies

Install Rust:

Recommended is with [rustup](https://www.rust-lang.org/tools/install), because then it is easy to keep it up to date.

## Build
Change to this directory and build it:
```
cargo build --release
```
Without `--release`, it builds in debug mode.

### Testing Local Build on Another Machine

**Option 1: Copy compiled binary**
```bash
# On build machine - create portable package
cd /path/to/mcumgr-client
tar -czf mcumgr-client-local.tar.gz -C target/release mcumgr-client README.md

# Transfer to other machine (via scp, USB, etc.)
scp mcumgr-client-local.tar.gz user@other-machine:~

# On other machine
tar -xzf mcumgr-client-local.tar.gz
chmod +x mcumgr-client

# Add user to dialout group for device access
sudo usermod -a -G dialout $USER
newgrp dialout  # or log out/in

# Run
./mcumgr-client --help
./mcumgr-client list
```

**Option 2: Build from source on target machine**
```bash
# On build machine - package source
git archive --format=tar.gz --output=mcumgr-client-source.tar.gz HEAD

# Transfer and build on other machine
scp mcumgr-client-source.tar.gz user@other-machine:~

# On other machine
tar -xzf mcumgr-client-source.tar.gz
cd mcumgr-client

# Install Rust if not present
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

# Build
cargo build --release
./target/release/mcumgr-client --help
```

**Note:** The standard build uses dynamic linking. For a truly portable binary that works across all Linux distributions (like the official release), build with musl:
```bash
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl

# Binary will be in: target/x86_64-unknown-linux-musl/release/mcumgr-client
```

### Testing on ARM Devices (BeagleBone Black, Raspberry Pi, etc.)

**Option 1: Cross-compile for ARM (Recommended - faster)**
```bash
# On x86 build machine - install cross-compilation tools
sudo apt-get install gcc-arm-linux-gnueabihf  # For ARMv7 (BeagleBone Black)
# OR for 64-bit ARM (Raspberry Pi 4, etc.):
# sudo apt-get install gcc-aarch64-linux-gnu

# Install Rust ARM target
rustup target add armv7-unknown-linux-gnueabihf   # BeagleBone Black (32-bit ARM)
# OR for 64-bit ARM:
# rustup target add aarch64-unknown-linux-gnu

# Configure cargo for cross-compilation
mkdir -p ~/.cargo
cat >> ~/.cargo/config.toml << 'EOF'

[target.armv7-unknown-linux-gnueabihf]
linker = "arm-linux-gnueabihf-gcc"

[target.aarch64-unknown-linux-gnu]
linker = "aarch64-linux-gnu-gcc"
EOF

# Build for ARM
cargo build --release --target armv7-unknown-linux-gnueabihf

# Package and transfer to BeagleBone Black
tar -czf mcumgr-arm.tar.gz -C target/armv7-unknown-linux-gnueabihf/release mcumgr-client
scp mcumgr-arm.tar.gz debian@192.168.7.2:~

# On BeagleBone Black
tar -xzf mcumgr-arm.tar.gz
chmod +x mcumgr-client
sudo usermod -a -G dialout debian
newgrp dialout
./mcumgr-client --help
```

**Option 2: Build natively on BeagleBone Black (Slower, ~10-15 min)**
```bash
# Transfer source to BeagleBone Black
git archive --format=tar.gz --output=mcumgr-source.tar.gz HEAD
scp mcumgr-source.tar.gz debian@192.168.7.2:~

# On BeagleBone Black via SSH
ssh debian@192.168.7.2

# Extract source
tar -xzf mcumgr-source.tar.gz
cd mcumgr-client

# Install Rust (if not present)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source $HOME/.cargo/env

# Build (this will take several minutes on BeagleBone)
cargo build --release

# Run
./target/release/mcumgr-client --help
./mcumgr-client list  # Auto-detects connected device
```

**BeagleBone Black Notes:**
- Default user: `debian`, password: `temppwd` (or check your board's documentation)
- USB connection typically creates network at `192.168.7.2`
- Serial devices usually at `/dev/ttyUSB0`, `/dev/ttyACM0`, or `/dev/ttyO*`
- For I2C: BeagleBone's own I2C buses are `/dev/i2c-0`, `/dev/i2c-1`, `/dev/i2c-2`

## Run
List existing images:
```bash
# Linux
./target/release/mcumgr-client -d /dev/ttyACM0 list

# macOS
./target/release/mcumgr-client -d /dev/cu.usbmodem14301 list

# Windows
mcumgr-client.exe -d COM3 list
```

Example to flash a firmware image:
```bash
# Linux/macOS
./target/release/mcumgr-client -d /dev/ttyACM0 upload firmware-image.bin

# Windows
mcumgr-client.exe -d COM3 upload firmware-image.bin
```

Example to flash an external flash in slot 3, and with the increased MTU and line length settings as explained in the notes:
```bash
./target/release/mcumgr-client -s 3 -m 4096 -l 8192 -d /dev/ttyACM0 upload ext-flash.bin 
```

Example to reset a device:
```bash
./target/release/mcumgr-client -d /dev/ttyACM0 reset
```

### Auto-detection
You can omit the `-d` parameter for the device. If not specified and there are more than one device, it lists all detected devices. If there is only one device, it uses this device, if no device name is specified. And if the filename contains `slot1`, for example `firmware-slot1.bin`, then it flashes to slot 1. If it contains `slot3`, then it flashes to slot 3. This makes updates fail-safe and easy to do. For example you can use it like this with the right file names:
```bash
mcumgr-client upload firmware-slot1.bin
mcumgr-client upload ext-flash-slot3.bin
```

## Platform Support

| Platform | Serial Transport | I2C Transport | Notes |
|----------|----------------|---------------|-------|
| **Linux** | ✅ Full support | ✅ Full support | Auto-detects /dev/ttyUSB*, /dev/ttyACM*, /dev/i2c-* |
| **macOS** | ✅ Full support | ❌ Not available | Auto-detects /dev/cu.usbmodem* |
| **Windows** | ✅ Full support | ❌ Not available | Use COM ports (COM1, COM3, etc.) |

**I2C Transport:** Currently Linux-only via `/dev/i2c-*` devices. See [I2C_TRANSPORT.md](I2C_TRANSPORT.md) for details.

## Troubleshooting

### Permission Denied Errors

**Problem:** `Error: Permission denied (os error 13)` when accessing `/dev/ttyUSB0` or `/dev/i2c-1`

**Solution:** 
```bash
# Check current groups
groups

# Add user to dialout group (for serial)
sudo usermod -a -G dialout $USER

# Add user to i2c group (for I2C, if needed)
sudo usermod -a -G i2c $USER

# Apply changes without logging out
newgrp dialout

# Or, use sudo temporarily (not recommended for production)
sudo ./mcumgr-client -d /dev/ttyUSB0 list
```

### Device Not Found

**Problem:** Device auto-detection finds no devices

**Solutions:**
```bash
# List serial ports manually
ls -l /dev/ttyUSB* /dev/ttyACM*

# List I2C buses
ls -l /dev/i2c-*

# Check if device is connected
dmesg | tail -20

# Check USB devices
lsusb
```

### Binary Won't Execute on Different Linux Distribution

**Problem:** Binary fails with "cannot execute binary file" or library errors

**Solution:** The pre-built Linux binary uses static linking (musl) and should work on all distributions. If issues persist:
```bash
# Check architecture
uname -m  # Should show x86_64

# Build from source if needed
cargo build --release
```

# Notes
There is a bug in the Zephyr CDC ACM driver. When building mcuboot for it, it needs this patch:

```
--- a/subsys/usb/device/class/cdc_acm.c
+++ b/subsys/usb/device/class/cdc_acm.c
@@ -70,7 +70,7 @@ LOG_MODULE_REGISTER(usb_cdc_acm, CONFIG_USB_CDC_ACM_LOG_LEVEL);
 #define CDC_ACM_DEFAULT_BAUDRATE {sys_cpu_to_le32(115200), 0, 0, 8}
 
 /* Size of the internal buffer used for storing received data */
-#define CDC_ACM_BUFFER_SIZE (CONFIG_CDC_ACM_BULK_EP_MPS)
+#define CDC_ACM_BUFFER_SIZE 512
 
 /* Serial state notification timeout */
 #define CDC_CONTROL_SERIAL_STATE_TIMEOUT_US 100000
```

With the default settings for the line length and MTU, it needs about 3 minutes to flash 917,504 bytes (5 times faster than the original mcumgr program). With these settings for mcuboot:

```
CONFIG_BOOT_MAX_LINE_INPUT_LEN=8192
CONFIG_BOOT_SERIAL_MAX_RECEIVE_SIZE=4096
```

The line length and MTU size can be increased, like this for the example:

```
./target/release/mcumgr-client -m 4096 -l 8192 -d /dev/ttyACM0 upload firmware-image.bin 
```

This needs 17 seconds for the same file (instead of 1:48 minutes with the default buffer sizes), which is more than 10 times faster than the original mcumgr Go program.

# Python wrapper
To make it easier to use the program from Python, there is a wrapper for it [here](https://pypi.org/project/mcumgr-client-wrapper/).
