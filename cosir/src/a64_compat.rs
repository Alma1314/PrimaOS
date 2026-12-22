//! 7-H 有界 COMPAT-TEST 的宿主参考语义模型。
//!
//! 本模块独立用抽象状态机（能力表、Segment 页帧、任务页映射、就绪/阻塞任务与
//! 邮箱）重放冻结的 AArch64 机制场景，产生与 QEMU 端 `A64|<case>|status=<value>`
//! 相同的规范观察行。它只建模
//! `docs/superpowers/specs/2026-12-22-stage7-7h-aarch64-mechanisms.md`
//! 冻结的四类机制观察，不是 POSIX/Linux 兼容模型，也不替代 Lean 证明。

use std::collections::BTreeMap;

macro_rules! report_result {
    ($model:expr, $case:expr, $expr:expr $(,)?) => {{
        let value = $expr;
        $model.report_result($case, value);
    }};
}

const RIGHT_DERIVE: u64 = 1 << 0;
const RIGHT_SEG_MAP_R: u64 = 1 << 1;
const RIGHT_SEG_MAP_W: u64 = 1 << 2;
const RIGHT_SEG_MAP_X: u64 = 1 << 3;
const RIGHT_SEG_DESTROY: u64 = 1 << 4;
const RIGHT_TASK_SEND: u64 = 1 << 5;
const RIGHT_TASK_MANAGE_VSPACE: u64 = 1 << 6;
const RIGHT_TASK_DESTROY: u64 = 1 << 7;

const TASK_RIGHTS: u64 =
    RIGHT_DERIVE | RIGHT_TASK_SEND | RIGHT_TASK_MANAGE_VSPACE | RIGHT_TASK_DESTROY;
const SEGMENT_RIGHTS: u64 =
    RIGHT_DERIVE | RIGHT_SEG_MAP_R | RIGHT_SEG_MAP_W | RIGHT_SEG_MAP_X | RIGHT_SEG_DESTROY;

const ACCESS_R: u64 = RIGHT_SEG_MAP_R;
const ACCESS_W: u64 = RIGHT_SEG_MAP_W;
const ACCESS_X: u64 = RIGHT_SEG_MAP_X;
const ACCESS_RW: u64 = ACCESS_R | ACCESS_W;

const ENOENT: i64 = -2;
const EAGAIN: i64 = -11;
const EACCES: i64 = -13;
const EFAULT: i64 = -14;
const EINVAL: i64 = -22;
const ENOSPC: i64 = -28;

const USER_BASE: u64 = 0x8000_0000;
const USER_END: u64 = 0xC000_0000;
const TEST_VA0: u64 = 0x9000_0000;
const TEST_VA1: u64 = 0x9010_0000;
const TEST_VA_RO: u64 = 0x9020_0000;
const TEST_VA_RO_UNUSED: u64 = 0x9030_0000;
const ECHO_ARG: u64 = 0x1234;
const ECHO_MASK: u64 = 0xFFFF_0000_FFFF_0000;
const IPC_PAYLOAD: u64 = 0x1234_5678;
const MEM_PAGE0_VALUE: u64 = 0x1122_3344;
const MEM_PAGE1_VALUE: u64 = 0x5566_7788;
const SECRET_VALUE: u64 = 0x1234_ABCD;
const MAX_SEG_PAGES: usize = 16;
const PAGE: u64 = 4096;
const MAX_TASKS: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Init,
    IpcRecv,
    Spin,
    Fault,
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Obj {
    Task(u32),
    Segment(u32),
}

#[derive(Clone, Copy)]
struct Cap {
    active: bool,
    owner: u32,
    obj: Obj,
    rights: u64,
    parent: u32,
}

