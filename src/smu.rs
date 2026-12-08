// SPDX-License-Identifier: GPL-3.0-only
// Userspace for the original GPL-2.0-only ASUS Power kernel module.

use crate::Result;
use std::fs;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const DEVICE: &str = "/dev/asus-smu";
const OPT_IN: &str = "/etc/asus-power-omarchy/smu";
const DEFAULT_TEMP: u8 = 96;
const REQUEST: std::ffi::c_ulong = 0xc0204274;
static DISABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[repr(C)]
struct Request {
    abi: u32,
    op: u32,
    arg: u32,
    status: u32,
    result: u32,
    reserved: [u32; 3],
}

unsafe extern "C" {
    fn ioctl(
        fd: std::ffi::c_int,
        request: std::ffi::c_ulong,
        argument: *mut Request,
    ) -> std::ffi::c_int;
}

fn request(op: u32, arg: u32) -> Result<u32> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(DEVICE)
        .map_err(|error| error.to_string())?;
    let mut request = Request {
        abi: 2,
        op,
        arg,
        status: 0,
        result: 0,
        reserved: [0; 3],
    };
    // The device implements ABI 2 and copies exactly this 32-byte struct.
    if unsafe { ioctl(file.as_raw_fd(), REQUEST, &mut request) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if request.status != 1 {
        return Err(format!(
            "SMU rejected the operation (0x{:02x}).",
            request.status
        ));
    }
    Ok(request.result)
}

fn cpu() -> Option<(u8, u8)> {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").ok()?;
    let first = cpuinfo.split("\n\n").next()?;
    let field = |key| {
        first
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| (name.trim() == key).then(|| value.trim()))
    };
    if field("vendor_id")? != "AuthenticAMD" {
        return None;
    }
    Some((
        field("cpu family")?.parse().ok()?,
        field("model")?.parse().ok()?,
    ))
}

fn family_reapplies(cpu: (u8, u8)) -> Option<bool> {
    match cpu {
        (0x17, 0x60 | 0x68 | 0x90 | 0x91 | 0xa0)
        | (0x19, 0x50 | 0x40 | 0x44 | 0x74 | 0x75 | 0x78 | 0x7c) => Some(true),
        (0x17, 0x11 | 0x18 | 0x20)
        | (0x19, 0x61)
        | (0x1a, 0x44 | 0x20 | 0x24 | 0x60 | 0x68 | 0x70) => Some(false),
        _ => None,
    }
}

pub(crate) struct Bridge {
    target: u8,
    next: Option<Instant>,
    until: Instant,
    periodic: bool,
    guard: Arc<Mutex<bool>>,
}

impl Bridge {
    pub(crate) fn start(target: u8, now: Instant) -> Result<Option<Self>> {
        if !cfg!(target_arch = "x86_64")
            || DISABLED.load(std::sync::atomic::Ordering::Relaxed)
            || !Path::new(OPT_IN).exists()
            || !Path::new(DEVICE).exists()
        {
            return Ok(None);
        }
        let Some(periodic) = cpu().and_then(family_reapplies) else {
            return Ok(None);
        };
        let result = request(1, 0).and_then(|_| request(2, u32::from(target)));
        if result.is_err() {
            DISABLED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        result?;
        let guard = Arc::new(Mutex::new(true));
        let running = guard.clone();
        let _ = thread::Builder::new()
            .name("asus-smu-guard".into())
            .spawn(move || {
                let until = Instant::now() + Duration::from_secs(8);
                while Instant::now() < until {
                    thread::sleep(Duration::from_millis(100));
                    let Ok(mut enabled) = running.lock() else {
                        break;
                    };
                    if !*enabled {
                        break;
                    }
                    if request(2, u32::from(target)).is_err() {
                        *enabled = false;
                        break;
                    }
                }
            });
        Ok(Some(Self {
            target,
            next: Some(now + Duration::from_secs(1)),
            until: now + Duration::from_secs(10),
            periodic,
            guard,
        }))
    }

    pub(crate) fn tick(&mut self, now: Instant) -> Result<()> {
        if self.next.is_none_or(|next| now < next) {
            return Ok(());
        }
        if let Err(error) = request(2, u32::from(self.target)) {
            DISABLED.store(true, std::sync::atomic::Ordering::Relaxed);
            return Err(error);
        }
        self.next = if now + Duration::from_secs(1) <= self.until {
            Some(now + Duration::from_secs(1))
        } else if self.periodic {
            Some(now + Duration::from_secs(30))
        } else {
            None
        };
        Ok(())
    }

    pub(crate) fn stop(self, restore: bool) {
        if let Ok(mut enabled) = self.guard.lock() {
            *enabled = false;
        }
        if restore && let Err(error) = request(2, DEFAULT_TEMP.into()) {
            eprintln!("Could not restore the default SMU target: {error}");
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if let Ok(mut enabled) = self.guard.lock() {
            *enabled = false;
        }
    }
}
