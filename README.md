# ASUS Power Management for Omarchy

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/Backend-Rust-orange.svg)](Cargo.toml)
[![Omarchy Shell Plugin](https://img.shields.io/badge/Omarchy-Quickshell%20Plugin-green.svg)](manifest.json)
[![Languages](https://img.shields.io/badge/i18n-EN%20%7C%20RU-brightgreen.svg)](i18n/)

Native **Omarchy Shell (Quickshell)** plugin and Rust hardware controller for **ASUS ROG, TUF, Zenbook, and ProArt** laptops on Linux — live telemetry, custom performance modes, 8-point fan curves, fan dust purge, hybrid GPU switching (`Firmware` / `Cardwire` / `Supergfx`), Aura RGB lighting with per-game profiles, and hardware ROG/Fan key actions.

---

## Install / Update / Uninstall

### Install (`v1.0.10`)

Copy the 40-character verified commit SHA from the [Omarchy Plugin Marketplace](https://omarchyplugins.com/) listing (or the [latest GitHub Release](https://github.com/basko23/asus-power-omarchy/releases/latest)) and replace `COMMIT_SHA`:

```sh
git clone https://github.com/basko23/asus-power-omarchy.git && cd asus-power-omarchy && git checkout --detach COMMIT_SHA && ./install.sh install
```

### Update

```sh
cd asus-power-omarchy && git fetch origin && git checkout --detach COMMIT_SHA && ./install.sh install
```

### Uninstall (Restores Pre-Install State Automatically)

```sh
cd asus-power-omarchy && ./install.sh uninstall
```

*(Or remove via **Omarchy Plugin Settings** / `omarchy plugin remove io.github.basko23.asus-power` — the background daemon detects removal within 15 seconds, restores `/var/lib/asus-power-omarchy/baseline.json`, removes plugin-installed packages, and cleans up the systemd service, Polkit rule, and state automatically.)*

> Requires Rust (`cargo`). `./install.sh user` builds the release binary locally from the checked-out commit and installs the Omarchy plugin (`io.github.basko23.asus-power`); `./install.sh system` verifies a clean detached-`HEAD` checkout, rebuilds and checks the embedded binary SHA, and installs the root helper, systemd daemon, and scoped Polkit rule.
>
> Missing optional ASUS packages (`asusctl`, `Cardwire`, `supergfxctl`) are detected automatically and can be installed from the plugin (always with an explicit admin authentication prompt).

---

## Preview

<p align="center">
  <img src="docs/screenshots/overview.png" alt="ASUS Power Management — Overview (Tokyo Night)" width="460">
</p>

---

## Key Features

### Performance Modes & Power Tuning
- **4 Built-in System Modes (read-only):**
  - **`Extra Silent`** (`󰖔`) — ultra-low-power mode: ASUS `quiet` profile (0 RPM at idle), `powersave` governor + `balance_power` EPP (race-to-idle tuned from real `BAT0` wattage benchmarks), GPU `Eco` (iGPU only), 60 Hz display refresh, Overdrive off, and AMD Adaptive Backlight level `2`.
  - **`Silent`** (`󰌪`), **`Balanced`** (`󰾅`), **`Turbo`** (``) — 1:1 stock ASUS ACPI `platform_profile` modes (`quiet`, `balanced`, `performance`) without software overrides.
- **Unlimited Custom Modes (up to 16):** clone any mode, pick a custom Nerd Font icon, and bind per-mode CPU Boost/EPP, Governor, CPU frequency ceiling (with bounded readback and atomic multi-policy rollback), SMU thermal target (75–95 °C), separate AC/Battery PPT wattage limits (`SPL`, `SPPT`, `FPPT`, `APU`, `Platform`), RTX clock cap, PCIe ASPM policy, GPU mode, display refresh rate, Panel Overdrive, and AMD Adaptive Backlight (ABM).
- **Live Power Breakdown Tooltip:** hover the Battery / AC telemetry tile to see live CPU/APU wattage, dGPU draw/sleep state, remaining platform draw, display brightness & ABM level, keyboard backlight, and active USB peripherals.
- **AMD Adaptive Backlight (ABM):** dedicated `Off / 1 / 2 / 3 / 4` control in Overview and Mode Editor for built-in AMD eDP displays (`panel_power_savings`).
- **AC / Battery Auto-Switch:** automatically switches between your chosen plugged-in and battery modes when power changes.
- **Compact Icons Mode:** toggle "Icons only" to show compact mode icons in the panel and display the active mode icon directly on the Omarchy top bar button.

### Cooling & Fans
- **Interactive 8-Point Fan Curves** (`CPU`, `GPU`, `Mid`) with live drag callouts and factory curve reset.
- **Fan Dust Purge:** spin all laptop fans at **100% max speed** for **10 / 20 / 30 seconds** with a live countdown, then automatically restore your active mode's fan curves.
- **Safety Guardrails:** curves are strictly monotonic and always reach 100% by 95 °C.

### Hybrid Graphics (`FW` / `Cardwire` / `SGX`)
- One-click switching between **Eco**, **Standard**, **Optimized**, **Smart** (Cardwire), and **Ultimate** (MUX laptops).
- **Cardwire Smart App Allowlist:** choose which apps may wake the NVIDIA RTX GPU while everything else stays on the iGPU at 0 W.
- **RTX Sleep in Standard (`AQ_DRM_DEVICES` + Mesa EGL):** one-click toggle writing `~/.config/uwsm/env.d/80-asus-power-igpu`, which dynamically resolves the stable iGPU PCI path at login to a colon-free `/dev/dri/cardN` node and selects `50_mesa.json` for EGL so Hyprland stops waking `/dev/nvidia0` and the RTX enters `D3cold` (`0 W`) in Standard mode while Vulkan/Proton games still see it.
- **Zero-Wake Telemetry & Smart Battery Guard:** NVIDIA telemetry is only queried when PCIe runtime status is `active`, never waking a sleeping dGPU. In `Standard` mode on battery, `nvidia-powerd.service` is automatically paused on laptops whose firmware reports unsupported DC power limits (and resumed on AC), while laptops with DC Dynamic Boost support remain untouched.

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
- **Thermal & Fan Safety:** fan curves are clamped to safe monotonic ramps reaching 100% duty at critical temperatures; SMU thermal limits are clamped to 75–95 °C.

---

## License

GPL-3.0-only — see [LICENSE](LICENSE).
