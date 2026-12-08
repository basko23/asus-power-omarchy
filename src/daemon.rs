// SPDX-License-Identifier: GPL-3.0-only

use crate::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

static STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn signal(sig: std::ffi::c_int, handler: extern "C" fn(std::ffi::c_int)) -> usize;
}

extern "C" fn stop(_: std::ffi::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

pub(crate) fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}

pub(crate) fn serve(main_loop: impl FnOnce() -> Result<()>) -> Result<()> {
    // The handler only writes an atomic flag. Hardware cleanup runs on the
    // regular controller thread after it observes the flag.
    unsafe {
        signal(15, stop);
        signal(2, stop);
    }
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
    modes.join().map_err(|_| "Mode controller panicked.")?;
    gpu.join().map_err(|_| "GPU controller panicked.")?;
    keys.join().map_err(|_| "Key listener panicked.")?;
    result
}
