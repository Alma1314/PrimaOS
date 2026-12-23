//! Host-only RedoxFS migration witnesses. RAM completion is not durable storage.
// Historical FS-R2 byte adapter contract, kept local after runtime migration.
trait Storage {
    fn read(&mut self, offset: usize, out: &mut [u8]) -> bool;
    fn write(&mut self, offset: usize, data: &[u8]) -> bool;
}
use redoxfs::{BLOCK_SIZE, Disk, FileSystem, Node, TreePtr};
use std::{cell::RefCell, rc::Rc};
use syscall::error::{EIO, ENOENT, Error, Result};

#[derive(Clone)]
struct MemoryDisk(Rc<RefCell<Memory>>);

struct Memory {
    bytes: Vec<u8>,
    fail_writes: bool,
}

impl MemoryDisk {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(Memory {
            bytes: vec![0; 16 * 1024 * 1024],
            fail_writes: false,
        })))
    }

    fn range(block: u64, length: usize) -> Result<std::ops::Range<usize>> {
        let start = block
            .checked_mul(BLOCK_SIZE)
            .and_then(|offset| usize::try_from(offset).ok())
            .ok_or(Error::new(EIO))?;
        let end = start.checked_add(length).ok_or(Error::new(EIO))?;
        Ok(start..end)
    }
}

impl Disk for MemoryDisk {
    // Safety: the upstream interface requires unsafe methods; this test backend
    // only copies checked slice ranges and has no DMA or raw-pointer access.
    unsafe fn read_at(&mut self, block: u64, buffer: &mut [u8]) -> Result<usize> {
        let memory = self.0.borrow();
        let source = memory
            .bytes
            .get(Self::range(block, buffer.len())?)
            .ok_or(Error::new(EIO))?;
        buffer.copy_from_slice(source);
        Ok(buffer.len())
    }

    unsafe fn write_at(&mut self, block: u64, buffer: &[u8]) -> Result<usize> {
        let mut memory = self.0.borrow_mut();
        if memory.fail_writes {
            return Err(Error::new(EIO));
        }
        let destination = memory
            .bytes
            .get_mut(Self::range(block, buffer.len())?)
            .ok_or(Error::new(EIO))?;
        destination.copy_from_slice(buffer);
        Ok(buffer.len())
    }

    fn size(&mut self) -> Result<u64> {
        Ok(self.0.borrow().bytes.len() as u64)
    }
}

#[test]
fn larger_tree_and_file_survive_reopen() {
    let disk = MemoryDisk::new();
    let mut fs = FileSystem::create(disk.clone(), None, 1, 0).unwrap();
    let root = TreePtr::<Node>::root();
    let expected: Vec<u8> = (0..65536).map(|index| (index % 251) as u8).collect();
    for index in 0..40 {
        fs.tx(|tx| tx.create_node(root, &format!("file{index}"), Node::MODE_FILE | 0o600, 1, 0))
            .unwrap();
    }
    fs.tx(|tx| {
        let file = tx.find_node(root, "file0")?;
        assert_eq!(
            tx.write_node(file.ptr(), 0, &expected, 2, 0)?,
            expected.len()
        );
        tx.rename_node(root, "file0", root, "renamed")
    })
    .unwrap();
    drop(fs);

    let mut reopened = FileSystem::open(disk, None, Some(0), true).unwrap();
    reopened
        .tx(|tx| {
            let mut children = Vec::new();
            tx.child_nodes(root, &mut children)?;
            assert_eq!(children.len(), 40);
            assert_eq!(tx.find_node(root, "file0").unwrap_err().errno, ENOENT);
            let file = tx.find_node(root, "renamed")?;
            let mut actual = vec![0; expected.len()];
            assert_eq!(
                tx.read_node(file.ptr(), 0, &mut actual, 2, 0)?,
                actual.len()
            );
            assert_eq!(actual, expected);
            Ok(())
        })
        .unwrap();
}

#[test]
fn unlinked_file_remains_until_last_close() {
    let mut fs = FileSystem::create(MemoryDisk::new(), None, 1, 0).unwrap();
    let root = TreePtr::<Node>::root();
    let file = fs
        .tx(|tx| {
            let file = tx.create_node(root, "held", Node::MODE_FILE | 0o600, 1, 0)?;
            tx.write_node(file.ptr(), 0, b"retained", 1, 0)?;
            tx.on_open_node(file.ptr())?;
            Ok(file.ptr())
        })
        .unwrap();
    fs.tx(|tx| {
        tx.remove_node(root, "held", Node::MODE_FILE)?;
        Ok(())
    })
    .unwrap();
    fs.tx(|tx| {
        assert_eq!(tx.find_node(root, "held").unwrap_err().errno, ENOENT);
        let mut actual = [0; 8];
        assert_eq!(tx.read_node(file, 0, &mut actual, 1, 0)?, 8);
        assert_eq!(&actual, b"retained");
        tx.on_close_node(file)
    })
    .unwrap();
    assert!(fs.tx(|tx| tx.read_tree(file)).is_err());
}

