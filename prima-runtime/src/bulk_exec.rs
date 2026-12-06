//! The same native OpenFiles operations behind a checked, private batch snapshot.
use crate::{
    bulk::{
        self, DIRFD_ROOT, MAX_PATH, NEUTRAL_STAT_BYTES, OPEN_ACCESS_MASK, OPEN_APPEND, OPEN_CREATE,
        OPEN_DIRECTORY, OPEN_EXCLUSIVE, OPEN_TRUNCATE, PAGE_BYTES, Request, STAT_NOFOLLOW,
        WIRE_FD_BASE,
    },
    vfs::{
        self, AccessMode, FileInfo, HandleId, NodeBackend, NodeKind, OpenFiles, OpenFlags,
        SeekFrom, VfsError, View,
    },
};

/// Protocol validation is batch-atomic; file effects are ordered per operation.
/// An error in one operation does not roll back or replay earlier operations.
/// `OPEN` returns the wire fd, so a client that needs its result must submit it
/// in a separate batch; later descriptors in the same batch cannot use it.
pub fn execute<S: NodeBackend, const N: usize>(
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    page: &mut [u8; PAGE_BYTES],
    sequence: u64,
    error_status: impl Fn(VfsError) -> u32,
) -> Result<(), bulk::Invalid> {
    execute_with(
        files,
        storage,
        view,
        page,
        sequence,
        error_status,
        bulk::validate,
    )
}

/// P3 v2 variant: the page header is the full `ordinal + 1`, not a v1
/// `MAX_SEQUENCE`-bounded replay counter.
pub fn execute_version_2<S: NodeBackend, const N: usize>(
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    page: &mut [u8; PAGE_BYTES],
    sequence: u64,
    error_status: impl Fn(VfsError) -> u32,
) -> Result<(), bulk::Invalid> {
    execute_with(
        files,
        storage,
        view,
        page,
        sequence,
        error_status,
        bulk::validate_version_2,
    )
}

fn execute_with<S: NodeBackend, const N: usize>(
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    page: &mut [u8; PAGE_BYTES],
    sequence: u64,
    error_status: impl Fn(VfsError) -> u32,
    validate: impl Fn(
        &[u8; PAGE_BYTES],
        u64,
    ) -> Result<([Request; bulk::MAX_OPS], usize), bulk::Invalid>,
) -> Result<(), bulk::Invalid> {
    let (requests, count) = validate(page, sequence)?;
    for (i, request) in requests[..count].iter().enumerate() {
        let result = apply(files, storage, view, page, *request);
        let (status, count) = match result {
            Ok(count) => (0, count as u32),
            Err(error) => (error_status(error), 0),
        };
        bulk::complete(page, i, status, count);
    }
    Ok(())
}

fn apply<S: NodeBackend, const N: usize>(
    files: &mut OpenFiles<N>,
    storage: &mut S,
    view: View,
    page: &mut [u8; PAGE_BYTES],
    request: Request,
) -> Result<usize, VfsError> {
    let handle = || {
        request
            .fd
            .checked_sub(WIRE_FD_BASE)
            .map(|index| HandleId(index as usize))
            .ok_or(VfsError::BadHandle)
    };
    match request.op {
        Request::READ => {
            let data = &mut page[request.data..request.data + request.length];
            data.fill(0);
            let handle = handle()?;
            match files.info(storage, handle) {
                Ok(info) if info.kind == NodeKind::Directory => {
                    files.read_directory_bytes(storage, handle, data)
                }
                Ok(_) => files.read(storage, handle, data),
                Err(error) => Err(error),
            }
        }
        Request::WRITE => {
            let data = &page[request.data..request.data + request.length];
            let handle = handle()?;
            write_partial(data, 3, |_, bytes| files.write(storage, handle, bytes))
        }
        Request::READ_AT => {
            let data = &mut page[request.data..request.data + request.length];
            data.fill(0);
            files.read_at(storage, handle()?, request.offset, data)
        }
        Request::WRITE_AT => {
            let data = &page[request.data..request.data + request.length];
            let handle = handle()?;
            write_partial(data, 2, |at, bytes| {
                files.write_at(storage, handle, request.offset + at as u64, bytes)
            })
        }
        Request::OPEN => {
            let start = start_dir(files, storage, request.fd, view.root)?;
            let path = &page[request.data..request.data + request.length];
            let (id, _) = files.open_in(storage, view, start, path, open_flags(request.offset)?)?;
            Ok(id.0 + WIRE_FD_BASE as usize)
        }
        Request::STAT => {
            let info = files.info(storage, handle()?)?;
            let out = &mut page[request.data..request.data + NEUTRAL_STAT_BYTES];
            encode_stat(&info, out);
            Ok(NEUTRAL_STAT_BYTES)
        }
        Request::CLOSE => {
            files.close(storage, handle()?)?;
            Ok(0)
        }
        Request::GETDENTS => {
            let out = &mut page[request.data..request.data + request.length];
            getdents(files, storage, handle()?, out)
        }
        Request::LSEEK => {
            let from = match request.length {
                0 => SeekFrom::Start(request.offset as i64),
                1 => SeekFrom::Current(request.offset as i64),
                2 => SeekFrom::End(request.offset as i64),
                _ => return Err(VfsError::Invalid),
            };
            let next = files.seek(storage, handle()?, from)?;
            u32::try_from(next)
                .map(|next| next as usize)
                .map_err(|_| VfsError::Invalid)
        }
        Request::STAT_PATH => {
            let start = start_dir(files, storage, request.fd, view.root)?;
            let path = &page[request.data..request.data + request.length];
            let node = if request.offset & STAT_NOFOLLOW != 0 {
                vfs::resolve_link_in(storage, view, start, path)?
            } else {
                vfs::resolve_in(storage, view, start, path)?
            };
            let info = vfs::metadata(storage, node)?;
            let at = request.data + MAX_PATH;
            encode_stat(&info, &mut page[at..at + NEUTRAL_STAT_BYTES]);
            Ok(NEUTRAL_STAT_BYTES)
        }
        _ => Err(VfsError::Invalid),
    }
}

