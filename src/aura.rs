// SPDX-License-Identifier: GPL-3.0-only
// Direct ASUS Aura HID (0x5D) and TUF sysfs keyboard lighting ported from asus-power/aura.py.

use crate::Result;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const AURA_ID: u8 = 0x5D;
const REPORT_LEN: usize = 64;
const TUF_RGB: &str = "/sys/class/leds/asus::kbd_backlight/kbd_rgb_mode";

const PIDS: &[u16] = &[
    0x1a30, 0x1854, 0x1869, 0x1866, 0x19b6, 0x1822, 0x1837, 0x184a, 0x183d, 0x8502, 0x1807,
    0x17e0, 0x1abe, 0x1b4c, 0x1b6e, 0x1b2c, 0x8854, 0x1ce7, 0x1ce6, 0x1bf2, 0x1bf3, 0x1cd7,
    0x1cd8, 0x4b42,
];

fn mode_id(effect: &str) -> Option<u8> {
    match effect {
        "static" => Some(0),
        "breathe" => Some(1),
        "cycle" | "rainbow-cycle" => Some(2),
        "rainbow" | "rainbow-wave" => Some(3),
        "star" | "stars" => Some(4),
        "rain" => Some(5),
        "highlight" => Some(6),
        "laser" => Some(7),
        "ripple" => Some(8),
        "strobe" | "pulse" => Some(10),
        "comet" => Some(11),
        "flash" => Some(12),
        _ => None,
    }
}

fn speed_byte(speed: &str) -> Option<u8> {
    match speed {
        "slow" => Some(0xE1),
        "normal" => Some(0xEB),
        "fast" => Some(0xF5),
        _ => None,
    }
}

fn tuf_speed(speed: &str) -> Option<u8> {
    match speed {
        "slow" => Some(0),
        "normal" => Some(1),
        "fast" => Some(2),
        _ => None,
    }
}

pub(crate) fn parse_hex(hex: &str) -> Result<[u8; 3]> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Enter a 6-digit hex color.".into());
    }
    let r = u8::from_str_radix(&clean[0..2], 16).map_err(|e| e.to_string())?;
    let g = u8::from_str_radix(&clean[2..4], 16).map_err(|e| e.to_string())?;
    let b = u8::from_str_radix(&clean[4..6], 16).map_err(|e| e.to_string())?;
    Ok([r, g, b])
}

fn has_aura_report(sys_dir: &Path) -> Option<bool> {
    let desc = fs::read(sys_dir.join("device/report_descriptor")).ok()?;
    Some(desc.windows(2).any(|w| w == [0x85, 0x5D]))
}

pub(crate) fn find_hidraw() -> Option<String> {
    let mut entries: Vec<_> = fs::read_dir("/sys/class/hidraw")
        .ok()?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    let mut fallback = None;
    for entry in entries {
        let sys_dir = entry.path();
        let Ok(uevent) = fs::read_to_string(sys_dir.join("device/uevent")) else {
            continue;
        };
        let mut matched = false;
        for line in uevent.lines() {
            if let Some(rest) = line.strip_prefix("HID_ID=") {
                let parts: Vec<&str> = rest.split(':').collect();
                if parts.len() == 3
                    && u16::from_str_radix(parts[1], 16).ok() == Some(0x0B05)
                    && u16::from_str_radix(parts[2], 16)
                        .ok()
                        .is_some_and(|pid| PIDS.contains(&pid))
                {
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            continue;
        }
        let dev = format!("/dev/{}", entry.file_name().to_string_lossy());
        match has_aura_report(&sys_dir) {
            Some(true) => return Some(dev),
            None if fallback.is_none() => fallback = Some(dev),
            _ => {}
        }
    }
    fallback
}

pub(crate) fn available() -> bool {
    find_hidraw().is_some() || Path::new(TUF_RGB).exists()
}

pub(crate) fn build_message(
    effect: &str,
    c1: [u8; 3],
    c2: Option<[u8; 3]>,
    speed: &str,
    zone: u8,
) -> Result<Vec<u8>> {
    let m = mode_id(effect).ok_or("Unknown Aura effect.")?;
    let spd = speed_byte(speed).ok_or("Invalid keyboard speed.")?;
    let c2 = c2.unwrap_or(c1);
    let random_flag = if c1 == [0, 0, 0] && zone == 0 {
        0xFF
    } else if m == 1 {
        1
    } else {
        0
    };
    Ok(vec![
        AURA_ID,
        0xB3,
        zone,
        m,
        c1[0],
        c1[1],
        c1[2],
        spd,
        0x00,
        random_flag,
        c2[0],
        c2[1],
        c2[2],
    ])
}

fn send_packet(file: &mut std::fs::File, pkt: &[u8]) -> Result<()> {
    let mut buf = [0u8; REPORT_LEN];
    let len = pkt.len().min(REPORT_LEN);
    buf[..len].copy_from_slice(&pkt[..len]);
    file.write_all(&buf).map_err(|e| e.to_string())
}

pub(crate) fn apply_hidraw(
    effect: &str,
    speed: &str,
    c1: [u8; 3],
    c2: Option<[u8; 3]>,
    zone: u8,
    keep: bool,
) -> Result<()> {
    if let Some(dev) = find_hidraw() {
        let mut file = OpenOptions::new()
            .write(true)
            .open(&dev)
            .map_err(|e| format!("{dev}: {e}"))?;
        let msg = build_message(effect, c1, c2, speed, zone)?;
        send_packet(&mut file, &msg)?;
        send_packet(&mut file, &[AURA_ID, 0xB5, 0, 0, 0])?;
        if keep {
            send_packet(&mut file, &[AURA_ID, 0xB4])?;
        }
        return Ok(());
    }
    if Path::new(TUF_RGB).exists() {
        let m = mode_id(effect).ok_or("Unknown Aura effect.")?;
        let spd = tuf_speed(speed).ok_or("Invalid keyboard speed.")?;
        let line = format!(
            "{} {m} {} {} {} {spd}\n",
            if keep { 1 } else { 0 },
            c1[0],
            c1[1],
            c1[2]
        );
        return fs::write(TUF_RGB, line).map_err(|e| e.to_string());
    }
    Err("No Aura HID or TUF keyboard device found.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_aura_b3_packet_matching_protocol() {
        let pkt = build_message("static", [0x44, 0xBA, 0xFF], None, "normal", 0).unwrap();
        assert_eq!(
            pkt,
            vec![0x5D, 0xB3, 0, 0, 0x44, 0xBA, 0xFF, 0xEB, 0, 0, 0x44, 0xBA, 0xFF]
        );
    }

    #[test]
    fn breathe_sets_two_color_flag() {
        let pkt = build_message(
            "breathe",
            [255, 0, 0],
            Some([0, 0, 255]),
            "fast",
            0,
        )
        .unwrap();
        assert_eq!(pkt[3], 1);
        assert_eq!(pkt[7], 0xF5);
        assert_eq!(pkt[9], 1);
        assert_eq!(&pkt[10..13], &[0, 0, 255]);
    }
}
