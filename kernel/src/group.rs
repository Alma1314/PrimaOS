//! DG-5-4b-3：受管服务组的固定容量内核表。
//!
//! 组身份单调、永不复用；成员不可变（一个 Task 至多属于一个组）；销毁先预检，
//! 预检失败不改变任何成员。G1-b 的纯模型由 G1-c 接上能力与 syscall：本模块仍只
//! 负责成员/身份/两阶段销毁语义，真实 Task 终止、能力校验与审计在 `bootstrap` 与
//! `syscall` 片完成。
//!
//! 表存储放在静态 arena（每实例一段，按审计区段身份索引），因此不增加
//! `BootstrapState` 的 13 KiB 结构体尺寸——与 `gate` 表同一模式。

use crate::arena::{Arena, ArenaSlice};

/// 同时存在的组上限。
pub const MAX_GROUPS: usize = 8;
/// 单组成员上限（与 `MAX_TASKS` 一致）。
pub const MAX_GROUP_MEMBERS: usize = 18;

#[cfg(not(test))]
const GROUP_REGIONS: usize = 1;
#[cfg(test)]
const GROUP_REGIONS: usize = 512;

static GROUP_ARENA: Arena<Group, MAX_GROUPS, GROUP_REGIONS> = Arena::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupError {
    /// 组表满。
    Full,
    /// 组不存在（含已销毁/销毁失败/旧 id）。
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    id: u32,
    members: [Option<u32>; MAX_GROUP_MEMBERS],
    count: usize,
    destroyed: bool,
    /// 已进入两阶段销毁：拒绝新成员与重复销毁，但仍在表内。
    destroying: bool,
    /// 预检通过后单成员终止失败：保留成员快照供重启清点，不再接受新操作。
    failed: bool,
}

impl Group {
    const EMPTY: Self = Self {
        id: 0,
        members: [None; MAX_GROUP_MEMBERS],
        count: 0,
        destroyed: false,
        destroying: false,
        failed: false,
    };

    fn live(&self) -> bool {
        !self.destroyed && !self.destroying && !self.failed
    }
}

/// 固定容量组表；槽位可复用，但组 id 单调、永不复用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupTable {
    slice: ArenaSlice,
    next_id: u32,
}

impl GroupTable {
    pub fn new() -> Self {
        Self {
            slice: GROUP_ARENA.claim(),
            next_id: 1,
        }
    }

    fn get(&self, index: usize) -> Option<Group> {
        GROUP_ARENA.get(self.slice, index)
    }

    fn set(&self, index: usize, group: Option<Group>) {
        GROUP_ARENA.set(self.slice, index, group);
    }

    fn slot_of(&self, group_id: u32) -> Option<usize> {
        (0..MAX_GROUPS).find(|&index| self.get(index).is_some_and(|group| group.id == group_id))
    }

