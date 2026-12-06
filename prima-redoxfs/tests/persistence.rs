//! Actual RedoxFS transactions over a volatile write cache; power loss drops it.
use prima_redoxfs::{BLOCK_SIZE, Disk, RedoxBackend};
use prima_runtime::vfs::{BackendFiles, FileBackend, InstanceEpoch, VfsError};
use std::{cell::RefCell, rc::Rc};
use syscall::error::{EIO, Error, Result};

#[derive(Clone)]
struct Cached(Rc<RefCell<State>>);
struct State {
    durable: Vec<u8>,
    pending: Vec<u8>,
    events: Vec<Option<u64>>, // Some(block)=write, None=barrier
    fail: Option<usize>,
    lose_ack: bool,
}
impl Cached {
    fn new() -> Self {
        let bytes = vec![0; 16 * 1024 * 1024];
        Self(Rc::new(RefCell::new(State {
            durable: bytes.clone(),
            pending: bytes,
            events: Vec::new(),
            fail: None,
            lose_ack: false,
        })))
    }
    fn arm(&self, event: Option<usize>) {
        let mut s = self.0.borrow_mut();
        s.events.clear();
        s.fail = event;
    }
    fn power_loss(&self) {
        let mut s = self.0.borrow_mut();
        s.pending = s.durable.clone();
        s.fail = None;
    }
}
impl Disk for Cached {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        let s = self.0.borrow();
        let start = (block * BLOCK_SIZE) as usize;
        out.copy_from_slice(
            s.pending
                .get(start..start + out.len())
                .ok_or(Error::new(EIO))?,
        );
        Ok(out.len())
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        let mut s = self.0.borrow_mut();
        let start = (block * BLOCK_SIZE) as usize;
        s.pending
            .get_mut(start..start + data.len())
            .ok_or(Error::new(EIO))?
            .copy_from_slice(data);
        let event = s.events.len();
        s.events.push(Some(block));
        if s.fail == Some(event) {
            return Err(Error::new(EIO));
        }
        Ok(data.len())
    }
    fn sync(&mut self) -> Result<()> {
        let mut s = self.0.borrow_mut();
        let event = s.events.len();
        s.events.push(None);
        if s.fail == Some(event) {
            if s.lose_ack {
                s.durable = s.pending.clone();
            }
            return Err(Error::new(EIO));
        }
        s.durable = s.pending.clone();
        Ok(())
    }
    fn size(&mut self) -> Result<u64> {
        Ok(self.0.borrow().pending.len() as u64)
    }
}
fn baseline() -> (Cached, Vec<u8>) {
    let disk = Cached::new();
    let mut fs = RedoxBackend::create(disk.clone(), InstanceEpoch(1)).unwrap();
    let file = fs.create_file(fs.root(), b"target", 0o600).unwrap();
    fs.write(file, 0, b"old").unwrap();
    let guard = fs.create_file(fs.root(), b"guard", 0o600).unwrap();
    fs.write(guard, 0, b"untouched").unwrap();
    fs.sync().unwrap();
    (disk.clone(), disk.0.borrow().durable.clone())
}
#[test]
fn commit_orders_data_barrier_header_barrier_and_survives_power_loss() {
    let (disk, _) = baseline();
    let mut fs = RedoxBackend::open(disk.clone(), InstanceEpoch(2)).unwrap();
    let file = fs.lookup(fs.root(), b"target").unwrap().unwrap();
    disk.arm(None);
    assert_eq!(fs.write(file, 0, &[0x5a; 8193]), Ok(8193));
    let events = disk.0.borrow().events.clone();
    assert_eq!(events.iter().filter(|event| event.is_none()).count(), 2);
    assert_eq!(events[events.len() - 3], None);
    assert!(events[events.len() - 2].is_some_and(|block| block < redoxfs::HEADER_RING));
    assert_eq!(events[events.len() - 1], None);
    assert!(
        events[..events.len() - 3]
            .iter()
            .all(|event| event.is_some_and(|block| block >= redoxfs::HEADER_RING))
    );
    drop(fs);
    disk.power_loss();
    let mut fs = RedoxBackend::open(disk, InstanceEpoch(3)).unwrap();
    assert_eq!(fs.read(file, 0, &mut [0; 3]), Err(VfsError::Stale));
    let file = fs.lookup(fs.root(), b"target").unwrap().unwrap();
    let mut out = [0; 8193];
    assert_eq!(fs.read(file, 0, &mut out), Ok(8193));
    assert_eq!(out, [0x5a; 8193]);
}
#[test]
fn every_write_and_barrier_failure_poison_without_ofd_progress_and_reopens_old_or_new() {
    let (disk, seed) = baseline();
    let mut fs = RedoxBackend::open(disk.clone(), InstanceEpoch(2)).unwrap();
    let file = fs.lookup(fs.root(), b"target").unwrap().unwrap();
    disk.arm(None);
    fs.write(file, 0, &[0x5a; 8193]).unwrap();
    let events = disk.0.borrow().events.len();
    drop(fs);
    for (cut, lose_ack) in (0..events).flat_map(|cut| [(cut, false), (cut, true)]) {
        {
            let mut s = disk.0.borrow_mut();
            s.lose_ack = lose_ack;
            s.durable = seed.clone();
            s.pending = seed.clone();
        }
        let mut fs = RedoxBackend::open(disk.clone(), InstanceEpoch(2)).unwrap();
        let file = fs.lookup(fs.root(), b"target").unwrap().unwrap();
        let mut ofds = BackendFiles::<_, 1>::new(fs);
        let (handle, _) = ofds.open(file.object).unwrap();
        disk.arm(Some(cut));
        assert_eq!(
            ofds.write(handle, &[0x5a; 8193]),
            Err(VfsError::Io),
            "event {cut}"
        );
        assert_eq!(ofds.offset(handle), Ok(0));
        assert!(ofds.backend().failed());
        let count = disk.0.borrow().events.len();
        assert_eq!(ofds.write(handle, b"retry"), Err(VfsError::Io));
        assert_eq!(disk.0.borrow().events.len(), count);
        drop(ofds);
        disk.power_loss();
        let mut fs = RedoxBackend::open(disk.clone(), InstanceEpoch(3)).unwrap();
        let file = fs.lookup(fs.root(), b"target").unwrap().unwrap();
        let mut out = [0; 8193];
        let n = fs.read(file, 0, &mut out).unwrap();
        if lose_ack && cut + 1 == events {
            assert_eq!(n, 8193, "durable commit with lost acknowledgement");
            assert_eq!(out, [0x5a; 8193]);
        } else {
            assert_eq!(n, 3, "event {cut}");
            assert_eq!(&out[..3], b"old");
        }
        let guard = fs.lookup(fs.root(), b"guard").unwrap().unwrap();
        assert_eq!(fs.read(guard, 0, &mut out), Ok(9));
        assert_eq!(&out[..9], b"untouched");
    }
}

struct NoBarrier(Cached);
impl Disk for NoBarrier {
    unsafe fn read_at(&mut self, block: u64, out: &mut [u8]) -> Result<usize> {
        unsafe { self.0.read_at(block, out) }
    }
    unsafe fn write_at(&mut self, block: u64, data: &[u8]) -> Result<usize> {
        unsafe { self.0.write_at(block, data) }
    }
    fn size(&mut self) -> Result<u64> {
        self.0.size()
    }
}
#[test]
fn adapter_without_durability_barrier_cannot_acknowledge_a_commit() {
    let (disk, _) = baseline();
    // Mount cleanup itself can commit allocator/release state. It must reject
    // an adapter without a barrier before publishing a usable instance.
    assert!(matches!(
        RedoxBackend::open(NoBarrier(disk.clone()), InstanceEpoch(2)),
        Err(VfsError::Io)
    ));
    disk.power_loss();
    let mut fs = RedoxBackend::open(disk, InstanceEpoch(3)).unwrap();
    let file = fs.lookup(fs.root(), b"target").unwrap().unwrap();
    let mut out = [0; 3];
    assert_eq!(fs.read(file, 0, &mut out), Ok(3));
    assert_eq!(&out, b"old");
}