fn start_dir<S: NodeBackend, const N: usize>(
    files: &OpenFiles<N>,
    storage: &mut S,
    fd: u8,
    view_root: vfs::NodeId,
) -> Result<vfs::NodeId, VfsError> {
    if fd == DIRFD_ROOT {
        return Ok(view_root);
    }
    let index = fd.checked_sub(WIRE_FD_BASE).ok_or(VfsError::BadHandle)?;
    let info = files.info(storage, HandleId(index as usize))?;
    if info.kind != NodeKind::Directory {
        return Err(VfsError::NotDir);
    }
    Ok(info.id)
}

fn open_flags(bits: u64) -> Result<OpenFlags, VfsError> {
    let access = match bits & OPEN_ACCESS_MASK {
        0 => AccessMode::ReadOnly,
        1 => AccessMode::WriteOnly,
        2 => AccessMode::ReadWrite,
        _ => return Err(VfsError::Invalid),
    };
    Ok(OpenFlags {
        access,
        create: bits & OPEN_CREATE != 0,
        exclusive: bits & OPEN_EXCLUSIVE != 0,
        truncate: bits & OPEN_TRUNCATE != 0,
        append: bits & OPEN_APPEND != 0,
        directory: bits & OPEN_DIRECTORY != 0,
    })
}

/// Return only whole directory records; rewind the store cursor past any
/// partial record so the next request sees it again.
fn getdents<S: NodeBackend, const N: usize>(
    files: &mut OpenFiles<N>,
    storage: &mut S,
    handle: HandleId,
    out: &mut [u8],
) -> Result<usize, VfsError> {
    if out.len() > bulk::DATA_BYTES {
        return Err(VfsError::Invalid);
    }
    let mut chunk = [0u8; bulk::DATA_BYTES];
    let read = files.read_directory_bytes(storage, handle, &mut chunk[..out.len()])?;
    let mut whole = 0;
    while whole < read {
        if whole + 4 > read {
            break;
        }
        let name_len = chunk[whole + 3] as usize;
        let record = 4 + name_len;
        if whole + record > read {
            break;
        }
        whole += record;
    }
    if whole == 0 {
        if read != 0 {
            files.seek(storage, handle, SeekFrom::Current(-(read as i64)))?;
        }
        return Ok(0);
    }
    if whole < read {
        files.seek(storage, handle, SeekFrom::Current(-((read - whole) as i64)))?;
    }
    out[..whole].copy_from_slice(&chunk[..whole]);
    Ok(whole)
}

fn encode_stat(info: &FileInfo, out: &mut [u8]) {
    out[0..4].copy_from_slice(&info.id.to_le_bytes());
    out[4] = info.kind.as_raw();
    out[5..7].copy_from_slice(&info.mode.to_le_bytes());
    out[7] = 0;
    out[8..16].copy_from_slice(&info.size.to_le_bytes());
}

// A full write is normally one VFS operation. On ENOSPC preserve the previous
// adapter's partial-progress behavior using its old quanta, entirely inside
// the service: retrying a rejected capacity check has no file-data effect.
fn write_partial(
    data: &[u8],
    quantum: usize,
    mut write: impl FnMut(usize, &[u8]) -> Result<usize, VfsError>,
) -> Result<usize, VfsError> {
    match write(0, data) {
        Err(VfsError::NoSpace) if data.len() > quantum => {}
        result => return result,
    }
    let mut done = 0;
    while done < data.len() {
        let bytes = &data[done..data.len().min(done + quantum)];
        match write(done, bytes) {
            Ok(count) => {
                done += count;
                if count < bytes.len() {
                    break;
                }
            }
            Err(_) if done != 0 => return Ok(done),
            Err(error) => return Err(error),
        }
    }
    Ok(done)
}
