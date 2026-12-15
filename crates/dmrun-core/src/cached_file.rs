use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct ArchiveSlice {
    pub file: Arc<File>,
    pub offset: u64,
    pub remaining: u64,
}

impl Read for ArchiveSlice {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.remaining.min(buf.len() as u64) as usize;
        if count == 0 {
            return Ok(0);
        }
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(&*self.file, &mut buf[..count], self.offset)?;
        #[cfg(windows)]
        let n =
            std::os::windows::fs::FileExt::seek_read(&*self.file, &mut buf[..count], self.offset)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.offset += n as u64;
        self.remaining -= n as u64;
        Ok(n)
    }
}

#[derive(Debug, Clone)]
pub enum CachedFile {
    Path(PathBuf),
    Archive(ArchiveSlice),
    Bytes(Arc<Arc<[u8]>>),
}

impl CachedFile {
    pub fn mem_bytes(&self) -> usize {
        match self {
            Self::Bytes(b) => b.len(),
            Self::Path(_) | Self::Archive(_) => 0,
        }
    }
}

impl From<PathBuf> for CachedFile {
    fn from(path: PathBuf) -> Self {
        Self::Path(path)
    }
}

impl From<Arc<[u8]>> for CachedFile {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self::Bytes(Arc::new(bytes))
    }
}

pub const MEMORY_SNAPSHOT_LIMIT: u64 = 256 * 1024;

pub fn open_regular(path: &Path) -> io::Result<Option<(File, u64)>> {
    if !path.metadata()?.is_file() {
        return Ok(None);
    }
    let mut options = File::options();
    options.read(true);
    // A named pipe swapped in after the metadata check must not stall the VM.
    #[cfg(target_os = "linux")]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    #[cfg(windows)]
    if !win32::is_disk(&file) { return Ok(None); }
    let meta = file.metadata()?;
    Ok(meta.is_file().then_some((file, meta.len())))
}

impl CachedFile {
    pub fn archive(file: Arc<File>, offset: u64, len: u64) -> io::Result<Self> {
        offset.checked_add(len).ok_or(io::ErrorKind::InvalidInput)?;
        Ok(Self::Archive(ArchiveSlice {
            file,
            offset,
            remaining: len,
        }))
    }

    pub fn snapshot(path: &Path) -> io::Result<Self> {
        let (mut file, len) = open_regular(path)?
            .ok_or_else(|| io::Error::other("resource is not a regular file"))?;
        if len <= MEMORY_SNAPSHOT_LIMIT {
            let mut bytes = vec![0; len as usize];
            file.read_exact(&mut bytes)?;
            return Ok(Self::from(Arc::<[u8]>::from(bytes)));
        }
        let mut archive = tempfile::tempfile()?;
        if io::copy(&mut file.take(len), &mut archive)? != len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Self::archive(Arc::new(archive), 0, len)
    }

    pub fn reader(&self) -> io::Result<(Box<dyn Read + Send>, u64)> {
        match self {
            Self::Path(path) => {
                let (file, len) = open_regular(path)?
                    .ok_or_else(|| io::Error::other("resource is not a regular file"))?;
                Ok((Box::new(file.take(len)), len))
            }
            Self::Archive(slice) => Ok((Box::new(slice.clone()), slice.remaining)),
            Self::Bytes(bytes) => Ok((
                Box::new(io::Cursor::new(bytes.as_ref().clone())),
                bytes.len() as u64,
            )),
        }
    }

    pub fn read_vec(&self, max: usize) -> io::Result<Vec<u8>> {
        let (mut reader, len) = self.reader()?;
        if len > max as u64 {
            return Err(io::Error::other("resource exceeds size limit"));
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(len as usize)
            .map_err(io::Error::other)?;
        bytes.resize(len as usize, 0);
        reader.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    pub fn read_limited(&self, max: usize) -> io::Result<Arc<[u8]>> {
        if let Self::Bytes(bytes) = self {
            if bytes.len() > max {
                return Err(io::Error::other("resource exceeds size limit"));
            }
            return Ok(bytes.as_ref().clone());
        }
        self.read_vec(max).map(Into::into)
    }
}

/// Keep only weak handles here. The outer Arc lets the payload allocation
/// disappear with the last session, even while its hash slot is still occupied.
#[derive(Default)]
pub struct ResourcePool {
    hasher: foldhash::fast::RandomState,
    slots: Vec<std::sync::Weak<Arc<[u8]>>>,
}

impl ResourcePool {
    pub fn share(&mut self, file: &mut CachedFile) {
        use std::hash::BuildHasher;
        let CachedFile::Bytes(bytes) = file else {
            return;
        };
        const SLOTS: usize = 4096;
        if self.slots.is_empty() {
            self.slots.resize_with(SLOTS, std::sync::Weak::new);
        }
        let slot = &mut self.slots[self.hasher.hash_one(&***bytes) as usize % SLOTS];
        if let Some(previous) = slot.upgrade() {
            if previous == *bytes {
                *bytes = previous;
                return;
            }
        }
        *slot = Arc::downgrade(bytes);
    }
}

#[cfg(windows)]
pub mod win32 {
    use super::*;
    use std::os::windows::io::{AsRawHandle, RawHandle};

    #[repr(C)]
    #[derive(Default)]
    struct FileInfo {
        attributes: u32,
        created: [u32; 2],
        accessed: [u32; 2],
        written: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }

    const _: () = assert!(size_of::<FileInfo>() == 52);

    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileType(handle: RawHandle) -> u32;
        fn GetFileInformationByHandle(handle: RawHandle, info: *mut FileInfo) -> i32;
    }

    pub(super) fn is_disk(file: &File) -> bool {
        // SAFETY: the borrowed file stays open throughout the call.
        unsafe { GetFileType(file.as_raw_handle()) == 1 } // FILE_TYPE_DISK
    }

    /// Volume, file index, last write FILETIME and size of the opened object.
    pub fn stamp(file: &File) -> io::Result<(u32, u64, u64, u64)> {
        let mut info = FileInfo::default();
        // SAFETY: FileInfo matches BY_HANDLE_FILE_INFORMATION, including FILETIME alignment.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let pair = |hi: u32, lo: u32| (u64::from(hi) << 32) | u64::from(lo);
        Ok((info.volume, pair(info.index_high, info.index_low),
            pair(info.written[1], info.written[0]), pair(info.size_high, info.size_low)))
    }
}
