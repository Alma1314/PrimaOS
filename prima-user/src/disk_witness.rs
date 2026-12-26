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

pub(crate) fn line(text: &[u8]) {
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
        space_check(fs)?;
        network_check().ok_or(VfsError::Io)?;
        line(b"Q7C|net=1\n");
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

#[inline(never)]
fn space_check(fs: &mut RedoxBackend<RemoteDisk>) -> Result<(), VfsError> {
    let root = fs.root();
    fs.set_charge_domain(1);
    let a = fs.create_file(root, b"quota-a", 0o600)?;
    let before = fs.space_quota().global_usage();
    if fs.write(
        a,
        prima_runtime::protocol::SERVICE_DISK_SPACE_PER_DOMAIN,
        b"x",
    ) != Err(VfsError::NoSpace)
        || fs.size(a)? != 0
        || fs.space_quota().global_usage() != before
        || fs.space_quota().active_reservations() != 0
    {
        return Err(VfsError::Io);
    }
    fs.set_charge_domain(2);
    let b = fs.create_file(root, b"quota-b", 0o600)?;
    if fs.write(b, 0, b"b")? != 1 {
        return Err(VfsError::Io);
    }
    fs.unlink_file(root, b"quota-a")?;
    if fs
        .space_quota()
        .usage(1)
        .is_some_and(|u| u.committed != 0 || u.reserved != 0)
    {
        return Err(VfsError::Io);
    }
    fs.set_charge_domain(1);
    let retry = fs.create_file(root, b"quota-a", 0o600)?;
    if fs.write(retry, 0, b"a")? != 1 {
        return Err(VfsError::Io);
    }
    fs.unlink_file(root, b"quota-a")?;
    fs.unlink_file(root, b"quota-b")?;
    fs.set_charge_domain(0);
    if fs.space_quota().active_reservations() != 0
        || [1, 2].iter().any(|&d| {
            fs.space_quota()
                .usage(d)
                .is_some_and(|u| u.committed != 0 || u.reserved != 0)
        })
    {
        return Err(VfsError::Io);
    }
    line(b"Q7C|space=1\n");
    Ok(())
}

/// disk-test 网络夹具降额上限（每域 3 线字节/1 报文、全局 9/3）：只证明该测试
/// 配置下的域耗尽、另一 owner 进展与释放恢复，严格小于生产网络额度，不是生产
/// 容量证据。
const NET_CHECK_LIMITS: prima_runtime::device::IoQuotaLimits =
    prima_runtime::device::IoQuotaLimits::new([0, 0, 3, 1], [0, 0, 9, 3]);

#[inline(never)]
pub fn network_check() -> Option<()> {
    use prima_runtime::{Capability, protocol::*};
    let mut net = crate::network::Network::with_network_quota(NET_CHECK_LIMITS);
    let cap = Capability::from_raw((1 << 32) | 1).ok()?;
    let request =
        |net: &mut crate::network::Network, client, process, op, handle: u64, arg: u64| {
            net.request(
                client,
                process,
                cap,
                SERVICE_NET_REQUEST_TAG
                    | (op << SERVICE_NET_OP_SHIFT)
                    | (handle << SERVICE_NET_HANDLE_SHIFT)
                    | (1 << SERVICE_NET_SEQUENCE_SHIFT)
                    | arg,
            );
            let reply = net.next_delivery()?;
            let payload = reply.payload;
            net.delivered(reply);
            Some(payload)
        };
    let status = |value: u64| (value >> SERVICE_NET_STATUS_SHIFT) & 255;
    let a = (10u64 << 32) | 1;
    let b = (11u64 << 32) | 4;
    let mut handles = [0; 3];
    let clients = [
        ((4u64 << 32) | 2, a),
        ((5u64 << 32) | 3, a),
        ((6u64 << 32) | 5, b),
    ];
    for (i, (client, process)) in clients.iter().copied().enumerate() {
        let reply = request(&mut net, client, process, SERVICE_NET_OP_OPEN, 0, 0)?;
        if status(reply) != 0 {
            return None;
        }
        handles[i] = (reply >> SERVICE_NET_HANDLE_SHIFT) & 3;
    }
    let begin = |net: &mut crate::network::Network, i: usize| {
        request(
            net,
            clients[i].0,
            clients[i].1,
            SERVICE_NET_OP_SENDTO_BEGIN,
            handles[i],
            1234 | (3 << SERVICE_NET_LEN_SHIFT),
        )
        .map(status)
    };
    if begin(&mut net, 0)? != 0
        || begin(&mut net, 1)? != SERVICE_FILE_ENOSPC
        || begin(&mut net, 2)? != 0
        || net.network_quota_global_in_flight() != (6, 2)
    {
        return None;
    }
    net.drop_client(clients[0].0);
    if begin(&mut net, 1)? != 0 {
        return None;
    }
    net.release_owner(a);
    net.release_owner(b);
    if net.network_quota_global_in_flight() != (0, 0) {
        return None;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use prima_runtime::device::IoDimension;
    use prima_runtime::protocol::{
        SERVICE_NET_QUOTA_GLOBAL_PACKETS, SERVICE_NET_QUOTA_GLOBAL_WIRE,
        SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS, SERVICE_NET_QUOTA_PER_DOMAIN_WIRE,
    };

    #[test]
    fn disk_test_network_fixture_is_lowered_and_domain_isolated() {
        assert!(network_check().is_some());
        assert_eq!(
            NET_CHECK_LIMITS.per_domain[IoDimension::NetWireBytes.index()],
            3
        );
        assert_eq!(
            NET_CHECK_LIMITS.per_domain[IoDimension::NetPackets.index()],
            1
        );
        assert!(
            NET_CHECK_LIMITS.per_domain[IoDimension::NetWireBytes.index()]
                < SERVICE_NET_QUOTA_PER_DOMAIN_WIRE
        );
        assert!(
            NET_CHECK_LIMITS.per_domain[IoDimension::NetPackets.index()]
                < SERVICE_NET_QUOTA_PER_DOMAIN_PACKETS
        );
        assert!(
            NET_CHECK_LIMITS.global[IoDimension::NetWireBytes.index()]
                < SERVICE_NET_QUOTA_GLOBAL_WIRE
        );
        assert!(
            NET_CHECK_LIMITS.global[IoDimension::NetPackets.index()]
                < SERVICE_NET_QUOTA_GLOBAL_PACKETS
        );
    }
}
