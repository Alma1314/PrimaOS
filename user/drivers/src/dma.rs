//! A failed setup may own a segment without a DMA registration or CPU mapping.
use prima_runtime::{
    Capability, Error, Result, Rights, Runtime, SyscallTransport, device::DmaDirection,
};

pub(crate) struct Page {
    pub cap: Capability,
    pub phys: u64,
    registered: bool,
    mapped_at: Option<u64>,
}

impl Page {
    pub fn allocate<T: SyscallTransport>(
        slot: &mut Option<Self>,
        rt: &Runtime<T>,
        task: Capability,
        va: u64,
        rights: Rights,
        direction: DmaDirection,
    ) -> Result<()> {
        let cap = rt.memseg_create(1, rights)?;
        let page = slot.insert(Self {
            cap,
            phys: 0,
            registered: false,
            mapped_at: None,
        });
        page.phys = rt.dev_dma_register(cap, 0, 1, direction)?.phys;
        page.registered = true;
        rt.memseg_map(cap, task, 0, va, 1, rights)?;
        page.mapped_at = Some(va);
        Ok(())
    }

    /// Only after reset ACK. Stop on failure so teardown retains unresolved pages.
    pub fn release<T: SyscallTransport>(self, rt: &Runtime<T>, task: Capability) -> Result<()> {
        if self.registered {
            rt.dev_dma_unregister(self.cap)?;
        }
        if let Some(va) = self.mapped_at {
            rt.memseg_unmap(task, va, 1)?;
        }
        rt.memseg_destroy(self.cap)?;
        rt.cap_drop(self.cap)
    }
}

pub fn stop<T: SyscallTransport>(rt: &Runtime<T>, status: u64) -> Result<()> {
    rt.write_user_u8(status, 0)?;
    for _ in 0..10_000 {
        if rt.read_user_u8(status)? == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(Error::InvalidResponse)
}

/// Consume the window before touching MMIO. Drop cannot retry a partial teardown.
pub fn release<T: SyscallTransport>(
    rt: &Runtime<T>,
    window: &mut Option<Capability>,
    mapped: bool,
    base: u64,
    pages: &mut [Option<Page>],
) -> Result<()> {
    let Some(window) = window.take() else {
        return Ok(());
    };
    if mapped {
        stop(rt, base + 0x14)?;
        let task = rt.self_capability()?;
        for page in pages.iter_mut().filter_map(Option::take) {
            page.release(rt, task)?;
        }
        rt.dev_mmio_unmap(window, base)?;
    }
    rt.dev_destroy(window)?;
    rt.cap_drop(window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use prima_runtime::TransportError;

    struct Trace<'a> {
        expected: &'a [u64],
        calls: Cell<usize>,
        fail_at: Option<usize>,
    }

    impl SyscallTransport for Trace<'_> {
        fn invoke(&self, number: u64, _: [u64; 6]) -> core::result::Result<u64, TransportError> {
            let i = self.calls.get();
            assert_eq!(number, self.expected[i]);
            self.calls.set(i + 1);
            if self.fail_at == Some(i) {
                return Err(TransportError::NotUserMode);
            }
            // TASK_INFO(self) returns a well-formed capability.
            Ok(if number == 63 { 0x100000002 } else { 0 })
        }
    }

    #[test]
    fn close_resets_first_and_drop_cannot_repeat_a_failed_or_successful_release() {
        for fail_at in [Some(1), None] {
            // TASK_INFO, unregister, unmap, destroy, drop, MMIO unmap, destroy, drop.
            let trace = [63, 98, 15, 16, 12, 96, 36, 12];
            let runtime = Runtime::new(Trace {
                expected: &trace,
                calls: Cell::new(0),
                fail_at,
            });
            let mut regs = [0xffu8; 32];
            let base = regs.as_mut_ptr() as u64;
            let mut window = Some(Capability::from_raw(0x100000003).unwrap());
            let mut pages = [Some(Page {
                cap: Capability::from_raw(0x100000001).unwrap(),
                phys: 0,
                registered: true,
                mapped_at: Some(4096),
            })];
            assert_eq!(
                release(&runtime, &mut window, true, base, &mut pages).is_err(),
                fail_at.is_some()
            );
            assert_eq!(regs[0x14], 0);
            regs[0x14] = 0xff;
            release(&runtime, &mut window, true, base, &mut pages).unwrap();
            assert_eq!(regs[0x14], 0xff);
            assert_eq!(
                runtime.into_transport().calls.get(),
                if fail_at.is_some() { 2 } else { trace.len() }
            );
        }
    }

    fn check(registered: bool, mapped_at: Option<u64>, expected: &[u64], fail_at: Option<usize>) {
        let cap = Capability::from_raw(0x100000001).unwrap();
        let page = Page {
            cap,
            phys: 0,
            registered,
            mapped_at,
        };
        let runtime = Runtime::new(Trace {
            expected,
            calls: Cell::new(0),
            fail_at,
        });
        assert_eq!(page.release(&runtime, cap).is_err(), fail_at.is_some());
        assert_eq!(runtime.into_transport().calls.get(), expected.len());
    }

    #[test]
    fn failed_unregister_or_unmap_preserves_segment_and_capability() {
        // Frozen syscall trace: unregister, unmap, destroy, drop.
        check(true, Some(4096), &[98], Some(0));
        check(true, Some(4096), &[98, 15], Some(1));
        check(true, Some(4096), &[98, 15, 16], Some(2));
        check(true, Some(4096), &[98, 15, 16, 12], None);
    }

    #[test]
    fn partial_setup_never_unmaps_an_unowned_address() {
        check(false, None, &[16, 12], None);
        check(true, None, &[98, 16, 12], None);
    }
}