#[derive(Clone, Copy)]
struct Segment {
    alive: bool,
    pages: u32,
    access: u64,
    mapped_refs: u32,
    frames: [u64; MAX_SEG_PAGES],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TaskState {
    Ready,
    Running,
    BlockedRecv,
    Dead,
}

#[derive(Clone, Copy)]
struct Mapping {
    seg: u32,
    page: u32,
}

struct RefTask {
    role: Role,
    phase: u32,
    state: TaskState,
    self_cap: u64,
    mailbox: Option<u64>,
    maps: BTreeMap<u64, Mapping>,
}

impl RefTask {
    fn new(_id: u32, role: Role) -> Self {
        Self {
            role,
            phase: 0,
            state: TaskState::Ready,
            self_cap: 0,
            mailbox: None,
            maps: BTreeMap::new(),
        }
    }
}

struct Model {
    lines: Vec<String>,
    caps: Vec<Cap>,
    segs: Vec<Segment>,
    tasks: Vec<Option<RefTask>>,
    next_task: u32,
    next_seg: u32,
    current: u32,
    saved_seg2: u64,
    saved_ipc_cap: u64,
    saved_spin_cap: u64,
    saved_exit_cap: u64,
}

impl Model {
    fn new() -> Self {
        Self {
            lines: Vec::new(),
            caps: Vec::new(),
            segs: vec![
                Segment {
                    alive: false,
                    pages: 0,
                    access: 0,
                    mapped_refs: 0,
                    frames: [0; MAX_SEG_PAGES],
                };
                17
            ],
            tasks: (0..MAX_TASKS).map(|_| None).collect(),
            next_task: 1,
            next_seg: 1,
            current: 0,
            saved_seg2: 0,
            saved_ipc_cap: 0,
            saved_spin_cap: 0,
            saved_exit_cap: 0,
        }
    }

    fn report(&mut self, case: &str, value: i64) {
        self.lines.push(format!("A64|{case}|status={value}"));
    }

    fn report_result<T>(&mut self, case: &str, result: Result<T, i64>) {
        let value = match result {
            Ok(_) => 0,
            Err(error) => error,
        };
        self.report(case, value);
    }

    fn task(&self, id: u32) -> &RefTask {
        self.tasks[id as usize].as_ref().expect("live task")
    }

    fn task_mut(&mut self, id: u32) -> &mut RefTask {
        self.tasks[id as usize].as_mut().expect("live task")
    }

    fn mint_cap(&mut self, owner: u32, obj: Obj, rights: u64, parent: u32) -> Result<u64, i64> {
        if self.caps.len() >= 256 {
            return Err(ENOSPC);
        }
        self.caps.push(Cap {
            active: true,
            owner,
            obj,
            rights,
            parent,
        });
        Ok(self.caps.len() as u64)
    }

    fn resolve_cap(&self, caller: u32, handle: u64) -> Result<Cap, i64> {
        if handle == 0 {
            return Err(EINVAL);
        }
        let Some(cap) = self.caps.get((handle - 1) as usize).copied() else {
            return Err(ENOENT);
        };
        if cap.owner != caller {
            return Err(EACCES);
        }
        if !cap.active {
            return Err(ENOENT);
        }
        Ok(cap)
    }

    fn object_alive(&self, obj: Obj) -> bool {
        match obj {
            Obj::Task(id) => self
                .tasks
                .get(id as usize)
                .and_then(|slot| slot.as_ref())
                .is_some_and(|task| task.state != TaskState::Dead),
            Obj::Segment(id) => self
                .segs
                .get(id as usize)
                .is_some_and(|segment| segment.alive),
        }
    }

    fn authorize(&self, caller: u32, handle: u64, required: u64) -> Result<Cap, i64> {
        let cap = self.resolve_cap(caller, handle)?;
        if cap.rights & required != required {
            return Err(EACCES);
        }
        if !self.object_alive(cap.obj) {
            return Err(EACCES);
        }
        Ok(cap)
    }

