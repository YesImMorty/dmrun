//! Snapshot thread IDs for Studio child startup and process metrics.
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle, RawHandle};

#[repr(C)]
#[derive(Default)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    id: u32,
    owner: u32,
    base: i32,
    delta: i32,
    flags: u32,
}

const _: () = assert!(size_of::<ThreadEntry>() == 28);

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> RawHandle;
    fn Thread32First(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
}

/// Collect the IDs belonging to a process at snapshot time. Callers opening
/// a thread by ID must still verify its owner because Windows may reuse IDs.
pub fn ids(pid: u32) -> io::Result<Vec<u32>> {
    let mut ids = Vec::new();
    // SAFETY: Toolhelp transfers ownership of a valid snapshot. Each call
    // receives a writable THREADENTRY32 with its size explicitly initialized.
    unsafe {
        let raw = CreateToolhelp32Snapshot(4, 0); // TH32CS_SNAPTHREAD
        if raw as isize == -1 || raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = ThreadEntry {
            size: size_of::<ThreadEntry>() as u32,
            ..Default::default()
        };
        let mut ok = Thread32First(raw, &mut entry);
        while ok != 0 {
            if entry.owner == pid {
                ids.push(entry.id);
            }
            entry.size = size_of::<ThreadEntry>() as u32;
            ok = Thread32Next(raw, &mut entry);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(18) {
            // ERROR_NO_MORE_FILES
            return Err(err);
        }
    }
    Ok(ids)
}
