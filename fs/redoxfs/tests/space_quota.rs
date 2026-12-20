//! DG-3-4：RedoxFS 已分配块空间配额（真实文件系统块）host 反例。
#![cfg(feature = "host")]

use prima_redoxfs::test_support::{TrackedDisk, fixture};
use prima_redoxfs::{BLOCK_SIZE, RedoxBackend};
use prima_runtime::device::SpaceQuotaLimits;
use prima_runtime::vfs::{FileBackend, NodeBackend, VfsError};

fn enable(fs: &mut RedoxBackend<TrackedDisk>, per_blocks: u64, global_blocks: u64) {
    fs.enable_space_quota(SpaceQuotaLimits::new(
        per_blocks * BLOCK_SIZE,
        global_blocks * BLOCK_SIZE,
    ))
    .unwrap();
}

#[test]
fn quota_charges_creator_domain_and_isolates_another_domain() {
    let mut fs = fixture();
    enable(&mut fs, 24, 200);
    fs.set_charge_domain(1);
    let a = fs.create_file(fs.root(), b"a", 0o600).unwrap();
    let created = fs.space_quota().usage(1).unwrap().committed;
    assert!(created >= BLOCK_SIZE);

    // 32 KiB 数据在域 1 的余额内可写完；占用的块计入创建域。
    let data = vec![0x5a; 32 * 1024];
    assert_eq!(fs.write(a, 0, &data).unwrap(), data.len());
    let used1 = fs.space_quota().usage(1).unwrap().committed;
    assert!(used1 > created);

    // 另一域仍可创建并写入；域 1 超出局部上限被拒且无半写。
    fs.set_charge_domain(2);
    let b = fs.create_file(fs.root(), b"b", 0o600).unwrap();
    assert_eq!(fs.write(b, 0, &data).unwrap(), data.len());
    let used2 = fs.space_quota().usage(2).unwrap().committed;
    assert!(used2 > 0);
    fs.set_charge_domain(1);
    let before = fs.size(a).unwrap();
    let extra = vec![0x33; 96 * 1024];
    assert_eq!(fs.write(a, before, &extra), Err(VfsError::NoSpace));
    assert_eq!(fs.size(a).unwrap(), before);
    assert_eq!(fs.space_quota().usage(1).unwrap().committed, used1);
    assert_eq!(fs.space_quota().usage(2).unwrap().committed, used2);

    // 删除域 1 的对象释放配额，域 1 恢复准入。
    fs.unlink_file(fs.root(), b"a").unwrap();
    assert_eq!(fs.space_quota().usage(1).unwrap().committed, 0);
    let again = fs.create_file(fs.root(), b"a2", 0o600).unwrap();
    assert_eq!(fs.write(again, 0, &data).unwrap(), data.len());
}

#[test]
fn unlink_of_open_object_defers_release_until_last_close() {
    let mut fs = fixture();
    enable(&mut fs, 64, 200);
    fs.set_charge_domain(1);
    let file = fs.create_file(fs.root(), b"open", 0o600).unwrap();
    assert_eq!(fs.write(file, 0, &[7; 8192]).unwrap(), 8192);
    let opened = fs.open(file.object).unwrap();
    let used = fs.space_quota().usage(1).unwrap().committed;
    let global_before = fs.space_quota().global_usage().0;
    assert!(used > 0);
    fs.unlink_file(fs.root(), b"open").unwrap();
    // 仍有打开引用：物理块尚未归还，配额不退费。
    assert_eq!(fs.space_quota().usage(1).unwrap().committed, used);
    assert_eq!(fs.space_quota().global_usage().0, global_before);
    fs.close(opened).unwrap();
    assert_eq!(fs.space_quota().usage(1).unwrap().committed, 0);
    assert_eq!(fs.space_quota().global_usage().0, global_before - used);
}

#[test]
fn truncate_shrink_frees_and_growth_rechecks_quota() {
    let mut fs = fixture();
    enable(&mut fs, 20, 200);
    fs.set_charge_domain(3);
    let file = fs.create_file(fs.root(), b"t", 0o600).unwrap();
    assert_eq!(fs.write(file, 0, &[9; 32768]).unwrap(), 32768);
    let full = fs.space_quota().usage(3).unwrap().committed;
    assert!(full > BLOCK_SIZE);
    assert_eq!(fs.truncate(file, 0).unwrap(), ());
    let empty = fs.space_quota().usage(3).unwrap().committed;
    assert!(empty < full, "truncate must return allocated blocks");
    let freed = fs.space_quota().usage(3).unwrap().freed_bytes;
    assert!(freed >= full - empty);
    // 重新写入 32 KiB 成功并再次计费；超过局部余额的大增长在分配前被拒。
    assert_eq!(fs.write(file, 0, &[5; 32768]).unwrap(), 32768);
    let grown = fs.space_quota().usage(3).unwrap().committed;
    assert!(grown > empty);
    let over = 64 * 1024;
    assert_eq!(fs.truncate(file, over), Err(VfsError::NoSpace));
    assert_eq!(fs.space_quota().usage(3).unwrap().committed, grown);
}

#[test]
fn creating_directory_entry_blocks_are_charged_and_named_object_is_released() {
    let mut fs = fixture();
    enable(&mut fs, 32, 200);
    fs.set_charge_domain(4);
    let before = fs.space_quota().global_usage().0;
    let created = NodeBackend::create_node(
        &mut fs,
        0,
        b"dirq",
        prima_runtime::vfs::NodeKind::Directory,
        0o755,
        &[],
    )
    .unwrap();
    let charged = fs.space_quota().usage(4).unwrap().committed;
    assert!(charged >= BLOCK_SIZE);
    assert_eq!(fs.space_quota().global_usage().0, before + charged);
    NodeBackend::remove_node(&mut fs, 0, b"dirq", created.id).unwrap();
    assert_eq!(fs.space_quota().usage(4).unwrap().committed, 0);
}
