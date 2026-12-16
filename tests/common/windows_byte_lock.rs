//! A real Windows byte-range lock for writer integration tests.
use std::fs::OpenOptions;
use std::os::windows::io::{AsRawHandle, RawHandle};

const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x0000_0001;
const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x0000_0002;

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    h_event: RawHandle,
}

extern "system" {
    fn LockFileEx(
        file: RawHandle,
        flags: u32,
        reserved: u32,
        bytes_low: u32,
        bytes_high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn UnlockFileEx(
        file: RawHandle,
        reserved: u32,
        bytes_low: u32,
        bytes_high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
}

pub struct RawByteLock {
    file: std::fs::File,
    offset: u64,
}

impl RawByteLock {
    pub fn acquire(path: &std::path::Path, offset: u64, exclusive: bool) -> Self {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .expect("open raw handle");
        let mut ov = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: offset as u32,
            offset_high: (offset >> 32) as u32,
            h_event: std::ptr::null_mut(),
        };
        // SAFETY: the file handle and OVERLAPPED remain valid for the synchronous call.
        let ok = unsafe {
            LockFileEx(
                file.as_raw_handle(),
                LOCKFILE_FAIL_IMMEDIATELY
                    | if exclusive {
                        LOCKFILE_EXCLUSIVE_LOCK
                    } else {
                        0
                    },
                0,
                1,
                0,
                &mut ov,
            )
        };
        assert_ne!(ok, 0, "LockFileEx at {offset:#x} must succeed");
        Self { file, offset }
    }
}

impl Drop for RawByteLock {
    fn drop(&mut self) {
        let mut ov = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: self.offset as u32,
            offset_high: (self.offset >> 32) as u32,
            h_event: std::ptr::null_mut(),
        };
        // SAFETY: same live handle and byte range as the successful lock.
        unsafe {
            UnlockFileEx(self.file.as_raw_handle(), 0, 1, 0, &mut ov);
        }
    }
}
