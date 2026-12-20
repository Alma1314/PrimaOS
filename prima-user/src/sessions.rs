//! Authenticated service sessions and pre-publication fork OFD reservations.
//! Cookies come from kernel metadata; payload Task IDs never select a session.
use prima_runtime::Capability;

pub const MAX_CLIENTS: usize = 18;
pub const MAX_OWNERS: usize = 32;
/// One Process cannot fill the global authenticated Task session table.
pub const MAX_SESSIONS_PER_PROCESS: usize = 8;
/// Pending fork reservations belong to the authenticated parent incarnation.
pub const MAX_RESERVATIONS_PER_PARENT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Client {
    pub cookie: u64,
    pub process: u64,
    pub reply: Capability,
    pub owner: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub cookie: u64,
    pub parent: u64,
    pub key: u32,
}

pub struct Sessions {
    pub clients: [Option<Client>; MAX_CLIENTS],
    pub owners: [Option<Owner>; MAX_OWNERS],
    next_key: u32,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new()
    }
}
impl Sessions {
    pub const fn new() -> Self {
        Self {
            clients: [None; MAX_CLIENTS],
            owners: [None; MAX_OWNERS],
            next_key: 1,
        }
    }
    pub fn client(&self, cookie: u64) -> Option<Client> {
        self.clients
            .get(cookie as u32 as usize)
            .copied()
            .flatten()
            .filter(|c| {
                c.cookie == cookie
                    && self.owners[c.owner as usize].is_some_and(|owner| owner.cookie == c.process)
            })
    }
    pub fn owner(&self, process: u64) -> Option<u8> {
        self.owners
            .iter()
            .position(|o| o.is_some_and(|o| o.cookie != 0 && o.cookie == process))
            .map(|i| i as u8)
    }
    fn vacant_owner(&self) -> Option<u8> {
        // Slot zero remains the legacy manager-routed context.
        (1..MAX_OWNERS)
            .find(|i| self.owners[*i].is_none())
            .map(|i| i as u8)
    }
    pub fn register(
        &mut self,
        cookie: u64,
        process: u64,
        parent: u64,
        reply: Capability,
        key: u32,
    ) -> Option<u8> {
        let id = cookie as u32 as usize;
        if id == 0 || id >= MAX_CLIENTS || cookie >> 32 == 0 || process >> 32 == 0 {
            return None;
        }
        if self.clients[id].is_some_and(|old| old.cookie != cookie) {
            return None;
        }
        if self.clients[id].is_some_and(|old| old.process != process)
            || (self.clients[id].is_none()
                && self
                    .clients
                    .iter()
                    .flatten()
                    .filter(|c| c.process == process)
                    .count()
                    >= MAX_SESSIONS_PER_PROCESS)
        {
            return None;
        }
        let owner = if let Some(owner) = self.owner(process) {
            owner
        } else if key != 0 {
            self.owners.iter().position(|o| {
                o.is_some_and(|o| o.key == key && o.parent == parent && o.cookie == 0)
            })? as u8
        } else {
            self.vacant_owner()?
        };
        let record = self.owners[owner as usize].unwrap_or(Owner {
            cookie: 0,
            parent,
            key,
        });
        self.owners[owner as usize] = Some(Owner {
            cookie: process,
            ..record
        });
        self.clients[id] = Some(Client {
            cookie,
            process,
            reply,
            owner,
        });
        Some(owner)
    }
    pub fn reserve(&mut self, parent: u64) -> Option<(u8, u32)> {
        self.owner(parent)?;
        if self
            .owners
            .iter()
            .flatten()
            .filter(|owner| owner.parent == parent && owner.cookie == 0)
            .count()
            >= MAX_RESERVATIONS_PER_PARENT
        {
            return None;
        }
        let slot = self.vacant_owner()?;
        let key = self.next_key;
        self.next_key = key.checked_add(1)?;
        self.owners[slot as usize] = Some(Owner {
            cookie: 0,
            parent,
            key,
        });
        Some((slot, key))
    }
    pub fn publish(&mut self, parent: u64, key: u32, child: u64) -> bool {
        if child >> 32 == 0 {
            return false;
        }
        let Some(record) = self
            .owners
            .iter_mut()
            .flatten()
            .find(|o| o.parent == parent && o.key == key)
        else {
            return false;
        };
        if record.cookie != 0 && record.cookie != child {
            return false;
        }
        record.cookie = child;
        true
    }
    pub fn reservation(&self, parent: u64, key: u32) -> Option<(u8, Owner)> {
        self.owners.iter().enumerate().find_map(|(i, o)| {
            o.filter(|o| o.parent == parent && o.key == key)
                .map(|o| (i as u8, o))
        })
    }

