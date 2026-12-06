//! Independent BETA task's authenticated block service (disk-store configuration).
use core::sync::atomic::{Ordering, fence};
use prima_runtime::{Capability, Message, Runtime, TaskId, X86_64Transport, device::block::*};

type Rt = Runtime<X86_64Transport>;
pub struct Server {
    manager: u64,
    client: u64,
    reply: Option<Capability>,
    mapped: bool,
    sequence: u32,
    device: Option<Device>,
    failed: bool,
}
impl Server {
    pub const fn new(manager: u64) -> Self {
        Self {
            manager,
            client: 0,
            reply: None,
            mapped: false,
            sequence: 0,
            device: None,
            failed: false,
        }
    }

    pub fn handle(&mut self, rt: &Rt, manager: TaskId, message: Message) -> bool {
        let source = message.sender.map_or(0, |id| {
            u64::from(id.as_raw()) | (u64::from(message.sender_generation) << 32)
        });
        let tag = message.payload & 0xffff_0000_0000_0000;
        if tag == CONNECT {
            if message.sender != Some(manager)
                || source != self.manager
                || self.manager == 0
                || self.mapped
            {
                return true;
            }
            if let (Some(segment), Some(reply)) = (message.capabilities[0], message.capabilities[1])
                && let Ok(task) = rt.self_capability()
                && let Ok(client) = rt.task_cookie(TaskId::from_raw(message.payload as u32))
                && rt.memseg_map(segment, task, 0, SERVER_VA, 2, RW).is_ok()
            {
                self.client = client;
                self.reply = Some(reply);
                self.mapped = true;
                #[cfg(feature = "disk-test")]
                crate::disk_witness::diagnostic(31);
            }
            return true;
        }
        if tag != REQUEST {
            return false;
        }

        let seq = message.payload as u32;
        if !self.mapped
            || source != self.client
            || seq == 0
            || self.sequence.checked_add(1) != Some(seq)
        {
            return true;
        }
        self.sequence = seq;
        fence(Ordering::Acquire);
        let ctl = SERVER_VA + CONTROL;
        let result = (|| {
            if rt.read_user_u32(ctl)? != seq {
                return Err(prima_runtime::Error::InvalidInput);
            }
            let op = rt.read_user_u32(ctl + 4)?;
            let block = rt.read_user_u64(ctl + 8)?;
            if self.failed {
                return Err(prima_runtime::Error::InvalidResponse);
            }
            if !matches!(op, READ | WRITE | FLUSH | SIZE)
                || ((op == SIZE || op == FLUSH) && block != 0)
            {
                return Err(prima_runtime::Error::InvalidInput);
            }
            if self.device.is_none() {
                self.device = Some(Device::open(rt)?);
                #[cfg(feature = "disk-test")]
                if self.device.as_ref().is_some_and(|device| device.read_only) {
                    crate::disk_witness::read_only();
                }
            }
            let device = self
                .device
                .as_mut()
                .ok_or(prima_runtime::Error::InvalidResponse)?;
            let mut bytes = [0; BLOCK_BYTES];
            if op == WRITE {
                rt.read_user_bytes(SERVER_VA, &mut bytes)?;
            }
            device.execute(rt, op, block, &mut bytes)?;
            if op == READ {
                rt.write_user_bytes(SERVER_VA, &bytes)?;
            }
            rt.write_user_bytes(ctl + 24, &device.capacity.to_le_bytes())?;
            Ok(())
        })();
        if result.is_err() {
            #[cfg(feature = "disk-test")]
            crate::disk_witness::diagnostic(41);
            self.failed = true;
        }
        let _ = rt.write_user_u32(ctl + 20, u32::from(result.is_err()));
        fence(Ordering::Release);
        let _ = rt.write_user_u32(ctl + 16, seq);
        if let Some(reply) = self.reply {
            let _ = rt.yield_to(reply);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_manager_cannot_configure_block_service() {
        let mut server = Server::new((2 << 32) | 7);
        let rt = Runtime::x86_64();
        let message = Message {
            payload: CONNECT | 9,
            sender: Some(TaskId::from_raw(7)),
            sender_generation: 1,
            id: 1,
            capabilities: [None, None],
        };
        assert!(server.handle(&rt, TaskId::from_raw(7), message));
        assert!(!server.mapped);
        assert_eq!(server.client, 0);
        assert_eq!(server.sequence, 0);
    }
}
