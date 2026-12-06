#![cfg(feature = "host")]
use prima_runtime::bulk::{self, HEADER_BYTES};
use prima_runtime::vfs::{self, AccessMode, OpenFlags, View};
use prima_runtime::{
    bulk::{DIRFD_ROOT, OPEN_CREATE, OPEN_EXCLUSIVE, OPEN_TRUNCATE, PAGE_BYTES, Request},
    recovery::*,
};

use prima_redoxfs::test_support::{Ram, fixture};

fn store() -> Ram {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    ram
}

fn create_page(sequence: u64, flags: u64, name: &[u8]) -> [u8; PAGE_BYTES] {
    let mut page = [0u8; PAGE_BYTES];
    bulk::initialize(&mut page, sequence, 1);
    bulk::encode_request(
        &mut page,
        0,
        Request {
            op: Request::OPEN,
            fd: DIRFD_ROOT,
            offset: flags,
            length: name.len(),
            data: bulk::DATA_OFFSET,
        },
    );
    page[bulk::DATA_OFFSET..bulk::DATA_OFFSET + name.len()].copy_from_slice(name);
    page
}

fn create_file(ram: &mut Ram) {
    vfs::open(
        ram,
        vfs::ROOT,
        b"/x",
        OpenFlags {
            access: AccessMode::ReadWrite,
            create: true,
            ..OpenFlags::default()
        },
    )
    .unwrap();
}

#[test]
fn exclusive_create_is_applied_when_present_and_not_applied_when_absent() {
    let mut ram = store();
    let page = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE, b"/x");
    assert_eq!(
        reconcile_version_2(&page, 1, &mut ram, View::ROOT),
        Ok(Reconcile::NotApplied)
    );
    create_file(&mut ram);
    assert_eq!(
        reconcile_version_2(&page, 1, &mut ram, View::ROOT),
        Ok(Reconcile::Applied)
    );
}

#[test]
fn non_exclusive_truncating_and_multi_op_batches_stay_unknown() {
    let mut ram = store();
    let non_exclusive = create_page(1, OPEN_CREATE, b"/x");
    assert_eq!(
        reconcile_version_2(&non_exclusive, 1, &mut ram, View::ROOT),
        Ok(Reconcile::Unknown)
    );
    let truncating = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE | OPEN_TRUNCATE, b"/x");
    assert_eq!(
        reconcile_version_2(&truncating, 1, &mut ram, View::ROOT),
        Ok(Reconcile::Unknown)
    );
    let mut multi = [0u8; PAGE_BYTES];
    bulk::initialize(&mut multi, 1, 2);
    for (index, name) in [b"/x".as_slice(), b"/y".as_slice()].into_iter().enumerate() {
        let data = bulk::DATA_OFFSET + index * 2;
        bulk::encode_request(
            &mut multi,
            index,
            Request {
                op: Request::OPEN,
                fd: DIRFD_ROOT,
                offset: OPEN_CREATE | OPEN_EXCLUSIVE,
                length: 2,
                data,
            },
        );
        multi[data..data + 2].copy_from_slice(name);
    }
    assert_eq!(
        reconcile_version_2(&multi, 1, &mut ram, View::ROOT),
        Ok(Reconcile::Unknown)
    );
}

#[test]
fn relative_paths_with_a_handle_and_invalid_sequences_are_not_reconciled() {
    let mut ram = store();
    let mut page = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE, b"x");
    page[HEADER_BYTES + 1] = 3; // 非 DIRFD_ROOT，旧句柄无法映射。
    assert_eq!(
        reconcile_version_2(&page, 1, &mut ram, View::ROOT),
        Ok(Reconcile::Unknown)
    );
    let page = create_page(1, OPEN_CREATE | OPEN_EXCLUSIVE, b"/x");
    assert_eq!(
        reconcile_version_2(&page, 2, &mut ram, View::ROOT),
        Err(bulk::Invalid::Sequence)
    );
}