    /// Allocate an OFD owner for a manager-authenticated proxied application.
    /// The slot is independent of the legacy manager slot and is released only
    /// by the proxy entry that allocated it. A forked child already owns the
    /// slot published by its parent's reservation, so re-registration reuses
    /// that owner instead of failing.
    pub fn reserve_external(&mut self, process: u64, parent: u64) -> Option<u8> {
        if process >> 32 == 0 {
            return None;
        }
        if let Some(owner) = self.owner(process) {
            return Some(owner);
        }
        let slot = self.vacant_owner()?;
        self.owners[slot as usize] = Some(Owner {
            cookie: process,
            parent,
            key: 0,
        });
        Some(slot)
    }

    /// Release a proxy-owned slot. The target stays alive if killed by owner
    /// death; the caller closes its OFDs first.
    pub fn release_external(&mut self, owner: u8) -> bool {
        if owner == 0 || owner as usize >= MAX_OWNERS {
            return false;
        }
        let slot = &mut self.owners[owner as usize];
        let present = slot.is_some();
        *slot = None;
        present
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    fn cap() -> Capability {
        Capability::from_raw((1 << 32) | 3).unwrap()
    }
    #[test]
    fn process_sessions_and_pending_reservations_are_isolated_and_reusable() {
        let mut sessions = Sessions::new();
        let process = (4 << 32) | 1;
        for id in 1..=MAX_SESSIONS_PER_PROCESS {
            let cookie = (4 << 32) | id as u64;
            assert!(sessions.register(cookie, process, 0, cap(), 0).is_some());
        }
        let extra = (4 << 32) | 9;
        assert_eq!(sessions.register(extra, process, 0, cap(), 0), None);
        // Refreshing a session is idempotent and cannot change its Process.
        assert!(sessions.register(process, process, 0, cap(), 0).is_some());
        assert_eq!(sessions.register(process, extra, 0, cap(), 0), None);
        assert!(sessions.register(extra, extra, 0, cap(), 0).is_some());
        let mut reservations = std::vec::Vec::new();
        for _ in 0..MAX_RESERVATIONS_PER_PARENT {
            reservations.push(sessions.reserve(process).unwrap());
        }
        assert_eq!(sessions.reserve(process), None);
        assert!(sessions.reserve(extra).is_some());
        let (slot, _) = reservations[0];
        assert!(sessions.release_external(slot));
        assert!(sessions.reserve(process).is_some());
        sessions.clients[2] = None;
        let replacement = (5 << 32) | 2;
        assert!(
            sessions
                .register(replacement, process, 0, cap(), 0)
                .is_some()
        );
        assert!(sessions.client((4 << 32) | 2).is_none());
    }
    #[test]
    fn reservations_bind_to_parent_cookie_and_reused_task_ids_cannot_select_old_sessions() {
        let mut sessions = Sessions::new();
        let parent = (4 << 32) | 7;
        let child = (5 << 32) | 8;
        let owner = sessions.register(parent, parent, 0, cap(), 0).unwrap();
        let (reserved, key) = sessions.reserve(parent).unwrap();
        assert_ne!(owner, reserved);
        assert!(
            sessions
                .register(child, child, parent + (1 << 32), cap(), key)
                .is_none()
        );
        assert!(sessions.publish(parent, key, child));
        assert_eq!(
            sessions.register(child, child, parent, cap(), key),
            Some(reserved)
        );
        assert!(sessions.client(child + (1 << 32)).is_none());
        assert!(
            sessions
                .register(child + (1 << 32), child + (1 << 32), parent, cap(), 0)
                .is_none()
        );
        assert!(!sessions.publish(parent, key, child + (1 << 32)));
    }
    #[test]
    fn external_owner_reservations_are_bounded_and_reusable() {
        let mut sessions = Sessions::new();
        let first = (6 << 32) | 9;
        let second = (7 << 32) | 10;
        let slot = sessions.reserve_external(first, 1).unwrap();
        assert_ne!(slot, 0);
        // Duplicate registration reuses the authenticated owner.
        assert_eq!(sessions.reserve_external(first, 1), Some(slot));
        assert_eq!(sessions.reserve_external(0, 1), None);
        assert!(sessions.release_external(slot));
        assert!(!sessions.release_external(slot));
        assert_eq!(sessions.reserve_external(second, 1), Some(slot));
        assert!(!sessions.release_external(0));
    }

    #[test]
    fn a_published_fork_child_keeps_its_owner_across_proxy_registration() {
        let mut sessions = Sessions::new();
        let parent = (8 << 32) | 11;
        let child = (9 << 32) | 12;
        let parent_owner = sessions.reserve_external(parent, 1).unwrap();
        let (child_owner, key) = sessions.reserve(parent).unwrap();
        assert!(sessions.publish(parent, key, child));
        // The child's own proxy registration finds the published owner.
        assert_eq!(sessions.reserve_external(child, parent), Some(child_owner));
        assert_ne!(child_owner, parent_owner);
        assert!(sessions.release_external(parent_owner));
        assert!(sessions.release_external(child_owner));
    }
    /// 7-D：同一 Task id 被新代次复用时，旧 client 未清出前拒绝新 cookie；
    /// 死亡回收清出后新 cookie 才可注册，旧 cookie 始终不能被选取。
    #[test]
    fn same_task_id_new_generation_requires_dead_client_retirement() {
        let mut sessions = Sessions::new();
        let old_cookie = (4 << 32) | 2;
        let new_cookie = (5 << 32) | 2;
        assert!(
            sessions
                .register(old_cookie, old_cookie, 0, cap(), 0)
                .is_some()
        );
        assert!(sessions.client(old_cookie).is_some());
        // 同一 task id 槽位仍被旧 cookie 占用：新代次注册直接拒绝。
        assert_eq!(sessions.register(new_cookie, new_cookie, 0, cap(), 0), None);
        assert!(sessions.client(old_cookie).is_some());
        assert!(sessions.client(new_cookie).is_none());
        // Store 死亡扫描清出旧 client 后，新代次可注册且旧 cookie 不再被选取。
        sessions.clients[2] = None;
        assert!(
            sessions
                .register(new_cookie, new_cookie, 0, cap(), 0)
                .is_some()
        );
        assert!(sessions.client(old_cookie).is_none());
        assert!(sessions.client(new_cookie).is_some());
    }

    #[test]
    fn a_released_owner_slot_cannot_authorize_an_old_client_after_reuse() {
        let mut sessions = Sessions::new();
        let first = (4 << 32) | 7;
        let second = (5 << 32) | 8;
        let slot = sessions.register(first, first, 0, cap(), 0).unwrap();
        sessions.owners[slot as usize] = None;
        assert!(sessions.client(first).is_none());
        assert_eq!(sessions.register(second, second, 0, cap(), 0), Some(slot));
        assert!(sessions.client(first).is_none());
    }
}