    fn derive(&mut self, caller: u32, handle: u64, requested: u64) -> Result<u64, i64> {
        let parent = self.resolve_cap(caller, handle)?;
        if !self.object_alive(parent.obj) {
            return Err(EACCES);
        }
        if requested == 0 {
            return Err(EINVAL);
        }
        let allowed = match parent.obj {
            Obj::Task(_) => TASK_RIGHTS,
            Obj::Segment(_) => SEGMENT_RIGHTS,
        };
        if requested & !allowed != 0 {
            return Err(EINVAL);
        }
        if parent.rights & RIGHT_DERIVE == 0 || requested & !parent.rights != 0 {
            return Err(EACCES);
        }
        self.mint_cap(parent.owner, parent.obj, requested, handle as u32)
    }

    fn drop_cap(&mut self, caller: u32, handle: u64) -> Result<(), i64> {
        self.resolve_cap(caller, handle)?;
        let target = handle as u32;
        for candidate in 1..=self.caps.len() as u32 {
            let cap = self.caps[(candidate - 1) as usize];
            if !cap.active {
                continue;
            }
            let mut ancestor = cap.parent;
            let mut revoked = candidate == target;
            while ancestor != 0 {
                if ancestor == target {
                    revoked = true;
                    break;
                }
                ancestor = self.caps[(ancestor - 1) as usize].parent;
            }
            if revoked {
                self.caps[(candidate - 1) as usize].active = false;
            }
        }
        Ok(())
    }

