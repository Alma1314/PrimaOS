//! Scoped real-disk witness, compiled only for test-storage, inside the real Store.
use prima_redoxfs::{RedoxBackend, remote::RemoteDisk};
use prima_runtime::{
    Runtime,
    vfs::{FileBackend, NodeBackend, VfsError},
};

pub fn read_only() {
    line(b"FSR3DIAG|readonly=1\n");
}

pub fn diagnostic(code: u8) {
    line(b"FSR3DIAG|");
    line(&[b'0' + code / 10, b'0' + code % 10, b'\n']);
}

fn line(text: &[u8]) {
    let rt = Runtime::x86_64();
    if let Ok(serial) = rt.dev_ioport_create(0x3f8, 8) {
        for &byte in text {
            let _ = rt.dev_ioport_out(serial, 0x3f8, byte);
        }
        let _ = rt.dev_destroy(serial);
        let _ = rt.cap_drop(serial);
    }
}
pub fn finish(text: &[u8]) -> ! {
    line(text);
    let rt = Runtime::x86_64();
    if let Ok(exit) = rt.dev_ioport_create(0xf4, 4) {
        let _ = rt.dev_ioport_out32(exit, 0xf4, 0x10);
    }
    loop {
        core::hint::spin_loop();
    }
}
pub fn run(fs: &mut RedoxBackend<RemoteDisk>) {
    match exercise(fs) {
        Ok(text) => finish(text),
        Err(_) => finish(b"FSR3|operation_error=1\n"),
    }
}
fn pattern() -> [u8; 8193] {
    core::array::from_fn(|i| (i.wrapping_mul(31) ^ (i >> 7) ^ 0x5a) as u8)
}
fn exercise(fs: &mut RedoxBackend<RemoteDisk>) -> Result<&'static [u8], VfsError> {
    let root = fs.root();
    let mode_file = fs.lookup(root, b"fsr3-mode")?.ok_or(VfsError::NoEnt)?;
    let mut mode = [0];
    if fs.read(mode_file, 0, &mut mode)? != 1 {
        return Err(VfsError::Io);
    }
    let data = pattern();
    if mode[0] == 0 {
        if let Some(file) = fs.lookup(root, b"persist")? {
            let mut out = [0; 8193];
            if fs.read(file, 0, &mut out)? != out.len()
                || out != data
                || fs.size(file)? != data.len() as u64
                || fs.lookup(root, b"pending")?.is_some()
                || NodeBackend::read_node(
                    fs,
                    u32::try_from(file.object.raw() - 1).map_err(|_| VfsError::Invalid)?,
                )?
                .mode
                    != 0o640
            {
                return Err(VfsError::Io);
            }
            return Ok(b"FSR3|reopen=1;bytes=8193;rename=1;mode=1\n");
        }
        let file = fs.create_file(root, b"pending", 0o640)?;
        let file = fs.open(file.object)?;
        if fs.write(file, 0, &data)? != data.len() {
            return Err(VfsError::Io);
        }
        fs.close(file)?;
        fs.rename(root, b"pending", root, b"persist")?;
        fs.sync()?;
        Ok(b"FSR3|write=1;bytes=8193;sync=1\n")
    } else if (1..=4).contains(&mode[0]) {
        if fs.lookup(root, b"armed")?.is_some() {
            let file = fs.lookup(root, b"target")?.ok_or(VfsError::NoEnt)?;
            let mut out = [0; 8193];
            let n = fs.read(file, 0, &mut out)?;
            let new = n == data.len() && out == data;
            let old = n == 3 && &out[..3] == b"old";
            if match mode[0] {
                1 | 2 => !old,
                3 => !old && !new,
                4 => !new,
                _ => true,
            } {
                return Err(VfsError::Io);
            }
            return Ok(b"FSR3|recover=1;consistent=1\n");
        }
        let file = fs.create_file(root, b"target", 0o600)?;
        fs.write(file, 0, b"old")?;
        fs.create_file(root, b"armed", 0o600)?;
        fs.sync()?;
        fs.disk_mut_for_probe().arm_cut(mode[0]);
        fs.write(file, 0, &data)?;
        Err(VfsError::Io) // Every configured cut must terminate before success.
    } else {
        Err(VfsError::Invalid)
    }
}
