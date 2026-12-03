//! DG-5-4b-3a（G1）：受管服务组的固定容量 host 模型。
//!
//! 组身份单调、永不复用；成员不可变（一个 Task 至多属于一个组）；销毁先预检，
//! 预检失败不改变任何成员。真正的 Task 终止、能力校验与审计在接线片完成；本模块
//! 只冻结成员/身份/两阶段销毁的语义。

/// 同时存在的组上限。
pub const MAX_GROUPS: usize = 8;
/// 单组成员上限（与 `MAX_TASKS` 一致）。
pub const MAX_GROUP_MEMBERS: usize = 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupError {
    /// 组表满。
    Full,
    /// 组不存在（含已销毁/旧 id）。
    NotFound,
    /// Task 已属于某个组，成员不可迁移。
    AlreadyMember,
    /// 组员已满。
    MembersFull,
    /// `u32` 组 id 耗尽；不静默回绕。
    Exhausted,
    /// 销毁预检失败；组与成员不变。
    Preflight,
}

#[derive(Clone, Copy, Debug)]
struct Group {
    id: u32,
    members: [Option<u32>; MAX_GROUP_MEMBERS],
    count: usize,
    destroyed: bool,
}

impl Group {
    const EMPTY: Self = Self {
        id: 0,
        members: [None; MAX_GROUP_MEMBERS],
        count: 0,
        destroyed: false,
    };
}

/// 固定容量组表；槽位可复用，但组 id 单调、永不复用。
pub struct GroupTable {
    groups: [Option<Group>; MAX_GROUPS],
    next_id: u32,
}

impl GroupTable {
    pub const fn new() -> Self {
        Self {
            groups: [None; MAX_GROUPS],
            next_id: 1,
        }
    }

    /// 创建一个空组并返回新 id；旧 id 永不复用。
    pub fn create(&mut self) -> Result<u32, GroupError> {
        let slot = self
            .groups
            .iter()
            .position(Option::is_none)
            .ok_or(GroupError::Full)?;
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).ok_or(GroupError::Exhausted)?;
        self.groups[slot] = Some(Group { id, ..Group::EMPTY });
        Ok(id)
    }

    /// 把 Task 加入组；成员不可迁移、不可重复加入。
    pub fn join(&mut self, group_id: u32, task: u32) -> Result<(), GroupError> {
        if self.contains(task).is_some() {
            return Err(GroupError::AlreadyMember);
        }
        let group = self.get_mut(group_id).ok_or(GroupError::NotFound)?;
        if group.destroyed {
            return Err(GroupError::NotFound);
        }
        if group.count == MAX_GROUP_MEMBERS {
            return Err(GroupError::MembersFull);
        }
        let slot = group
            .members
            .iter()
            .position(Option::is_none)
            .ok_or(GroupError::MembersFull)?;
        group.members[slot] = Some(task);
        group.count += 1;
        Ok(())
    }

    /// Task 死亡时从所在组移除；幂等，非成员返回 `false`。
    pub fn leave(&mut self, task: u32) -> bool {
        for group in self.groups.iter_mut().flatten() {
            if let Some(slot) = group
                .members
                .iter()
                .position(|member| *member == Some(task))
            {
                group.members[slot] = None;
                group.count -= 1;
                return true;
            }
        }
        false
    }

    /// 两阶段销毁：先由 `preflight` 检查全部成员能否原子终止；只有通过才标记
    /// 销毁并返回成员快照。失败时组、成员与表项都不变。
    pub fn destroy(
        &mut self,
        group_id: u32,
        preflight: impl FnOnce(&[Option<u32>]) -> bool,
    ) -> Result<[Option<u32>; MAX_GROUP_MEMBERS], GroupError> {
        let group = self.get_mut(group_id).ok_or(GroupError::NotFound)?;
        if group.destroyed {
            return Err(GroupError::NotFound);
        }
        if !preflight(&group.members) {
            return Err(GroupError::Preflight);
        }
        group.destroyed = true;
        let members = group.members;
        let slot = self
            .groups
            .iter()
            .position(|candidate| candidate.is_some_and(|candidate| candidate.id == group_id))
            .ok_or(GroupError::NotFound)?;
        self.groups[slot] = None;
        Ok(members)
    }

    /// Task 所属组 id。
    pub fn contains(&self, task: u32) -> Option<u32> {
        self.groups
            .iter()
            .flatten()
            .find(|group| group.members.contains(&Some(task)))
            .map(|group| group.id)
    }

    /// 组的成员快照；未知/已销毁组返回 `None`。
    pub fn members(&self, group_id: u32) -> Option<[Option<u32>; MAX_GROUP_MEMBERS]> {
        self.groups
            .iter()
            .flatten()
            .find(|group| group.id == group_id && !group.destroyed)
            .map(|group| group.members)
    }

    fn get_mut(&mut self, group_id: u32) -> Option<&mut Group> {
        self.groups
            .iter_mut()
            .flatten()
            .find(|group| group.id == group_id)
    }
}

