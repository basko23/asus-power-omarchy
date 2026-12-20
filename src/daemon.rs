// SPDX-License-Identifier: GPL-3.0-only

use crate::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

static STOP: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn signal(sig: std::ffi::c_int, handler: extern "C" fn(std::ffi::c_int)) -> usize;
}

extern "C" fn stop(_: std::ffi::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

pub(crate) fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}

pub(crate) fn active() -> bool {
    if RUNNING.load(Ordering::Relaxed) && !stopping() {
        return true;
    }
    crate::command(
        "/usr/bin/systemctl",
        &["is-active", "--quiet", "asus-power-omarchy.service"],
    )
    .is_ok()
}

pub(crate) fn sleep_interruptible(duration: std::time::Duration) {
    let deadline = std::time::Instant::now() + duration;
    while !stopping() {
        let now = std::time::Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(std::time::Duration::from_millis(200)));
    }
}

pub(crate) fn serve(main_loop: impl FnOnce() -> Result<()>) -> Result<()> {
    // The handler only writes an atomic flag. Hardware cleanup runs on the
    // regular controller thread after it observes the flag.
    unsafe {
        signal(15, stop);
        signal(2, stop);
    }
    RUNNING.store(true, Ordering::Relaxed);
    let modes = thread::Builder::new()
        .name("asus-modes".into())
        .spawn(crate::modes::watch)
        .map_err(|error| error.to_string())?;
    let gpu = match thread::Builder::new()
        .name("gpu-mode".into())
        .spawn(crate::gpu_modes::watch)
    {
        Ok(gpu) => gpu,
        Err(error) => {
            stop(0);
            let _ = modes.join();
            return Err(error.to_string());
        }
    };
    let keys = match thread::Builder::new()
        .name("asus-keys".into())
        .spawn(crate::keys::watch)
    {
        Ok(keys) => keys,
        Err(error) => {
            stop(0);
            let _ = modes.join();
            let _ = gpu.join();
            return Err(error.to_string());
        }
    };
    let result = main_loop();
    stop(0);
    RUNNING.store(false, Ordering::Relaxed);
    let modes_result = modes.join().map_err(|_| "Mode controller panicked.")?;
    gpu.join().map_err(|_| "GPU controller panicked.")?;
    keys.join().map_err(|_| "Key listener panicked.")?;
    result?;
    modes_result
}
