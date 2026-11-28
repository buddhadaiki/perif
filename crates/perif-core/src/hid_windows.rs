// SPDX-License-Identifier: GPL-3.0-or-later

//! [`HidTransport`] for Windows, calling `hid.dll` directly.
//!
//! hidapi's pure-Rust Windows backend does not expose `HidD_GetInputReport`,
//! which some devices need to return command answers, so this module opens
//! the device path itself.

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_GetInputReport, HidD_SetOutputReport,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use crate::hid::{HidError, HidTransport};

/// One HID collection opened by its device path, shared with other processes.
pub struct WindowsHidDevice {
    handle: HANDLE,
}

impl WindowsHidDevice {
    /// Opens the collection at `path`, as reported in
    /// [`HidInterface::path`](crate::hid::HidInterface::path).
    pub fn open(path: &str) -> Result<Self, HidError> {
        let wide: Vec<u16> = std::ffi::OsStr::new(path)
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the
        // call; the remaining arguments are plain values or null.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(HidError::Io(io::Error::last_os_error()));
        }
        Ok(Self { handle })
    }
}

impl Drop for WindowsHidDevice {
    fn drop(&mut self) {
        // SAFETY: `handle` came from a successful CreateFileW and is closed
        // exactly once.
        unsafe { CloseHandle(self.handle) };
    }
}

impl HidTransport for WindowsHidDevice {
    fn send_output_report(&self, report: &[u8]) -> Result<(), HidError> {
        // SAFETY: the pointer and length describe `report`, which is only read.
        let ok = unsafe {
            HidD_SetOutputReport(
                self.handle,
                report.as_ptr() as *const c_void,
                report.len() as u32,
            )
        };
        check(ok)
    }

    fn get_input_report(&self, buf: &mut [u8]) -> Result<(), HidError> {
        // SAFETY: the pointer and length describe `buf`, which is writable.
        let ok = unsafe {
            HidD_GetInputReport(
                self.handle,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
            )
        };
        check(ok)
    }
}

fn check(ok: bool) -> Result<(), HidError> {
    if ok {
        Ok(())
    } else {
        Err(HidError::Io(io::Error::last_os_error()))
    }
}
