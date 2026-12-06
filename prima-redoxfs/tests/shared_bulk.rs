#![cfg(feature = "host")]
use prima_runtime::{
    bulk::{
        self, DIRFD_ROOT, MAX_PATH, NEUTRAL_STAT_BYTES, OPEN_DIRECTORY, PAGE_BYTES, Request,
        WIRE_FD_BASE,
    },
    bulk_exec::execute,
    vfs::{NodeKind, OpenFiles, VfsError, View},
};

use prima_redoxfs::test_support::{Ram, fixture};
use prima_runtime::{
    bulk::{DATA_OFFSET, DESCRIPTOR_BYTES, HEADER_BYTES},
    vfs::{self, AccessMode, OpenFlags, SeekFrom},
};

fn result(page: &[u8], i: usize) -> (u32, u32) {
    let at = HEADER_BYTES + i * DESCRIPTOR_BYTES + 24;
    (
        u32::from_le_bytes(page[at..at + 4].try_into().unwrap()),
        u32::from_le_bytes(page[at + 4..at + 8].try_into().unwrap()),
    )
}
#[test]
fn bulk_and_chunked_writes_preserve_the_same_stream_and_positioned_data() {
    for op in [Request::WRITE, Request::WRITE_AT] {
        let run = |legacy: bool| {
            let mut ram = fixture();
            vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
            let mut files = OpenFiles::<8>::new();
            let (id, _) = files
                .open(
                    &mut ram,
                    vfs::ROOT,
                    b"/full",
                    OpenFlags {
                        create: true,
                        access: AccessMode::ReadWrite,
                        ..OpenFlags::default()
                    },
                )
                .unwrap();
            files.seek(&mut ram, id, SeekFrom::Start(13)).unwrap();
            let mut page = [0; PAGE_BYTES];
            bulk::initialize(&mut page, 1, 1);
            bulk::encode_request(
                &mut page,
                0,
                Request {
                    op,
                    fd: id.0 as u8 + 3,
                    offset: if op == Request::WRITE_AT { 13 } else { 0 },
                    length: bulk::DATA_BYTES,
                    data: DATA_OFFSET,
                },
            );
            page[DATA_OFFSET..].fill(0x7b);
            let count = if legacy {
                let quantum = if op == Request::WRITE { 3 } else { 2 };
                let mut count = 0;
                for bytes in page[DATA_OFFSET..].chunks(quantum) {
                    let result = if op == Request::WRITE {
                        files.write(&mut ram, id, bytes)
                    } else {
                        files.write_at(&mut ram, id, 13 + count as u64, bytes)
                    };
                    match result {
                        Ok(written) => count += written,
                        Err(VfsError::NoSpace) => break,
                        other => panic!("unexpected legacy result: {other:?}"),
                    }
                }
                count
            } else {
                execute(&mut files, &mut ram, vfs::View::ROOT, &mut page, 1, |_| 28).unwrap();
                assert_eq!(result(&page, 0).0, 0);
                result(&page, 0).1 as usize
            };
            assert_eq!(count, bulk::DATA_BYTES);
            let mut out = [0; bulk::DATA_BYTES + 13];
            assert_eq!(files.read_at(&mut ram, id, 0, &mut out), Ok(13 + count));
            assert_eq!(&out[..13], &[0; 13]);
            assert!(out[13..13 + count].iter().all(|byte| *byte == 0x7b));
            (
                count,
                files.seek(&mut ram, id, SeekFrom::Current(0)).unwrap(),
                files.info(&mut ram, id).unwrap(),
                out,
            )
        };
        assert_eq!(run(false), run(true));
    }
}
#[test]
fn batches_keep_owner_checks_positional_cursor_partial_results_and_zero_short_reads() {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    let mut files = OpenFiles::<8>::new();
    let (id, _) = files
        .open(
            &mut ram,
            vfs::ROOT,
            b"/bulk",
            OpenFlags {
                create: true,
                access: AccessMode::ReadWrite,
                ..OpenFlags::default()
            },
        )
        .unwrap();
    let fd = id.0 as u8 + 3;
    let mut page = [0; PAGE_BYTES];
    bulk::initialize(&mut page, 1, 3);
    let write = Request {
        op: Request::WRITE,
        fd,
        length: 512,
        data: DATA_OFFSET,
        ..Request::default()
    };
    bulk::encode_request(&mut page, 0, write);
    bulk::encode_request(
        &mut page,
        1,
        Request {
            op: Request::READ_AT,
            length: 520,
            data: DATA_OFFSET + 512,
            ..write
        },
    );
    bulk::encode_request(
        &mut page,
        2,
        Request {
            fd: 255,
            data: DATA_OFFSET + 1032,
            length: 0,
            ..write
        },
    );
    page[DATA_OFFSET..DATA_OFFSET + 512].fill(0x53);
    page[DATA_OFFSET + 512..DATA_OFFSET + 1032].fill(0xa5);
    let invalid = page;
    page[HEADER_BYTES + 2 * DESCRIPTOR_BYTES + 2] = 1;
    assert!(execute(&mut files, &mut ram, vfs::View::ROOT, &mut page, 1, |_| 9).is_err());
    assert_eq!(files.info(&mut ram, id).unwrap().size, 0);
    page = invalid;
    execute(&mut files, &mut ram, vfs::View::ROOT, &mut page, 1, |_| 9).unwrap();
    assert_eq!(result(&page, 0), (0, 512));
    assert_eq!(result(&page, 1), (0, 512));
    assert_eq!(result(&page, 2), (9, 0));
    assert_eq!(&page[DATA_OFFSET + 512..DATA_OFFSET + 1024], &[0x53; 512]);
    assert_eq!(&page[DATA_OFFSET + 1024..DATA_OFFSET + 1032], &[0; 8]);
    assert_eq!(files.seek(&mut ram, id, SeekFrom::Current(0)), Ok(512));
    files.set_owner(1).unwrap();
    bulk::initialize(&mut page, 2, 1);
    bulk::encode_request(
        &mut page,
        0,
        Request {
            op: Request::READ_AT,
            length: 8,
            ..write
        },
    );
    execute(&mut files, &mut ram, vfs::View::ROOT, &mut page, 2, |_| 9).unwrap();
    assert_eq!(result(&page, 0), (9, 0));
    assert_eq!(&page[DATA_OFFSET..DATA_OFFSET + 8], &[0; 8]);
}