    /// 创建一个空组并返回新 id；旧 id 永不复用。
    pub fn create(&mut self) -> Result<u32, GroupError> {
        let slot = (0..MAX_GROUPS)
            .find(|&index| self.get(index).is_none())
            .ok_or(GroupError::Full)?;
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).ok_or(GroupError::Exhausted)?;
        self.set(slot, Some(Group { id, ..Group::EMPTY }));
        Ok(id)
    }

    /// 把 Task 加入组；成员不可迁移、不可重复加入。
    pub fn join(&mut self, group_id: u32, task: u32) -> Result<(), GroupError> {
        if self.contains(task).is_some() {
            return Err(GroupError::AlreadyMember);
        }
        let slot = self.slot_of(group_id).ok_or(GroupError::NotFound)?;
        let mut group = self.get(slot).ok_or(GroupError::NotFound)?;
        if !group.live() {
            return Err(GroupError::NotFound);
        }
        if group.count == MAX_GROUP_MEMBERS {
            return Err(GroupError::MembersFull);
        }
        let member = group
            .members
            .iter()
            .position(Option::is_none)
            .ok_or(GroupError::MembersFull)?;
        group.members[member] = Some(task);
        group.count += 1;
        self.set(slot, Some(group));
        Ok(())
    }

    /// Task 死亡时从所在组移除；幂等，非成员返回 `false`。
    pub fn leave(&mut self, task: u32) -> bool {
        for index in 0..MAX_GROUPS {
            let Some(mut group) = self.get(index) else {
                continue;
            };
            if let Some(member) = group
                .members
                .iter()
                .position(|member| *member == Some(task))
            {
                group.members[member] = None;
                group.count -= 1;
                self.set(index, Some(group));
                return true;
            }
        }
        false
    }

    /// 两阶段销毁（模型层）：先由 `preflight` 检查全部成员能否原子终止；只有通过才
    /// 标记销毁并返回成员快照。失败时组、成员与表项都不变。
    pub fn destroy(
        &mut self,
        group_id: u32,
        preflight: impl FnOnce(&[Option<u32>]) -> bool,
    ) -> Result<[Option<u32>; MAX_GROUP_MEMBERS], GroupError> {
        let slot = self.slot_of(group_id).ok_or(GroupError::NotFound)?;
        let group = self.get(slot).ok_or(GroupError::NotFound)?;
        if !group.live() || !preflight(&group.members) {
            return Err(GroupError::Preflight);
        }
        self.set(slot, None);
        Ok(group.members)
    }

    /// 内核两阶段销毁的第一步：预检通过后把组标记为“销毁中”并返回成员快照。
    ///
    /// 之后必须调用 [`Self::finish_destroy`]（全部成员已终止）或
    /// [`Self::fail_destroy`]（部分终止失败，保留成员供清点）。两步之间拒绝新加入。
    pub fn begin_destroy(
        &mut self,
        group_id: u32,
    ) -> Result<[Option<u32>; MAX_GROUP_MEMBERS], GroupError> {
        let slot = self.slot_of(group_id).ok_or(GroupError::NotFound)?;
        let mut group = self.get(slot).ok_or(GroupError::NotFound)?;
        if !group.live() {
            return Err(GroupError::NotFound);
        }
        group.destroying = true;
        self.set(slot, Some(group));
        Ok(group.members)
    }

    /// 全部成员成功终止后移除组表项。
    pub fn finish_destroy(&mut self, group_id: u32) {
        if let Some(slot) = self.slot_of(group_id) {
            self.set(slot, None);
        }
    }

    /// 预检通过但单成员终止失败：标记失败并保留成员，后续操作返回确定错误。
    pub fn fail_destroy(&mut self, group_id: u32) {
        if let Some(slot) = self.slot_of(group_id) {
            let mut group = self.get(slot).expect("group slot");
            group.destroying = false;
            group.failed = true;
            self.set(slot, Some(group));
        }
    }

    /// Task 所属组 id。
    pub fn contains(&self, task: u32) -> Option<u32> {
        (0..MAX_GROUPS)
            .filter_map(|index| self.get(index))
            .find(|group| group.members.contains(&Some(task)))
            .map(|group| group.id)
    }

    /// 组的成员快照；未知/已销毁/销毁中/失败的组返回 `None`。
    pub fn members(&self, group_id: u32) -> Option<[Option<u32>; MAX_GROUP_MEMBERS]> {
        self.slot_of(group_id)
            .and_then(|slot| self.get(slot))
            .filter(|group| group.live())
            .map(|group| group.members)
    }

    /// 组当前可操作（存在且未销毁/销毁中/失败）。
    pub fn live(&self, group_id: u32) -> bool {
        self.slot_of(group_id)
            .and_then(|slot| self.get(slot))
            .is_some_and(|group| group.live())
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

    #[test]
    fn two_phase_destroy_blocks_joins_and_preserves_members_on_failure() {
        let mut table = GroupTable::new();
        let group = table.create().unwrap();
        table.join(group, 3).unwrap();
        let members = table.begin_destroy(group).unwrap();
        assert_eq!(members[0], Some(3));
        // 销毁中：不再接受新成员，也不再报告可操作成员。
        assert_eq!(table.join(group, 4), Err(GroupError::NotFound));
        assert_eq!(table.members(group), None);
        assert!(!table.live(group));
        // 部分成员仍在终止途中死亡：leave 仍能清成员。
        assert!(table.leave(3));
        table.fail_destroy(group);
        assert!(!table.live(group));
        assert_eq!(table.begin_destroy(group), Err(GroupError::NotFound));
        // 已失败组仍保留“成员已离开”的空快照，供清点。
        assert_eq!(table.contains(3), None);
    }

    #[test]
    fn finish_destroy_removes_the_slot_and_old_id_never_matches() {
        let mut table = GroupTable::new();
        let group = table.create().unwrap();
        table.join(group, 5).unwrap();
        let _ = table.begin_destroy(group).unwrap();
        table.finish_destroy(group);
        assert!(!table.live(group));
        assert_eq!(table.members(group), None);
        // 表项移除后成员集合随之消失，leave 无可移除。
        assert!(!table.leave(5));
        assert_eq!(table.contains(5), None);
        let next = table.create().unwrap();
        assert_ne!(next, group);
    }
}
