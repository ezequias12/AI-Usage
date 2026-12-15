//! A named auto-reset event per view lets a second launch wake the tray
//! without listening on a network port or creating a visible window.
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr, thread,
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
};

fn event(name: &str) -> io::Result<(OwnedHandle, bool)> {
    let name: Vec<_> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name is NUL terminated. The handle is owned exactly once.
    unsafe {
        let raw = CreateEventW(ptr::null(), 0, 0, name.as_ptr());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        Ok((OwnedHandle::from_raw_handle(raw), exists))
    }
}

pub struct Instance(OwnedHandle, OwnedHandle);

impl Instance {
    pub fn acquire(hidden: bool, compact: bool) -> io::Result<Option<Self>> {
        let (mini, _) = event(r"Local\AIUsageTelemetry.Slint.Compact")?;
        let (main, exists) = event(r"Local\AIUsageTelemetry.Slint.Open")?;
        if !exists {
            return Ok(Some(Self(main, mini)));
        }
        if !hidden {
            let signal = if compact { &mini } else { &main };
            // SAFETY: the named event remains open throughout this call.
            if unsafe { SetEvent(signal.as_raw_handle()) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(None)
    }

    pub fn listen(self) {
        thread::spawn(move || {
            let handles = [self.0.as_raw_handle(), self.1.as_raw_handle()];
            loop {
                // SAFETY: the listener owns both events for the duration of the wait.
                let result = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                match result {
                    WAIT_OBJECT_0 => crate::desktop::post("show"),
                    1 => crate::desktop::post("compact"),
                    _ => break,
                }
            }
        });
    }
}