impl Default for GroupTable {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_join_destroy_returns_members_and_never_reuses_the_id() {
        let mut table = GroupTable::new();
        let first = table.create().unwrap();
        table.join(first, 3).unwrap();
        table.join(first, 4).unwrap();
        assert_eq!(table.contains(3), Some(first));
        let members = table.destroy(first, |_| true).unwrap();
        assert_eq!(members[0], Some(3));
        assert_eq!(members[1], Some(4));
        assert_eq!(members[2], None);
        assert_eq!(table.contains(3), None);
        assert_eq!(table.destroy(first, |_| true), Err(GroupError::NotFound));
        assert_eq!(table.members(first), None);

        let second = table.create().unwrap();
        assert_ne!(second, first);
        assert_eq!(table.members(first), None);
        assert_eq!(table.members(second), Some([None; MAX_GROUP_MEMBERS]));
    }

    #[test]
    fn membership_is_immutable_and_capacity_bounded() {
        let mut table = GroupTable::new();
        let first = table.create().unwrap();
        let second = table.create().unwrap();
        table.join(first, 3).unwrap();
        assert_eq!(table.join(first, 3), Err(GroupError::AlreadyMember));
        assert_eq!(table.join(second, 3), Err(GroupError::AlreadyMember));
        for task in 0..MAX_GROUP_MEMBERS as u32 {
            if task == 3 {
                continue;
            }
            table.join(first, task).unwrap();
        }
        assert_eq!(table.join(first, 100), Err(GroupError::MembersFull));
        assert_eq!(table.join(999, 100), Err(GroupError::NotFound));
    }

    #[test]
    fn failed_preflight_leaves_every_member_and_the_group_intact() {
        let mut table = GroupTable::new();
        let group = table.create().unwrap();
        table.join(group, 7).unwrap();
        assert_eq!(table.destroy(group, |_| false), Err(GroupError::Preflight));
        assert_eq!(table.contains(7), Some(group));
        assert_eq!(table.members(group).unwrap().iter().flatten().count(), 1);
    }

    #[test]
    fn task_death_removal_is_idempotent_and_group_scoped() {
        let mut table = GroupTable::new();
        let first = table.create().unwrap();
        let second = table.create().unwrap();
        table.join(first, 1).unwrap();
        table.join(second, 2).unwrap();
        assert!(table.leave(1));
        assert!(!table.leave(1));
        assert_eq!(table.contains(1), None);
        assert_eq!(table.contains(2), Some(second));
        assert!(table.leave(2));
    }

    #[test]
    fn group_id_exhaustion_fails_closed() {
        let mut table = GroupTable::new();
        table.next_id = u32::MAX;
        assert_eq!(table.create(), Err(GroupError::Exhausted));
    }
}
