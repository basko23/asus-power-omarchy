# ASUS Power for Omarchy

**ASUS Power** is an Omarchy shell plugin and Rust system controller for ASUS ROG and TUF laptops on Linux. It provides per-mode performance tuning, custom fan curves, CPU thermal targets, GPU engine switching, display controls, and Aura keyboard lighting directly from the Omarchy bar.

## Features

- **Performance modes:** Built-in `Silent`, `Balanced`, and `Turbo` modes plus custom named modes with independent settings.
- **AC & battery automation:** Assign different modes to **Plugged in (AC)** and **On battery**, with automatic switching and resume recovery.
- **Per-mode fan curves:** Custom 8-point curves for CPU, GPU, and mid fans via `asus_custom_fan_curve` hwmon, with monotonic safety floors.
- **CPU power & thermal control:** Separate AC and battery PPT limits (`SPL`, `SPPT`, `FPPT`, `APU`, `Platform`), CPU boost policy, CPU governor, frequency ceiling, and a 75–95 °C CPU temperature target (software power feedback + optional `asus_smu` kernel module for supported AMD Ryzen CPUs).
- **NVIDIA & GPU engine switching:** Unified switching between **Firmware** (`asus-armoury`), **Cardwire** (`cardwired` eBPF for `Eco`, `Standard`, and `Smart`), and **Supergfx** (`supergfxd`), plus per-GPU power/clock limits and NVIDIA Dynamic Boost / temperature targets.
- **Display & battery:** Built-in display refresh rate (`Low`, `High`, or AC-dependent `Auto`), panel overdrive, and battery charge threshold (`40–100%` + one-time 100% charge).
- **Keyboard & special keys:** Aura lighting effects via `asusd` or direct `hidraw` (`0x5D`) / TUF sysfs fallback, sensor-driven modes (`temperature`, `battery`, `power`, `gpu`), saved lighting profiles with per-game process matching, and `evdev` handling for the **ROG** and **Fan** keys.
- **Localization:** English (`en`) and Russian (`ru`) translations following Omarchy's live language setting.

## Installation

Build and install the user plugin and local binary:

```bash
./install.sh user
```

Install the privileged system helper and systemd service (`asus-power-omarchy.service`):

```bash
./install.sh system
```

To disable the service and restore the stock Omarchy dGPU widget:

```bash
./install.sh disable
```

### Optional AMD Ryzen SMU kernel module

For hardware-level CPU temperature ceilings on supported AMD Ryzen laptops, build and load the GPL-2.0-only kernel module in `smu/`:

```bash
./smu/install.sh
```

## Verification

```bash
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
omarchy plugin validate ~/.config/omarchy/plugins/io.github.basko23.asus-power
omarchy agent look plugin ~/.config/omarchy/plugins/io.github.basko23.asus-power
```

## License

Userspace Rust and QML code is licensed under **GPL-3.0-only** (see [LICENSE](LICENSE)). The optional kernel module in `smu/` is licensed under **GPL-2.0-only**.
