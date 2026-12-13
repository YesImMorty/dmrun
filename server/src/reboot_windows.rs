//! A replacement server waits for the old process to release its listeners.
use anyhow::{Context, Result};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::process::Command;

const PARENT: &str = "DMRUN_REBOOT_PARENT";
const SYNCHRONIZE: u32 = 0x0010_0000;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const ERROR_INVALID_PARAMETER: i32 = 87;
const WAIT_OBJECT_0: u32 = 0;
const INFINITE: u32 = u32::MAX;

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> RawHandle;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
    fn GetProcessTimes(handle: RawHandle, creation: *mut FileTime, exit: *mut FileTime,
                       kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn WaitForSingleObject(handle: RawHandle, timeout: u32) -> u32;
}

fn creation_time(handle: RawHandle) -> io::Result<u64> {
    let mut creation = FileTime::default();
    let mut exit = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    // Each output is a distinct, writable Win32 FILETIME.
    if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((u64::from(creation.high) << 32) | u64::from(creation.low))
}

pub(super) fn spawn(mut command: Command) -> Result<()> {
    // GetCurrentProcess returns a borrowed pseudo-handle for this process.
    let born = creation_time(unsafe { GetCurrentProcess() }).context("identify restarting process")?;
    command.env(PARENT, format!("{}:{born}", std::process::id()))
        .spawn().context("launch replacement server")?;
    Ok(())
}

pub(super) fn wait_for_previous_process() -> Result<()> {
    let Some(parent) = crate::settings::env_var_os(PARENT) else { return Ok(()) };
    std::env::remove_var(PARENT);
    let (pid, born) = parent.to_str().and_then(|s| s.split_once(':')).context("invalid reboot parent")?;
    let pid: u32 = pid.parse().context("invalid reboot parent PID")?;
    let born: u64 = born.parse().context("invalid reboot parent creation time")?;
    anyhow::ensure!(pid != 0 && pid != std::process::id(), "invalid reboot parent PID");

    let raw = unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        let err = io::Error::last_os_error();
        // A process that has already disappeared no longer owns any listeners.
        if err.raw_os_error() == Some(ERROR_INVALID_PARAMETER) { return Ok(()) }
        return Err(err).context("open previous server process");
    }
    // OpenProcess returned an owned handle. It continues to identify this
    // process even if it exits between the creation-time check and the wait.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    if creation_time(process.as_raw_handle()).context("identify previous server process")? == born {
        if unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
            return Err(io::Error::last_os_error()).context("wait for previous server process");
        }
    }
    Ok(())
}
