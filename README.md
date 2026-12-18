# ASUS Power Management for Omarchy

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/Backend-Rust-orange.svg)](Cargo.toml)
[![Omarchy Shell Plugin](https://img.shields.io/badge/Omarchy-Quickshell%20Plugin-green.svg)](manifest.json)
[![Languages](https://img.shields.io/badge/i18n-EN%20%7C%20RU-brightgreen.svg)](i18n/)

Native **Omarchy Shell (Quickshell)** plugin and Rust hardware controller for **ASUS ROG, TUF, Zenbook, and ProArt** laptops on Linux — live telemetry, custom performance modes, 8-point fan curves, fan dust purge, hybrid GPU switching (`Firmware` / `Cardwire` / `Supergfx`), Aura RGB lighting with per-game profiles, and hardware ROG/Fan key actions.

---

## Install / Update / Uninstall

### Option 1 — Via Omarchy Plugin Marketplace (Simplest, No SHA Needed)

Install **ASUS Power Management** from the [Omarchy Plugin Marketplace](https://omarchyplugins.com/plugin.html?id=io.github.basko23.asus-power), then run one command to build and enable the system helper directly from your verified Marketplace snapshot:

```sh
~/.config/omarchy/plugins/io.github.basko23.asus-power/install.sh install
```

### Option 2 — Direct From GitHub Release (Ready-to-Copy Command)

Every [GitHub Release](https://github.com/basko23/asus-power-omarchy/releases/latest) includes a ready-to-copy install/update command with the exact 40-character verified commit SHA already filled in (no manual replacement required):

```sh
git clone https://github.com/basko23/asus-power-omarchy.git && cd asus-power-omarchy && git checkout --detach COMMIT_SHA && ./install.sh install
```

### Update

- **Marketplace snapshot:** update the plugin in Omarchy Settings, then re-run `~/.config/omarchy/plugins/io.github.basko23.asus-power/install.sh install`.
- **Git clone:** copy the ready-to-paste Update command from the [latest GitHub Release](https://github.com/basko23/asus-power-omarchy/releases/latest), or run:

```sh
cd asus-power-omarchy && git fetch origin && git checkout --detach COMMIT_SHA && ./install.sh install
```

### Uninstall (Restores Pre-Install State Automatically)

```sh
cd asus-power-omarchy && ./install.sh uninstall
```

For a Marketplace install, run `~/.config/omarchy/plugins/io.github.basko23.asus-power/install.sh uninstall` before removing the plugin in Omarchy. The system service runs with `ProtectHome=true` and cannot reliably detect removal from Plugin Settings. The uninstall script restores the saved hardware settings and removes the helper, service, and Polkit rule.

> Requires Rust (`cargo`). `./install.sh user` builds the release binary locally from the checked-out commit and installs the Omarchy plugin (`io.github.basko23.asus-power`); `./install.sh system` verifies a clean detached-`HEAD` checkout, rebuilds and checks the embedded binary SHA, and installs the root helper, systemd daemon, and scoped Polkit rule.
>
> Missing optional ASUS packages (`asusctl`, `Cardwire`, `supergfxctl`) are detected automatically and can be installed from the plugin (always with an explicit admin authentication prompt).

---

## Preview

<p align="center">
  <img src="docs/screenshots/preview.png" alt="ASUS Power Management — Overview, Fans, and Power" width="100%">
</p>

The screenshots show sample readings. [Посмотреть интерфейс на русском](docs/screenshots/preview-ru.png).

---

## Key Features

### Performance Modes & Power Tuning
- **4 Built-in System Modes (read-only):**
  - **`Extra Silent`** (`󰖔`) — ultra-low-power mode: ASUS `quiet` profile (0 RPM at idle), `powersave` governor + `balance_power` EPP (race-to-idle tuned from real `BAT0` wattage benchmarks), GPU `Eco` (iGPU only), 60 Hz display refresh, Overdrive off, and AMD Adaptive Backlight level `2`.
  - **`Silent`** (`󰌪`), **`Balanced`** (`󰾅`), **`Turbo`** (``) — 1:1 stock ASUS ACPI `platform_profile` modes (`quiet`, `balanced`, `performance`, supporting both legacy `/sys/firmware/acpi/platform_profile` and Linux 6.14+/7.x `/sys/class/platform-profile/*/profile`) without software overrides.
- **Unlimited Custom Modes (up to 16):** clone any mode, pick a custom Nerd Font icon, and bind per-mode CPU Boost/EPP, Governor, CPU frequency ceiling (with bounded readback and atomic multi-policy rollback), SMU thermal target (75–95 °C), PPT wattage limits (`SPL`, `SPPT`, `FPPT`, `APU`, `Platform`), RTX clock cap, PCIe ASPM policy, GPU mode, display refresh rate, Panel Overdrive, and AMD Adaptive Backlight (ABM).
- **Live Power Breakdown Tooltip:** hover the Battery / AC telemetry tile to see live CPU/APU wattage, dGPU draw/sleep state, remaining platform draw, display brightness & ABM level, keyboard backlight, and active USB peripherals.
- **AMD Adaptive Backlight (ABM):** dedicated `Off / 1 / 2 / 3 / 4` control in Overview and Mode Editor for built-in AMD eDP displays (`panel_power_savings`).
- **AC / Battery Auto-Switch:** automatically switches between your chosen plugged-in and battery modes when power changes.
- **Compact Icons Mode:** toggle "Icons only" to hide mode names in the panel. The Omarchy bar always shows the active mode icon.

### Cooling & Fans
- **Interactive 8-Point Fan Curves** (`CPU`, `GPU`, `Mid`) on a crisp 20–95 °C grid with live hover tooltips on all modes, `±5` / `±1` step toggle, one-click `Silent / Balanced / Turbo` firmware curve presets, and real cached BIOS curves.
- **Fan Dust Purge:** spin all laptop fans at **100% max speed** for **20 / 30 / 60 seconds** with a live countdown, then automatically reload factory curves and restore your active mode.
- **Safety Guardrails:** curves remain strictly monotonic with a gentle high-temperature floor without locking the final point to 100%.

### Hybrid Graphics (`FW` / `Cardwire` / `SGX`)
- One-click switching between **Eco**, **Standard**, **Optimized**, **Smart** (Cardwire), and **Ultimate** (MUX laptops).
- **Cardwire Smart App Allowlist:** choose which apps may wake the NVIDIA RTX GPU while everything else stays on the iGPU at 0 W.
- **RTX Sleep in Standard (`AQ_DRM_DEVICES` + Mesa EGL):** one-click toggle writing `~/.config/uwsm/env.d/80-asus-power-igpu`, which dynamically resolves the stable iGPU PCI path at login to a colon-free `/dev/dri/cardN` node and selects `50_mesa.json` for EGL so Hyprland stops waking `/dev/nvidia0` and the RTX enters `D3cold` (`0 W`) in Standard mode while Vulkan/Proton games still see it.
- **Zero-Wake D3cold Telemetry & Smart Battery Guard:** NVIDIA telemetry backs off automatically for 30 seconds when the GPU is idle (`0%`, no active `/dev/nvidia*` clients) so even an open panel never blocks `D3cold` sleep. In `Standard` mode on battery, `nvidia-powerd.service` is automatically paused on laptops whose firmware reports unsupported DC power limits (and resumed on AC), while laptops with DC Dynamic Boost support remain untouched.

### Keyboard, Aura RGB & Special Keys
- **Brightness (`Off / 1 / 2 / 3`)**, static/dynamic Aura effects (`static`, `breathe`, `rainbow`, `pulse`, etc.) via `asusd` or direct USB HID (`0x5D`) fallback, and 4-zone color control.
- **Sensor-Driven Lighting:** color the keyboard dynamically by CPU temperature, battery level, power source, or GPU mode.
- **Named Aura Profiles + Per-Game Auto-Switch:** bind any keyboard profile to a game process name.
- **Hardware ROG & Fan (`Fn+F5`) Keys:** native `evdev` listener configurable right from the Keyboard tab.

### Polish & Localization
- **Live Omarchy Theme Integration:** follows your active Omarchy theme colors (`Commons.Color.*`) with zero hardcoded colors.
- **Full EN / RU Localization** and hover tooltips explaining every mode and control.
- **In-Plugin Dependency Installer:** detects missing `asusctl`, `Cardwire` (AUR), or `supergfxctl` and lets you install them directly from the UI.

---

## Supported ASUS Hardware

Designed for any Linux ASUS laptop exposing standard kernel interfaces (`asus-nb-wmi` / `asus-armoury` / `platform_profile`):

| Hardware Feature | Support |
| :--- | :--- |
| **CPUs** | AMD Ryzen (`k10temp` / `zenpower`, `amd_pstate_epp`, SMU thermal) & Intel Core (`coretemp`, `intel_pstate`) |
| **GPUs** | Hybrid AMD/Intel + NVIDIA RTX (`Firmware`, `Cardwire`, `Supergfx`), MUX (`Ultimate`) & non-MUX laptops, iGPU-only models |
| **Batteries** | Any system battery (`BAT0`, `BAT1`, `BATT`), automatically filtering out wireless mouse/keyboard batteries (`scope == "Device"`) |
| **Power & Fans** | `asus-armoury` PPT/NV limits, `asus_custom_fan_curve` (1, 2, or 3 fans), `asus` hwmon RPMs |
| **Keyboards** | 1-zone, 4-zone, and per-key ASUS Aura (via `asusd` or direct USB HID `0x5D`) + TUF sysfs fallback |

---

## Security & Safety

- **Zero Shell Execution:** the Rust backend never invokes `/bin/sh` or `bash`; every external helper uses an explicit absolute path (`/usr/bin/...`).
- **Scoped Polkit Rule:** passwordless execution for active local `wheel` users is restricted strictly to routine hardware/mode subcommands on `/usr/local/bin/asus-power-omarchy`. Administrative operations (`system-install`, `system-uninstall`, `install-dep`, `polkit-install`, `polkit-remove`) always require an interactive administrator password prompt, and `system-uninstall` derives the user's home directory strictly from `PKEXEC_UID` / `SUDO_USER` (never from caller arguments).
- **Strict Input Validation:** all JSON payloads use `#[serde(deny_unknown_fields)]`, bounded sizes, allowlisted package names (`asusctl`, `supergfxctl`, `cardwire`), and firmware-enforced min/max wattage and temperature ranges.
- **Thermal & Fan Safety:** fan curves are clamped to safe monotonic ramps with a gentle high-temperature safety floor without forcing the final point to 100%; SMU thermal limits are clamped to 75–95 °C.

---

## License

GPL-3.0-only — see [LICENSE](LICENSE).