fn run(
    files: &mut OpenFiles<8>,
    ram: &mut Ram,
    view: View,
    request: Request,
    fill: impl FnOnce(&mut [u8; PAGE_BYTES]),
    status: impl Fn(VfsError) -> u32,
) -> ([u8; PAGE_BYTES], (u32, u32)) {
    let mut page = [0; PAGE_BYTES];
    bulk::initialize(&mut page, 1, 1);
    bulk::encode_request(&mut page, 0, request);
    fill(&mut page);
    execute(files, ram, view, &mut page, 1, status).unwrap();
    let result = result(&page, 0);
    (page, result)
}

fn fixture_file(ram: &mut Ram, path: &[u8], bytes: &[u8]) {
    let opened = vfs::open(
        ram,
        vfs::ROOT,
        path,
        OpenFlags {
            create: true,
            access: AccessMode::ReadWrite,
            ..OpenFlags::default()
        },
    )
    .unwrap();
    let mut node = opened.node;
    vfs::write(ram, opened.id, &mut node, 0, bytes).unwrap();
}

#[test]
fn p2b_open_stat_seek_read_close_roundtrip() {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    fixture_file(&mut ram, b"/file", b"hello");
    let mut files = OpenFiles::<8>::new();

    let (_, (status, fd)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::OPEN,
            fd: DIRFD_ROOT,
            length: 5,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |page| page[DATA_OFFSET..DATA_OFFSET + 5].copy_from_slice(b"/file"),
        |_| 9,
    );
    assert_eq!((status, fd), (0, u32::from(bulk::WIRE_FD_BASE)));
    let fd = fd as u8;

    let (page, (status, count)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::STAT,
            fd,
            length: NEUTRAL_STAT_BYTES,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |_| {},
        |_| 9,
    );
    assert_eq!((status, count), (0, NEUTRAL_STAT_BYTES as u32));
    assert_eq!(page[DATA_OFFSET + 4], NodeKind::File.as_raw());
    assert_eq!(
        u64::from_le_bytes(page[DATA_OFFSET + 8..DATA_OFFSET + 16].try_into().unwrap()),
        5
    );

    let (_, (status, offset)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::LSEEK,
            fd,
            offset: 1,
            length: 0,
            data: DATA_OFFSET,
        },
        |_| {},
        |_| 9,
    );
    assert_eq!((status, offset), (0, 1));

    let (page, (status, count)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::READ,
            fd,
            length: 4,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |_| {},
        |_| 9,
    );
    assert_eq!((status, count), (0, 4));
    assert_eq!(&page[DATA_OFFSET..DATA_OFFSET + 4], b"ello");

    let (_, (status, _)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::CLOSE,
            fd,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |_| {},
        |_| 9,
    );
    assert_eq!(status, 0);

    let (_, (status, count)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::STAT,
            fd,
            length: NEUTRAL_STAT_BYTES,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |_| {},
        |_| 9,
    );
    assert_eq!((status, count), (9, 0));
}