    fn seg_create(&mut self, caller: u32, pages: u64, access: u64) -> Result<u64, i64> {
        if pages == 0 || access == 0 || access & !(ACCESS_R | ACCESS_W | ACCESS_X) != 0 {
            return Err(EINVAL);
        }
        if pages as usize > MAX_SEG_PAGES {
            return Err(ENOENT);
        }
        if self.next_seg as usize > 16 {
            return Err(ENOENT);
        }
        let id = self.next_seg;
        self.next_seg += 1;
        self.segs[id as usize] = Segment {
            alive: true,
            pages: pages as u32,
            access,
            mapped_refs: 0,
            frames: [0; MAX_SEG_PAGES],
        };
        self.mint_cap(
            caller,
            Obj::Segment(id),
            RIGHT_DERIVE | RIGHT_SEG_DESTROY | access,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn seg_map(
        &mut self,
        caller: u32,
        seg_cap: u64,
        task_cap: u64,
        offset: u64,
        base: u64,
        pages: u64,
        access: u64,
    ) -> Result<(), i64> {
        if pages == 0 || access == 0 || access & !(ACCESS_R | ACCESS_W | ACCESS_X) != 0 {
            return Err(EINVAL);
        }
        let cap = self.authorize(caller, seg_cap, RIGHT_DERIVE)?;
        let Obj::Segment(seg_id) = cap.obj else {
            return Err(ENOENT);
        };
        let segment = self.segs[seg_id as usize];
        if access & !segment.access != 0 {
            return Err(EACCES);
        }
        if (access & ACCESS_R != 0 && cap.rights & RIGHT_SEG_MAP_R == 0)
            || (access & ACCESS_W != 0 && cap.rights & RIGHT_SEG_MAP_W == 0)
            || (access & ACCESS_X != 0 && cap.rights & RIGHT_SEG_MAP_X == 0)
        {
            return Err(EACCES);
        }
        if offset + pages > u64::from(segment.pages) {
            return Err(EFAULT);
        }
        if !base.is_multiple_of(PAGE)
            || base < USER_BASE
            || base
                .checked_add(pages * PAGE)
                .is_none_or(|end| end > USER_END)
        {
            return Err(EFAULT);
        }
        let task_authority = self.authorize(caller, task_cap, RIGHT_TASK_MANAGE_VSPACE)?;
        let Obj::Task(task_id) = task_authority.obj else {
            return Err(EACCES);
        };
        for page in 0..pages {
            if self.task(task_id).maps.contains_key(&(base + page * PAGE)) {
                return Err(EACCES);
            }
        }
        for page in 0..pages {
            self.task_mut(task_id).maps.insert(
                base + page * PAGE,
                Mapping {
                    seg: seg_id,
                    page: (offset + page) as u32,
                },
            );
        }
        self.segs[seg_id as usize].mapped_refs += pages as u32;
        Ok(())
    }

    fn seg_unmap(&mut self, caller: u32, task_cap: u64, base: u64, pages: u64) -> Result<(), i64> {
        if pages == 0 {
            return Err(EINVAL);
        }
        if !base.is_multiple_of(PAGE)
            || base < USER_BASE
            || base
                .checked_add(pages * PAGE)
                .is_none_or(|end| end > USER_END)
        {
            return Err(EFAULT);
        }
        let authority = self.authorize(caller, task_cap, RIGHT_TASK_MANAGE_VSPACE)?;
        let Obj::Task(task_id) = authority.obj else {
            return Err(EACCES);
        };
        for page in 0..pages {
            if !self.task(task_id).maps.contains_key(&(base + page * PAGE)) {
                return Err(ENOENT);
            }
        }
        for page in 0..pages {
            let Some(mapping) = self.task_mut(task_id).maps.remove(&(base + page * PAGE)) else {
                continue;
            };
            let seg = mapping.seg as usize;
            if self.segs[seg].mapped_refs > 0 {
                self.segs[seg].mapped_refs -= 1;
            }
        }
        Ok(())
    }

    fn seg_destroy(&mut self, caller: u32, seg_cap: u64) -> Result<(), i64> {
        let cap = self.authorize(caller, seg_cap, RIGHT_SEG_DESTROY)?;
        let Obj::Segment(seg_id) = cap.obj else {
            return Err(EACCES);
        };
        if self.segs[seg_id as usize].mapped_refs != 0 {
            return Err(EACCES);
        }
        self.segs[seg_id as usize].alive = false;
        Ok(())
    }

    fn user_read(&self, task_id: u32, va: u64) -> Option<u64> {
        let mapping = self.task(task_id).maps.get(&va)?;
        Some(self.segs[mapping.seg as usize].frames[mapping.page as usize])
    }

    fn user_write(&mut self, task_id: u32, va: u64, value: u64) -> bool {
        let Some(mapping) = self.task(task_id).maps.get(&va).copied() else {
            return false;
        };
        self.segs[mapping.seg as usize].frames[mapping.page as usize] = value;
        true
    }

    fn spawn(&mut self, caller: u32, role: Role) -> Result<u64, i64> {
        if self.next_task as usize >= MAX_TASKS {
            return Err(ENOSPC);
        }
        let id = self.next_task;
        self.next_task += 1;
        let self_cap = self.mint_cap(id, Obj::Task(id), TASK_RIGHTS, 0)?;
        let mut task = RefTask::new(id, role);
        task.self_cap = self_cap;
        self.tasks[id as usize] = Some(task);
        self.mint_cap(caller, Obj::Task(id), TASK_RIGHTS, 0)
    }

    fn task_info(&self, caller: u32, selector: u64, handle: u64) -> Result<u64, i64> {
        if selector != 4 {
            return Err(EINVAL);
        }
        let cap = self.authorize(caller, handle, RIGHT_TASK_SEND)?;
        match cap.obj {
            Obj::Task(id) => Ok(u64::from(id)),
            Obj::Segment(_) => Err(EACCES),
        }
    }

    fn send(&mut self, caller: u32, receiver: u64, cap: u64, payload: u64) -> Result<(), i64> {
        let receiver = u32::try_from(receiver).map_err(|_| EINVAL)?;
        let cap = self.authorize(caller, cap, RIGHT_TASK_SEND)?;
        let Obj::Task(target) = cap.obj else {
            return Err(EACCES);
        };
        if target != receiver || !self.object_alive(Obj::Task(target)) {
            return Err(EACCES);
        }
        let task = self.task_mut(target);
        if task.state == TaskState::BlockedRecv {
            task.mailbox = Some(payload);
            task.state = TaskState::Ready;
            Ok(())
        } else if task.mailbox.is_some() {
            Err(EAGAIN)
        } else {
            task.mailbox = Some(payload);
            Ok(())
        }
    }

    fn recv_try(&mut self, task_id: u32) -> Option<u64> {
        self.task_mut(task_id).mailbox.take()
    }

    fn release_task(&mut self, id: u32) {
        for cap in &mut self.caps {
            if cap.owner == id {
                cap.active = false;
            }
        }
        let Some(mut task) = self.tasks[id as usize].take() else {
            return;
        };
        for mapping in task.maps.values() {
            let seg = mapping.seg as usize;
            if self.segs[seg].mapped_refs > 0 {
                self.segs[seg].mapped_refs -= 1;
            }
        }
        task.maps.clear();
        task.mailbox = None;
        task.state = TaskState::Dead;
        // 保留 Dead 槽位以维持“任务 id 不复用”的对象身份。
        self.tasks[id as usize] = Some(task);
    }

    fn pick_next_after(&self, after: u32) -> Option<u32> {
        let count = MAX_TASKS - 1;
        for step in 1..MAX_TASKS {
            let id = ((after as usize - 1 + step) % count) + 1;
            if self
                .tasks
                .get(id)
                .and_then(|slot| slot.as_ref())
                .is_some_and(|task| task.state == TaskState::Ready)
            {
                return Some(id as u32);
            }
        }
        None
    }

    fn switch_after(&mut self, previous: u32) {
        match self.pick_next_after(previous) {
            Some(next) => {
                self.task_mut(next).state = TaskState::Running;
                self.current = next;
            }
            None => self.current = 0,
        }
    }

    fn yield_current(&mut self, task_id: u32) {
        self.task_mut(task_id).state = TaskState::Ready;
        self.switch_after(task_id);
    }

    fn block_recv(&mut self, task_id: u32) {
        self.task_mut(task_id).state = TaskState::BlockedRecv;
        match self.pick_next_after(task_id) {
            Some(next) => {
                self.task_mut(next).state = TaskState::Running;
                self.current = next;
            }
            None => panic!("reference model deadlock: all tasks blocked"),
        }
    }

    fn preempt_current(&mut self) {
        let current = self.current;
        self.task_mut(current).state = TaskState::Ready;
        match self.pick_next_after(current) {
            Some(next) => {
                self.task_mut(next).state = TaskState::Running;
                self.current = next;
            }
            None => self.task_mut(current).state = TaskState::Running,
        }
    }

    fn exit_current(&mut self, task_id: u32) {
        self.release_task(task_id);
        self.switch_after(task_id);
    }

    fn destroy_task(&mut self, caller: u32, cap: u64) -> Result<(), i64> {
        let cap = self.authorize(caller, cap, RIGHT_TASK_DESTROY)?;
        let Obj::Task(target) = cap.obj else {
            return Err(EACCES);
        };
        if target == caller {
            return Err(EACCES);
        }
        self.release_task(target);
        Ok(())
    }

    fn balanced(&self) -> bool {
        self.segs.iter().all(|segment| !segment.alive)
            && self.tasks.iter().all(|slot| match slot {
                None => true,
                Some(task) => task.state == TaskState::Dead && task.maps.is_empty(),
            })
    }
}

fn step_init(model: &mut Model, task_id: u32, phase: u32) {
    match phase {
        0 => {
            let self_cap = model.task(task_id).self_cap;
            model.report("task_id_init", i64::from(task_id));
            model.report("echo", (ECHO_ARG ^ ECHO_MASK) as i64);
            model.report("sys_zero", -22);
            model.report("sys_unknown", -38);

            let d1 = model.derive(task_id, self_cap, TASK_RIGHTS).expect("d1");
            model.report("cap_derive_ok", 0);
            let d_limited = model
                .derive(task_id, d1, RIGHT_DERIVE | RIGHT_TASK_SEND)
                .expect("d_limited");
            model.report("cap_derive_subset_ok", 0);
            report_result!(
                model,
                "cap_derive_escalate",
                model.derive(task_id, d_limited, RIGHT_TASK_DESTROY)
            );
            report_result!(
                model,
                "cap_derive_wrong_type",
                model.derive(task_id, self_cap, RIGHT_SEG_MAP_R)
            );
            report_result!(model, "cap_derive_zero", model.derive(task_id, self_cap, 0));
            let grandchild = model
                .derive(task_id, d1, RIGHT_DERIVE | RIGHT_TASK_SEND)
                .expect("grandchild");
            report_result!(
                model,
                "cap_drop_tree",
                model.drop_cap(task_id, d1).map(|()| 0)
            );
            report_result!(
                model,
                "cap_parent_dropped",
                model.derive(task_id, d_limited, RIGHT_DERIVE)
            );
            report_result!(
                model,
                "cap_child_revoked",
                model.derive(task_id, grandchild, RIGHT_DERIVE)
            );
            report_result!(
                model,
                "cap_drop_twice",
                model.drop_cap(task_id, d1).map(|()| 0)
            );
            report_result!(
                model,
                "cap_root_survives",
                model.derive(task_id, self_cap, RIGHT_DERIVE)
            );

            let seg1 = model.seg_create(task_id, 2, ACCESS_RW).expect("seg1");
            model.report("mem_create_ok", 0);
            report_result!(
                model,
                "mem_create_zero",
                model.seg_create(task_id, 0, ACCESS_RW)
            );
            report_result!(
                model,
                "mem_create_bad_access",
                model.seg_create(task_id, 1, 0)
            );
            report_result!(
                model,
                "mem_map_ok",
                model
                    .seg_map(task_id, seg1, self_cap, 0, TEST_VA0, 2, ACCESS_RW)
                    .map(|()| 0),
            );
            model.user_write(task_id, TEST_VA0, MEM_PAGE0_VALUE);
            model.user_write(task_id, TEST_VA0 + PAGE, MEM_PAGE1_VALUE);
            model.report(
                "mem_read_page0",
                model.user_read(task_id, TEST_VA0).expect("page0") as i64,
            );
            model.report(
                "mem_read_page1",
                model.user_read(task_id, TEST_VA0 + PAGE).expect("page1") as i64,
            );
            report_result!(
                model,
                "mem_map_overlap",
                model.seg_map(task_id, seg1, self_cap, 0, TEST_VA0, 1, ACCESS_RW),
            );
            report_result!(
                model,
                "mem_map_unaligned",
                model.seg_map(task_id, seg1, self_cap, 0, TEST_VA0 + 1, 1, ACCESS_RW),
            );
            report_result!(
                model,
                "mem_map_oob",
                model.seg_map(task_id, seg1, self_cap, 2, TEST_VA1, 1, ACCESS_RW),
            );

            let seg_ro = model.seg_create(task_id, 1, ACCESS_R).expect("seg_ro");
            report_result!(
                model,
                "mem_ro_map_ok",
                model.seg_map(task_id, seg_ro, self_cap, 0, TEST_VA_RO, 1, ACCESS_R),
            );
            report_result!(
                model,
                "mem_map_ro_denied",
                model.seg_map(task_id, seg_ro, self_cap, 0, TEST_VA_RO_UNUSED, 1, ACCESS_W,),
            );
            let seg_ro_nomap = model.derive(task_id, seg_ro, RIGHT_DERIVE).expect("nomap");
            report_result!(
                model,
                "mem_ro_derive_nomap",
                model.seg_map(
                    task_id,
                    seg_ro_nomap,
                    self_cap,
                    0,
                    TEST_VA_RO_UNUSED,
                    1,
                    ACCESS_R,
                ),
            );
            report_result!(
                model,
                "mem_destroy_mapped",
                model.seg_destroy(task_id, seg_ro).map(|()| 0),
            );
            report_result!(
                model,
                "mem_ro_unmap_ok",
                model
                    .seg_unmap(task_id, self_cap, TEST_VA_RO, 1)
                    .map(|()| 0),
            );
            report_result!(
                model,
                "mem_ro_destroy_ok",
                model.seg_destroy(task_id, seg_ro).map(|()| 0),
            );
            report_result!(
                model,
                "mem_seg_dead_map",
                model.seg_map(task_id, seg_ro, self_cap, 0, TEST_VA_RO_UNUSED, 1, ACCESS_R,),
            );
            report_result!(
                model,
                "mem_seg_dead_destroy",
                model.seg_destroy(task_id, seg_ro_nomap).map(|()| 0),
            );
            report_result!(
                model,
                "mem_unmap_ok",
                model.seg_unmap(task_id, self_cap, TEST_VA0, 2).map(|()| 0),
            );
            report_result!(
                model,
                "mem_unmap_again",
                model.seg_unmap(task_id, self_cap, TEST_VA0, 2),
            );
            report_result!(
                model,
                "mem_destroy_ok",
                model.seg_destroy(task_id, seg1).map(|()| 0),
            );

            let seg2 = model.seg_create(task_id, 1, ACCESS_RW).expect("seg2");
            let _ = model.seg_map(task_id, seg2, self_cap, 0, TEST_VA0, 1, ACCESS_RW);
            model.user_write(task_id, TEST_VA0, SECRET_VALUE);
            model.report(
                "mem_secret_read",
                model.user_read(task_id, TEST_VA0).expect("secret") as i64,
            );
            model.saved_seg2 = seg2;
            report_result!(model, "task_spawn_fault", model.spawn(task_id, Role::Fault));
            model.task_mut(task_id).phase = 1;
            model.yield_current(task_id);
        }
        1 => {
            let self_cap = model.task(task_id).self_cap;
            let secret = match model.user_read(task_id, TEST_VA0) {
                Some(value) => value as i64,
                None => -1,
            };
            model.report("mem_isolation_secret", secret);
            model.report("mem_neighbor_progress", 0);
            let unmap = model.seg_unmap(task_id, self_cap, TEST_VA0, 1);
            let destroy = model.seg_destroy(task_id, model.saved_seg2);
            let cleanup = match (unmap, destroy) {
                (Ok(()), Ok(())) => 0,
                (Err(error), _) => error,
                (_, Err(error)) => error,
            };
            model.report("mem_isolation_cleanup", cleanup);

            let ipc_cap = model.spawn(task_id, Role::IpcRecv).expect("spawn ipc");
            model.saved_ipc_cap = ipc_cap;
            model.report("task_spawn_ipc", 0);
            let peer = model.task_info(task_id, 4, ipc_cap).expect("peer id");
            model.report("ipc_peer_id", peer as i64);
            let no_send = model
                .derive(task_id, ipc_cap, RIGHT_DERIVE | RIGHT_TASK_DESTROY)
                .expect("no_send");
            report_result!(
                model,
                "ipc_send_no_right",
                model.send(task_id, peer, no_send, IPC_PAYLOAD),
            );
            report_result!(
                model,
                "ipc_send_wrong_receiver",
                model.send(task_id, peer + 1, ipc_cap, IPC_PAYLOAD),
            );
            report_result!(
                model,
                "ipc_send_ok",
                model.send(task_id, peer, ipc_cap, IPC_PAYLOAD),
            );
            model.task_mut(task_id).phase = 2;
            model.yield_current(task_id);
        }
        2 => {
            let self_cap = model.task(task_id).self_cap;
            model.report("ipc_blocked_parent_progress", 0);
            let peer = model
                .task_info(task_id, 4, model.saved_ipc_cap)
                .expect("peer id");
            report_result!(
                model,
                "ipc_send2_ok",
                model.send(task_id, peer, model.saved_ipc_cap, self_cap),
            );
            model.task_mut(task_id).phase = 3;
            model.yield_current(task_id);
        }
        3 => {
            model.report("ipc_parent_after_wake", 0);
            let spin_cap = model.spawn(task_id, Role::Spin).expect("spawn spin");
            model.saved_spin_cap = spin_cap;
            model.report("task_spawn_spin", 0);
            model.task_mut(task_id).phase = 4;
            model.yield_current(task_id);
        }
        4 => {
            model.report("sched_preempt_progress", 0);
            report_result!(
                model,
                "sched_task_destroy",
                model
                    .destroy_task(task_id, model.saved_spin_cap)
                    .map(|()| 0),
            );
            report_result!(
                model,
                "sched_task_cap_dead",
                model.task_info(task_id, 4, model.saved_spin_cap),
            );
            let exit_cap = model.spawn(task_id, Role::Exit).expect("spawn exit");
            model.saved_exit_cap = exit_cap;
            model.report("task_spawn_exit", 0);
            model.task_mut(task_id).phase = 5;
            model.yield_current(task_id);
        }
        5 => {
            report_result!(
                model,
                "exit_child_cap_dead",
                model.task_info(task_id, 4, model.saved_exit_cap),
            );
            model.exit_current(task_id);
        }
        _ => unreachable!("init phase out of range"),
    }
}

fn step_ipc(model: &mut Model, task_id: u32) {
    loop {
        match model.task(task_id).phase {
            0 => match model.recv_try(task_id) {
                Some(value) => {
                    model.report("ipc_recv_payload", value as i64);
                    model.task_mut(task_id).phase = 1;
                }
                None => {
                    model.block_recv(task_id);
                    return;
                }
            },
            1 => match model.recv_try(task_id) {
                Some(value) => {
                    model.report("ipc_recv2_got", i64::from(value != 0));
                    let foreign = model.derive(task_id, value, RIGHT_DERIVE);
                    report_result!(model, "cap_wrong_owner", foreign);
                    let nonblock = match model.recv_try(task_id) {
                        Some(_) => 0,
                        None => EAGAIN,
                    };
                    model.report("ipc_recv_nonblock_empty", nonblock);
                    model.exit_current(task_id);
                    return;
                }
                None => {
                    model.block_recv(task_id);
                    return;
                }
            },
            _ => unreachable!("ipc phase out of range"),
        }
    }
}

fn step_fault(model: &mut Model, task_id: u32) {
    // 子任务页表没有 TEST_VA0 映射：真实内核记录数据中止并终止任务。
    if model.user_read(task_id, TEST_VA0).is_none() {
        model.report("fault_isolated", 0);
    } else {
        model.report("fault_isolated", 1);
    }
    model.exit_current(task_id);
}

fn step_exit(model: &mut Model, task_id: u32) {
    model.report("exit_child_alive", i64::from(task_id));
    model.exit_current(task_id);
}

/// 计算冻结 AArch64 机制场景的宿主参考观察（不含最终 `A64DONE` 标记）。
pub fn reference_trace() -> Vec<String> {
    let mut model = Model::new();
    model.report("boot", 0);
    let self_cap = model
        .mint_cap(1, Obj::Task(1), TASK_RIGHTS, 0)
        .expect("init self cap");
    let mut init = RefTask::new(1, Role::Init);
    init.self_cap = self_cap;
    init.state = TaskState::Running;
    model.tasks[1] = Some(init);
    model.next_task = 2;
    model.current = 1;

    let mut steps = 0usize;
    while model.current != 0 {
        steps += 1;
        assert!(steps < 10_000, "reference model did not converge");
        let task_id = model.current;
        let role = model.task(task_id).role;
        let phase = model.task(task_id).phase;
        match role {
            Role::Init => step_init(&mut model, task_id, phase),
            Role::IpcRecv => step_ipc(&mut model, task_id),
            Role::Spin => model.preempt_current(),
            Role::Fault => step_fault(&mut model, task_id),
            Role::Exit => step_exit(&mut model, task_id),
        }
    }
    let fail = if model.balanced() { 0 } else { 1 };
    model.report("frames_balanced", fail);
    model.lines
}