#[test]
fn rejected_transaction_and_failed_first_write_do_not_publish_names() {
    let disk = MemoryDisk::new();
    let mut fs = FileSystem::create(disk.clone(), None, 1, 0).unwrap();
    let root = TreePtr::<Node>::root();
    let rejected: Result<()> = fs.tx(|tx| {
        tx.create_node(root, "aborted", Node::MODE_FILE | 0o600, 1, 0)?;
        Err(Error::new(EIO))
    });
    assert_eq!(rejected.unwrap_err().errno, EIO);
    disk.0.borrow_mut().fail_writes = true;
    let failed = fs.tx(|tx| tx.create_node(root, "io-failed", Node::MODE_FILE | 0o600, 1, 0));
    assert_eq!(failed.unwrap_err().errno, EIO);
    disk.0.borrow_mut().fail_writes = false;
    // Discard the instance after commit I/O failure; in-place retry is not claimed.
    drop(fs);
    let mut reopened = FileSystem::open(disk, None, Some(0), true).unwrap();
    reopened
        .tx(|tx| {
            for name in ["aborted", "io-failed"] {
                assert_eq!(tx.find_node(root, name).unwrap_err().errno, ENOENT);
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn invalid_header_is_rejected_without_formatting() {
    let disk = MemoryDisk::new();
    let before = disk.0.borrow().bytes.clone();
    assert!(FileSystem::open(disk.clone(), None, Some(0), false).is_err());
    assert_eq!(disk.0.borrow().bytes, before);
    assert!(MemoryDisk::range(u64::MAX, 4096).is_err());
}

/// FS-R2 adapter witness: RedoxFS Disk over Prima's offset-based `Storage`.
struct PrimaMemory {
    bytes: Vec<u8>,
    fail_writes: bool,
}

impl Storage for PrimaMemory {
    fn read(&mut self, offset: usize, out: &mut [u8]) -> bool {
        if let Some(source) = self.bytes.get(offset..offset.saturating_add(out.len())) {
            out.copy_from_slice(source);
            true
        } else {
            false
        }
    }

    fn write(&mut self, offset: usize, data: &[u8]) -> bool {
        if self.fail_writes {
            return false;
        }
        if let Some(target) = self
            .bytes
            .get_mut(offset..offset.saturating_add(data.len()))
        {
            target.copy_from_slice(data);
            true
        } else {
            false
        }
    }
}

#[derive(Clone)]
struct PrimaDisk(Rc<RefCell<PrimaMemory>>);

impl PrimaDisk {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(PrimaMemory {
            bytes: vec![0; 16 * 1024 * 1024],
            fail_writes: false,
        })))
    }

    fn range(block: u64, length: usize) -> Result<std::ops::Range<usize>> {
        let start = block
            .checked_mul(BLOCK_SIZE)
            .and_then(|offset| usize::try_from(offset).ok())
            .ok_or(Error::new(EIO))?;
        let end = start.checked_add(length).ok_or(Error::new(EIO))?;
        Ok(start..end)
    }
}

impl Disk for PrimaDisk {
    // Safety: checked block ranges only; no DMA or raw pointers.
    unsafe fn read_at(&mut self, block: u64, buffer: &mut [u8]) -> Result<usize> {
        let mut memory = self.0.borrow_mut();
        let range = Self::range(block, buffer.len())?;
        if memory.read(range.start, buffer) {
            Ok(buffer.len())
        } else {
            Err(Error::new(EIO))
        }
    }

    unsafe fn write_at(&mut self, block: u64, buffer: &[u8]) -> Result<usize> {
        let mut memory = self.0.borrow_mut();
        let range = Self::range(block, buffer.len())?;
        if memory.write(range.start, buffer) {
            Ok(buffer.len())
        } else {
            Err(Error::new(EIO))
        }
    }

    fn size(&mut self) -> Result<u64> {
        Ok(self.0.borrow().bytes.len() as u64)
    }
}

#[test]
fn prima_storage_disk_supports_create_write_and_reopen() {
    let disk = PrimaDisk::new();
    let mut fs = FileSystem::create(disk.clone(), None, 1, 0).unwrap();
    let root = TreePtr::<Node>::root();
    fs.tx(|tx| {
        let file = tx.create_node(root, "prima", Node::MODE_FILE | 0o600, 1, 0)?;
        assert_eq!(tx.write_node(file.ptr(), 0, b"storage", 1, 0)?, 7);
        Ok(())
    })
    .unwrap();
    drop(fs);

    let mut reopened = FileSystem::open(disk, None, Some(0), true).unwrap();
    reopened
        .tx(|tx| {
            let file = tx.find_node(root, "prima")?;
            let mut actual = [0; 7];
            assert_eq!(tx.read_node(file.ptr(), 0, &mut actual, 1, 0)?, 7);
            assert_eq!(&actual, b"storage");
            Ok(())
        })
        .unwrap();
}

#[test]
fn prima_storage_write_failure_is_eio_and_does_not_publish_names() {
    let disk = PrimaDisk::new();
    let mut fs = FileSystem::create(disk.clone(), None, 1, 0).unwrap();
    let root = TreePtr::<Node>::root();
    disk.0.borrow_mut().fail_writes = true;
    let failed = fs.tx(|tx| tx.create_node(root, "io-failed", Node::MODE_FILE | 0o600, 1, 0));
    assert_eq!(failed.unwrap_err().errno, EIO);
    disk.0.borrow_mut().fail_writes = false;
    drop(fs);

    let mut reopened = FileSystem::open(disk, None, Some(0), true).unwrap();
    reopened
        .tx(|tx| {
            assert_eq!(tx.find_node(root, "io-failed").unwrap_err().errno, ENOENT);
            Ok(())
        })
        .unwrap();
}