#[test]
fn p2b_getdents_returns_whole_records_and_rewinds() {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    vfs::mkdir(&mut ram, vfs::ROOT, b"/d").unwrap();
    fixture_file(&mut ram, b"/d/a", b"a");
    fixture_file(&mut ram, b"/d/bb", b"b");
    let mut files = OpenFiles::<8>::new();

    let (_, (status, fd)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::OPEN,
            fd: DIRFD_ROOT,
            offset: OPEN_DIRECTORY,
            length: 2,
            data: DATA_OFFSET,
        },
        |page| page[DATA_OFFSET..DATA_OFFSET + 2].copy_from_slice(b"/d"),
        |_| 9,
    );
    assert_eq!((status, fd), (0, u32::from(WIRE_FD_BASE)));
    let fd = fd as u8;

    let expected: [&[u8]; 4] = [b".", b"..", b"a", b"bb"];
    let mut step = 0;
    loop {
        let (page, (status, count)) = run(
            &mut files,
            &mut ram,
            View::ROOT,
            Request {
                op: Request::GETDENTS,
                fd,
                length: 8,
                data: DATA_OFFSET,
                ..Request::default()
            },
            |_| {},
            |_| 9,
        );
        assert_eq!(status, 0);
        if count == 0 {
            assert_eq!(step, expected.len());
            break;
        }
        let name_len = page[DATA_OFFSET + 3] as usize;
        assert_eq!(count as usize, 4 + name_len);
        assert_eq!(
            &page[DATA_OFFSET + 4..DATA_OFFSET + 4 + name_len],
            expected[step]
        );
        step += 1;
    }
}

#[test]
fn p2b_open_path_cannot_escape_the_view_root() {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    let view_root = vfs::mkdir(&mut ram, vfs::ROOT, b"/v").unwrap();
    fixture_file(&mut ram, b"/v/file", b"abc");
    fixture_file(&mut ram, b"/outside", b"secret");
    let view = View::new(view_root);
    let mut files = OpenFiles::<8>::new();

    let (_, (status, fd)) = run(
        &mut files,
        &mut ram,
        view,
        Request {
            op: Request::OPEN,
            fd: DIRFD_ROOT,
            length: 8,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |page| page[DATA_OFFSET..DATA_OFFSET + 8].copy_from_slice(b"/../file"),
        |_| 9,
    );
    assert_eq!((status, fd), (0, u32::from(WIRE_FD_BASE)));

    let (_, (status, count)) = run(
        &mut files,
        &mut ram,
        view,
        Request {
            op: Request::OPEN,
            fd: DIRFD_ROOT,
            length: 11,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |page| page[DATA_OFFSET..DATA_OFFSET + 11].copy_from_slice(b"/../outside"),
        |error| {
            if error == VfsError::NoEnt { 2 } else { 9 }
        },
    );
    assert_eq!((status, count), (2, 0));
}

#[test]
fn p2b_stat_path_uses_the_view_and_fixed_output_window() {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    let view_root = vfs::mkdir(&mut ram, vfs::ROOT, b"/v").unwrap();
    fixture_file(&mut ram, b"/v/file", b"abc");
    let view = View::new(view_root);
    let mut files = OpenFiles::<8>::new();

    for path in [b"/file".as_slice(), b"/../file".as_slice()] {
        let (page, (status, count)) = run(
            &mut files,
            &mut ram,
            view,
            Request {
                op: Request::STAT_PATH,
                fd: DIRFD_ROOT,
                length: path.len(),
                data: DATA_OFFSET,
                ..Request::default()
            },
            |page| page[DATA_OFFSET..DATA_OFFSET + path.len()].copy_from_slice(path),
            |_| 9,
        );
        assert_eq!((status, count), (0, NEUTRAL_STAT_BYTES as u32));
        assert_eq!(page[DATA_OFFSET + MAX_PATH + 4], NodeKind::File.as_raw());
        assert_eq!(
            u64::from_le_bytes(
                page[DATA_OFFSET + MAX_PATH + 8..DATA_OFFSET + MAX_PATH + 16]
                    .try_into()
                    .unwrap()
            ),
            3
        );
    }
}

#[test]
fn p2b_open_reports_emfile_through_the_proxy_status_hook() {
    let mut ram = fixture();
    vfs::chmod(&mut ram, vfs::ROOT, b"/", 0o755).unwrap();
    fixture_file(&mut ram, b"/file", b"hello");
    let mut files = OpenFiles::<8>::new();
    for _ in 0..8 {
        files
            .open(
                &mut ram,
                vfs::ROOT,
                b"/file",
                OpenFlags {
                    access: AccessMode::ReadOnly,
                    ..OpenFlags::default()
                },
            )
            .unwrap();
    }
    let (_, (status, count)) = run(
        &mut files,
        &mut ram,
        View::ROOT,
        Request {
            op: Request::OPEN,
            fd: DIRFD_ROOT,
            length: 5,
            data: DATA_OFFSET,
            ..Request::default()
        },
        |page| page[DATA_OFFSET..DATA_OFFSET + 5].copy_from_slice(b"/file"),
        |error| {
            if error == VfsError::TooManyOpen {
                24
            } else {
                9
            }
        },
    );
    assert_eq!((status, count), (24, 0));
}
