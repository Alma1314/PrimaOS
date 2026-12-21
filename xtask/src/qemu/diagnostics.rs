//! Only the local test runner may inspect guest RAM. Never log or retain
//! the backing file. Read after QEMU exits, including on host timeout.
use super::*;
use std::fs;

struct Ram(PathBuf);
impl Drop for Ram {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn snapshot(bytes: &[u8], mode: u8) -> Result<[[u64; 8]; 4], String> {
    let mut pages = bytes
        .as_chunks::<4096>()
        .0
        .iter()
        .filter(|p| &p[..8] == b"PR7Bdiag");
    let page = pages.next().ok_or("snapshot missing")?;
    let word = |i: usize| u64::from_le_bytes(page[i * 8..i * 8 + 8].try_into().unwrap());
    if pages.next().is_some() || word(1) == 0 || word(2) != mode as u64 {
        return Err("ambiguous or stale snapshot".into());
    }
    println!("epoch={} mode={mode} deferred={}", word(1), word(3));
    let slots: [[u64; 8]; 4] =
        std::array::from_fn(|cpu| std::array::from_fn(|i| word(4 + cpu * 8 + i)));
    for (cpu, [seq, flags, resumes, ticket, targets, confirmed, ack, tsc]) in
        slots.iter().copied().enumerate()
    {
        println!(
            "cpu={cpu} seq={seq} complete={} flags={flags:#x} resumes={resumes} ticket={ticket} targets={targets:#x} confirmed={confirmed:#x} ack={ack} tsc={tsc}",
            seq != 0 && seq.is_multiple_of(2)
        );
    }
    if slots.iter().any(|s| s[0] == 0 || !s[0].is_multiple_of(2)) {
        return Err("incomplete CPU snapshot".into());
    }
    if mode == 4 && word(3) == 0 {
        return Err("missed IPC race".into());
    }
    Ok(slots)
}

pub(crate) fn test(image: &Path) -> Result<(), String> {
    for (mode, case) in [
        (0, "normal"),
        (4, "recv-meta-race"),
        (1, "before-release"),
        (2, "ap1-before-scheduler"),
        (3, "delayed-tlb-ack"),
    ] {
        println!("diagnostic case={case}");
        let path = image.with_file_name(format!("diag-{}-{mode}.ram", std::process::id()));
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        let ram = Ram(path);
        let mut args = qemu_args_sched(image, 4);
        args[1] = "pc-i440fx-8.2,memory-backend=ram".into();
        args.extend([
            "-object".into(),
            format!(
                "memory-backend-file,id=ram,size=128M,share=on,mem-path={}",
                ram.0.display().to_string().replace(',', ",,")
            )
            .into(),
            "-chardev".into(),
            "null,id=diag".into(),
            "-device".into(),
            format!("isa-debugcon,chardev=diag,iobase=0xe9,readback={mode}").into(),
        ]);
        let start = Instant::now();
        let result = run_captured_with(
            args,
            if matches!(mode, 1 | 2) {
                TEST_TIMEOUT
            } else {
                SMP_STRESS_TIMEOUT
            },
        );
        let timeout = result
            .as_ref()
            .is_err_and(|e| e.starts_with("QEMU timed out") && e.contains("event=cow_ready"));
        if let Err(e) = &result {
            let last = e
                .lines()
                .rev()
                .find(|l| l.starts_with("PRIMA|"))
                .and_then(|l| l.split("|data=").next())
                .unwrap_or("missing");
            eprintln!("mode={mode} host_timeout={timeout} last={last}");
        }
        let slots = snapshot(&fs::read(&ram.0).map_err(|e| e.to_string())?, mode)
            .map_err(|e| format!("{e} {:?}", result.as_ref().err()))?;
        let flags = slots[0][1];
        let valid = match mode {
            1 => timeout && flags == 3 && slots[1..].iter().all(|s| s[1] == 32),
            2 => {
                timeout
                    && flags & 4 != 0
                    && slots[1][1] == 32
                    && slots[2..].iter().all(|s| s[1] & 8 != 0)
            }
            3 => {
                result
                    .as_ref()
                    .is_ok_and(|o| o.status.code() == Some(PANIC_EXIT_CODE))
                    && slots.iter().any(|s| s[3] > 0 && s[4] & !s[5] != 0)
            }
            _ => {
                let output = result?;
                validate_exit_code(output.status.code(), SUCCESS_EXIT_CODE)?;
                let summary = protocol::validate_smp_stress(&output.stdout, 4)?;
                println!("{summary}");
                flags == 31
                    && slots
                        .iter()
                        .all(|s| s[1] & 24 == 24 && s[2] > 0 && s[4] == s[5])
                    && slots.iter().any(|s| s[3] > 0)
            }
        };
        if !valid {
            return Err(format!("unexpected diagnostic outcome mode={mode}"));
        }
        println!("PASS diagnostics mode={mode} elapsed={:?}", start.elapsed());
    }
    Ok(())
}

#[test]
fn missing_or_torn_samples_do_not_count_as_localization() {
    let mut page = [0; 4096];
    assert_eq!(snapshot(&page, 0).unwrap_err(), "snapshot missing");
    page[..8].copy_from_slice(b"PR7Bdiag");
    page[8] = 1;
    for cpu in 0..4 {
        page[32 + cpu * 64] = 2;
    }
    assert!(snapshot(&page, 0).is_ok());
    page[32] = 3;
    assert_eq!(snapshot(&page, 0).unwrap_err(), "incomplete CPU snapshot");
}
