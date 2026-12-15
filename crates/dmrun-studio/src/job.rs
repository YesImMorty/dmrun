//! Start suspended so even a short-lived launcher cannot escape the job.
use std::io;
use std::mem::size_of_val;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

#[repr(C)]
#[derive(Default)]
struct BasicLimits {
    process_time: i64,
    job_time: i64,
    flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_processes: u32,
    affinity: usize,
    priority: u32,
    scheduling: u32,
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimits {
    basic: BasicLimits,
    io_counters: [u64; 6],
    memory_limits_and_peaks: [usize; 4],
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<BasicLimits>() == 64);
    assert!(std::mem::offset_of!(BasicLimits, flags) == 16);
    assert!(size_of::<ExtendedLimits>() == 144);
};

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attrs: *const (), name: *const u16) -> RawHandle;
    fn SetInformationJobObject(
        job: RawHandle,
        class: u32,
        info: *const ExtendedLimits,
        len: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> RawHandle;
    fn GetProcessIdOfThread(thread: RawHandle) -> u32;
    fn ResumeThread(thread: RawHandle) -> u32;
}

pub(crate) struct Job(OwnedHandle);

fn owned(handle: RawHandle) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: callers transfer newly created non-inheritable handles.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

impl Job {
    fn new() -> io::Result<Self> {
        let mut limits = ExtendedLimits::default();
        // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        limits.basic.flags = 0x2000;
        // SAFETY: unnamed job, JOBOBJECT_EXTENDED_LIMIT_INFORMATION layout and size.
        unsafe {
            let job = owned(CreateJobObjectW(std::ptr::null(), std::ptr::null()))?;
            if SetInformationJobObject(job.as_raw_handle(), 9, &limits, size_of_val(&limits) as u32)
                == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(job))
        }
    }

    fn assign_and_resume(&self, child: &Child) -> io::Result<()> {
        // SAFETY: all handles stay live. Child owns the suspended primary thread,
        // whose handle std::process does not expose on stable Rust.
        unsafe {
            if AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) == 0 {
                return Err(io::Error::last_os_error());
            }
            let ids = dmrun_core::windows_threads::ids(child.id())?;
            let [id] = ids.as_slice() else {
                return Err(io::Error::other("expected one suspended primary thread"));
            };
            let thread = owned(OpenThread(0x0802, 0, *id))?;
            if GetProcessIdOfThread(thread.as_raw_handle()) != child.id() {
                return Err(io::Error::other("suspended thread owner changed"));
            }
            if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}

pub(crate) fn spawn(cmd: &mut Command) -> io::Result<(Child, Job)> {
    let job = Job::new()?;
    let mut child = cmd.creation_flags(0x0800_0000 | 4).spawn()?; // NO_WINDOW | SUSPENDED
    if let Err(error) = job.assign_and_resume(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((child, job))
}

pub(crate) fn output(cmd: &mut Command) -> io::Result<std::process::Output> {
    use std::io::Read;
    let (mut child, job) = spawn(cmd)?;
    fn drain(mut pipe: impl Read) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    std::thread::scope(|scope| {
        let out = scope.spawn(move || drain(stdout));
        let err = scope.spawn(move || drain(stderr));
        let status = child.wait();
        drop(job);
        Ok(std::process::Output {
            status: status?,
            stdout: out.join().unwrap()?,
            stderr: err.join().unwrap()?,
        })
    })
}

#[test]
fn suspended_child_starts_in_job_and_exits_when_job_closes() {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    const CHILD: &str = "DMRUN_TEST_JOB_CHILD";
    if std::env::var_os(CHILD).is_some() {
        std::thread::sleep(std::time::Duration::from_secs(30));
        return;
    }
    cmd.env(CHILD, "1").args([
        "--exact",
        "job::suspended_child_starts_in_job_and_exits_when_job_closes",
    ]);
    let (mut child, job) = spawn(&mut cmd).unwrap();
    assert!(child.try_wait().unwrap().is_none());
    drop(job);
    let start = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed().as_secs() >= 5 {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child survived job close");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
