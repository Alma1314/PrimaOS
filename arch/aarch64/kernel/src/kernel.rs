//! AArch64 单核机制内核状态机：能力、Segment/页表、任务/IPC 与抢占调度。
//!
//! 所有可变状态集中在 `STATE`；内核态硬件中断被硬件入口屏蔽，因此无锁。
//! 所有内存访问经 `prima_aarch64_ostd::mm` 或安全切片，保持零 `unsafe`。

use prima_aarch64_abi::*;
use prima_aarch64_ostd::boot::{self, TrapFrame};
use prima_aarch64_ostd::mm;
use prima_aarch64_ostd::sync::StaticCell;

use crate::elf;
use crate::frames;
use crate::paging;
use crate::report;

const MAX_TASKS: usize = 12; // id 1..=11，单调不复用
const MAX_CAPS: usize = 256;
const MAX_SEGS: usize = 16;
const MAX_SEG_PAGES: usize = 16;
const MAX_MAPPED_PAGES: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Obj {
    Task(u32),
    Segment(u32),
}

#[derive(Clone, Copy)]
struct Cap {
    used: bool,
    active: bool,
    owner: u32,
    obj: Obj,
    rights: u64,
    parent: u32,
}

impl Cap {
    const EMPTY: Self = Self {
        used: false,
        active: false,
        owner: 0,
        obj: Obj::Task(0),
        rights: 0,
        parent: 0,
    };
}

#[derive(Clone, Copy)]
struct Segment {
    alive: bool,
    pages: u32,
    access: u64,
    mapped_refs: u64,
    frames: [u64; MAX_SEG_PAGES],
}

impl Segment {
    const EMPTY: Self = Self {
        alive: false,
        pages: 0,
        access: 0,
        mapped_refs: 0,
        frames: [0; MAX_SEG_PAGES],
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TState {
    Unused,
    Ready,
    Running,
    BlockedRecv,
    Sleeping(u64),
    Dead,
}

#[derive(Clone, Copy)]
struct Task {
    state: TState,
    role: u64,
    l1_phys: u64,
    frame: TrapFrame,
    frames: [u64; frames::MAX_TASK_FRAMES],
    frame_count: usize,
    tables: [u64; paging::MAX_TASK_TABLES],
    table_count: usize,
    map_va: [u64; MAX_MAPPED_PAGES],
    map_seg: [u32; MAX_MAPPED_PAGES],
    map_count: usize,
    mailbox: u64,
    has_mailbox: bool,
    self_cap: u64,
}

impl Task {
    const EMPTY: Self = Self {
        state: TState::Unused,
        role: 0,
        l1_phys: 0,
        frame: TrapFrame::EMPTY,
        frames: [0; frames::MAX_TASK_FRAMES],
        frame_count: 0,
        tables: [0; paging::MAX_TASK_TABLES],
        table_count: 0,
        map_va: [0; MAX_MAPPED_PAGES],
        map_seg: [0; MAX_MAPPED_PAGES],
        map_count: 0,
        mailbox: 0,
        has_mailbox: false,
        self_cap: 0,
    };
}

struct State {
    tasks: [Task; MAX_TASKS],
    caps: [Cap; MAX_CAPS],
    segs: [Segment; MAX_SEGS + 1],
    current: u32,
    next_task_id: u32,
    next_cap_id: u32,
    next_seg_id: u32,
    tick: u64,
    fault_count: u32,
    timer_users: u32,
    epoch: Option<u64>,
    quantum: Option<u64>,
}

const fn new_state() -> State {
    State {
        tasks: [Task::EMPTY; MAX_TASKS],
        caps: [Cap::EMPTY; MAX_CAPS],
        segs: [Segment::EMPTY; MAX_SEGS + 1],
        current: 0,
        next_task_id: 1,
        next_cap_id: 1,
        next_seg_id: 1,
        tick: 0,
        fault_count: 0,
        timer_users: 0,
        epoch: None,
        quantum: None,
    }
}

struct LocalRoot;
impl prima_hal::LocalAddressSpace for LocalRoot {
    fn install(root: prima_hal::PageRoot) {
        boot::switch_ttbr0(root.address());
    }
}

static STATE: StaticCell<State> = StaticCell::new(new_state());

pub fn boot_start() -> ! {
    boot::install_vectors();
    boot::serial_init();
    frames::init();
    paging::init();
    boot::timer_init();
    report::emit(CASE_BOOT, 0);
    STATE.with_mut(|state| {
        let (id, _handle) = state.instantiate(ROLE_INIT).expect("init probe image");
        debug_assert_eq!(id, 1);
        state.tasks[1].state = TState::Running;
        state.current = 1;
    });
    let (root, frame) = STATE.with(|state| {
        (
            state.tasks[1].l1_phys,
            &state.tasks[1].frame as *const TrapFrame,
        )
    });
    prima_hal::activate::<LocalRoot>(root);
    boot::enter_frame(frame)
}

pub fn handle_trap(frame: &mut TrapFrame, kind: u64) {
    STATE.with_mut(|state| state.on_trap(frame, kind));
}

impl State {
    fn mint_cap(&mut self, owner: u32, obj: Obj, rights: u64, parent: u32) -> Result<u64, i64> {
        if self.next_cap_id as usize > MAX_CAPS {
            return Err(ENOSPC);
        }
        let id = self.next_cap_id;
        self.next_cap_id += 1;
        self.caps[(id - 1) as usize] = Cap {
            used: true,
            active: true,
            owner,
            obj,
            rights,
            parent,
        };
        Ok(u64::from(id))
    }

    fn resolve_cap(&self, handle: u64) -> Result<Cap, i64> {
        if handle == 0 {
            return Err(EINVAL);
        }
        if handle > MAX_CAPS as u64 {
            return Err(ENOENT);
        }
        let cap = self.caps[(handle - 1) as usize];
        if !cap.used {
            return Err(ENOENT);
        }
        if cap.owner != self.current {
            return Err(EACCES);
        }
        if !cap.active {
            return Err(ENOENT);
        }
        Ok(cap)
    }

    fn object_alive(&self, obj: &Obj) -> bool {
        match *obj {
            Obj::Task(id) => {
                (id as usize) < MAX_TASKS
                    && !matches!(self.tasks[id as usize].state, TState::Unused | TState::Dead)
            }
            Obj::Segment(id) => {
                let id = id as usize;
                (1..=MAX_SEGS).contains(&id) && self.segs[id].alive
            }
        }
    }

    fn authorize(&self, handle: u64, required: u64) -> Result<Cap, i64> {
        let cap = self.resolve_cap(handle)?;
        if !prima_kernel_core::rights::contains_all(cap.rights, required) {
            return Err(EACCES);
        }
        if !self.object_alive(&cap.obj) {
            return Err(EACCES);
        }
        Ok(cap)
    }

    fn pick_next_after(&self, after: u32) -> Option<u32> {
        let count = MAX_TASKS - 1;
        let order = (1..MAX_TASKS).map(|step| (((after as usize - 1 + step) % count) + 1) as u32);
        prima_kernel_core::sched::first_ready(
            order,
            |_| true,
            |id| self.tasks[id as usize].state == TState::Ready,
        )
    }

    fn free_task_storage(&mut self, mut task: Task) {
        for &frame in task.frames.iter().take(task.frame_count) {
            frames::free(frame);
        }
        task.frame_count = 0;
        for &table in task.tables.iter().take(task.table_count) {
            frames::free(table);
        }
        task.table_count = 0;
        if task.l1_phys != 0 {
            frames::free(task.l1_phys);
            task.l1_phys = 0;
        }
        for &seg in task.map_seg.iter().take(task.map_count) {
            let seg = seg as usize;
            if (1..=MAX_SEGS).contains(&seg) && self.segs[seg].mapped_refs > 0 {
                self.segs[seg].mapped_refs -= 1;
            }
        }
    }

    fn release_task(&mut self, id: u32) {
        for cap in &mut self.caps {
            if cap.used && cap.owner == id {
                cap.active = false;
            }
        }
        let mut task = self.tasks[id as usize];
        if task.role == ROLE_SPIN && self.timer_users > 0 {
            self.timer_users -= 1;
            if self.timer_users == 0 {
                self.quantum = None;
                self.rearm();
            }
        }
        self.free_task_storage(task);
        task.mailbox = 0;
        task.has_mailbox = false;
        task.state = TState::Dead;
        self.tasks[id as usize] = task;
    }

    fn terminate_task(&mut self, id: u32) {
        if id == self.current && self.current != 0 {
            prima_hal::activate::<LocalRoot>(paging::boot_l1_phys());
        }
        self.release_task(id);
    }

    fn finish(&mut self) -> ! {
        let balanced = frames::balanced();
        let fail = if balanced { 0 } else { 1 };
        report::emit(CASE_FRAMES_BALANCED, i64::from(fail));
        report::done(fail);
        boot::semihosting_exit(u64::from(fail))
    }

    fn instantiate(&mut self, role: u64) -> Result<(u32, u64), i64> {
        if self.next_task_id as usize >= MAX_TASKS {
            return Err(ENOSPC);
        }
        let image = elf::parse_probe().ok_or(EINVAL)?;
        let root = paging::new_task_root().map_err(|_| ENOSPC)?;
        let mut task = Task::EMPTY;
        task.l1_phys = root;
        task.role = role;

        for &segment in image.segments.iter().take(image.segment_count) {
            let vaddr = segment.vaddr;
            let start = vaddr & !(paging::PAGE - 1);
            let end = (vaddr + segment.memsz + paging::PAGE - 1) & !(paging::PAGE - 1);
            let writable = segment.flags & 2 != 0;
            let executable = segment.flags & 1 != 0;
            let mut access = ACCESS_R;
            if writable {
                access |= ACCESS_W;
            }
            if executable {
                access |= ACCESS_X;
            }
            let mut va = start;
            while va < end {
                let existing = paging::leaf_phys(task.l1_phys, va);
                let phys = match existing {
                    Some(phys) => phys,
                    None => {
                        if task.frame_count >= frames::MAX_TASK_FRAMES {
                            self.free_task_storage(task);
                            return Err(ENOSPC);
                        }
                        let phys = match frames::alloc() {
                            Some(phys) => phys,
                            None => {
                                self.free_task_storage(task);
                                return Err(ENOSPC);
                            }
                        };
                        task.frames[task.frame_count] = phys;
                        task.frame_count += 1;
                        phys
                    }
                };
                if segment.filesz > 0 {
                    let copy_start = core::cmp::max(va, vaddr);
                    let copy_end =
                        core::cmp::min(va + paging::PAGE, vaddr.saturating_add(segment.filesz));
                    if copy_start < copy_end {
                        let src = (segment.offset + (copy_start - vaddr)) as usize;
                        let len = (copy_end - copy_start) as usize;
                        let blob = elf::probe_blob();
                        if src + len <= blob.len() {
                            let dst = phys + (copy_start - va);
                            mm::copy_bytes(dst, &blob[src..src + len]);
                        }
                    }
                }
                if existing.is_none() {
                    let mut tables = task.tables;
                    let mut table_count = task.table_count;
                    match paging::map_page(
                        task.l1_phys,
                        va,
                        phys,
                        access,
                        &mut tables,
                        &mut table_count,
                    ) {
                        Ok(()) => {
                            task.tables = tables;
                            task.table_count = table_count;
                        }
                        Err(_) => {
                            self.free_task_storage(task);
                            return Err(ENOSPC);
                        }
                    }
                }
                va += paging::PAGE;
            }
        }

        for page in 0..USER_STACK_PAGES {
            let frame = match frames::alloc() {
                Some(frame) => frame,
                None => {
                    self.free_task_storage(task);
                    return Err(ENOSPC);
                }
            };
            if task.frame_count >= frames::MAX_TASK_FRAMES {
                frames::free(frame);
                self.free_task_storage(task);
                return Err(ENOSPC);
            }
            task.frames[task.frame_count] = frame;
            task.frame_count += 1;
            let va = USER_STACK_BASE + page * paging::PAGE;
            let mut tables = task.tables;
            let mut table_count = task.table_count;
            match paging::map_page(
                task.l1_phys,
                va,
                frame,
                ACCESS_R | ACCESS_W,
                &mut tables,
                &mut table_count,
            ) {
                Ok(()) => {
                    task.tables = tables;
                    task.table_count = table_count;
                }
                Err(_) => {
                    self.free_task_storage(task);
                    return Err(ENOSPC);
                }
            }
        }

        let id = self.next_task_id;
        let self_cap = match self.mint_cap(id, Obj::Task(id), TASK_RIGHTS, 0) {
            Ok(handle) => handle,
            Err(error) => {
                self.free_task_storage(task);
                return Err(error);
            }
        };
        self.next_task_id += 1;
        task.self_cap = self_cap;
        task.frame.x[0] = role;
        task.frame.x[1] = self_cap;
        task.frame.sp_el0 = USER_STACK_TOP;
        task.frame.elr = image.entry;
        task.frame.spsr = 0;
        task.state = TState::Ready;
        self.tasks[id as usize] = task;
        Ok((id, self_cap))
    }

    fn spawn(&mut self, role: u64) -> Result<u64, i64> {
        let (child, _self_cap) = self.instantiate(role)?;
        if role == ROLE_SPIN {
            self.timer_users += 1;
            self.rearm();
        }
        match self.mint_cap(self.current, Obj::Task(child), TASK_RIGHTS, 0) {
            Ok(handle) => Ok(handle),
            Err(error) => {
                self.release_task(child);
                Err(error)
            }
        }
    }

    // ---- 能力 ----

    fn cap_derive(&mut self, handle: u64, requested: u64) -> Result<u64, i64> {
        let parent = self.resolve_cap(handle)?;
        if !self.object_alive(&parent.obj) {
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
        if parent.rights & RIGHT_DERIVE == 0 {
            return Err(EACCES);
        }
        if !prima_kernel_core::rights::contains_all(parent.rights, requested) {
            return Err(EACCES);
        }
        self.mint_cap(parent.owner, parent.obj, requested, handle as u32)
    }

    fn cap_drop(&mut self, handle: u64) -> Result<(), i64> {
        let cap = self.resolve_cap(handle)?;
        let target = handle as u32;
        for index in 0..MAX_CAPS {
            let candidate = self.caps[index];
            if !candidate.used || !candidate.active {
                continue;
            }
            let candidate_id = (index + 1) as u32;
            let mut ancestor = candidate.parent;
            let mut revoked = candidate_id == target;
            while ancestor != 0 {
                if ancestor == target {
                    revoked = true;
                    break;
                }
                let parent_index = ancestor as usize - 1;
                if parent_index >= MAX_CAPS {
                    break;
                }
                ancestor = self.caps[parent_index].parent;
            }
            if revoked && candidate.active {
                self.caps[index].active = false;
            }
        }
        let _ = cap;
        Ok(())
    }

    // ---- Segment ----

    fn memseg_create(&mut self, pages: u64, access: u64) -> Result<u64, i64> {
        if pages == 0 {
            return Err(EINVAL);
        }
        if pages as usize > MAX_SEG_PAGES {
            return Err(ENOENT);
        }
        if access == 0 || access & !ACCESS_ALL != 0 {
            return Err(EINVAL);
        }
        if self.next_seg_id as usize > MAX_SEGS {
            return Err(ENOENT);
        }
        let mut frames_buf = [0u64; MAX_SEG_PAGES];
        let mut allocated = 0usize;
        for index in 0..pages as usize {
            match frames::alloc() {
                Some(frame) => {
                    frames_buf[index] = frame;
                    allocated += 1;
                }
                None => {
                    for frame in &frames_buf[..allocated] {
                        frames::free(*frame);
                    }
                    return Err(ENOSPC);
                }
            }
        }
        let id = self.next_seg_id;
        self.next_seg_id += 1;
        self.segs[id as usize] = Segment {
            alive: true,
            pages: pages as u32,
            access,
            mapped_refs: 0,
            frames: frames_buf,
        };
        let rights = RIGHT_DERIVE | RIGHT_SEG_DESTROY | access;
        match self.mint_cap(self.current, Obj::Segment(id), rights, 0) {
            Ok(handle) => Ok(handle),
            Err(error) => {
                let mut seg = self.segs[id as usize];
                for &frame in seg.frames.iter().take(seg.pages as usize) {
                    frames::free(frame);
                }
                seg.alive = false;
                self.segs[id as usize] = seg;
                Err(error)
            }
        }
    }

    fn memseg_map(
        &mut self,
        seg_handle: u64,
        task_handle: u64,
        seg_offset: u64,
        target_base: u64,
        page_count: u64,
        access: u64,
    ) -> Result<(), i64> {
        if page_count == 0 {
            return Err(EINVAL);
        }
        if access == 0 || access & !ACCESS_ALL != 0 {
            return Err(EINVAL);
        }
        let seg_cap = self.authorize(seg_handle, RIGHT_DERIVE)?;
        let seg_id = match seg_cap.obj {
            Obj::Segment(id) => id,
            Obj::Task(_) => return Err(ENOENT),
        };
        let seg = self.segs[seg_id as usize];
        if !prima_kernel_core::rights::contains_all(seg.access, access) {
            return Err(EACCES);
        }
        let required = (if access & ACCESS_R != 0 {
            RIGHT_SEG_MAP_R
        } else {
            0
        }) | (if access & ACCESS_W != 0 {
            RIGHT_SEG_MAP_W
        } else {
            0
        }) | (if access & ACCESS_X != 0 {
            RIGHT_SEG_MAP_X
        } else {
            0
        });
        if !prima_kernel_core::rights::contains_all(seg_cap.rights, required) {
            return Err(EACCES);
        }
        if seg_offset
            .checked_add(page_count)
            .is_none_or(|end| end > u64::from(seg.pages))
        {
            return Err(EFAULT);
        }
        if !target_base.is_multiple_of(paging::PAGE) {
            return Err(EFAULT);
        }
        let span = page_count.checked_mul(paging::PAGE).ok_or(EFAULT)?;
        if target_base < USER_BASE
            || target_base
                .checked_add(span)
                .is_none_or(|end| end > USER_END)
        {
            return Err(EFAULT);
        }
        let task_cap = self.authorize(task_handle, RIGHT_TASK_MANAGE_VSPACE)?;
        let task_id = match task_cap.obj {
            Obj::Task(id) => id,
            Obj::Segment(_) => return Err(EACCES),
        };
        let l1 = self.tasks[task_id as usize].l1_phys;
        for page in 0..page_count {
            if paging::is_mapped(l1, target_base + page * paging::PAGE) {
                return Err(EACCES);
            }
        }
        let mut task = self.tasks[task_id as usize];
        if task.map_count + page_count as usize > MAX_MAPPED_PAGES {
            return Err(ENOSPC);
        }
        let mut tables = task.tables;
        let mut table_count = task.table_count;
        let mut mapped = 0u64;
        for page in 0..page_count {
            let va = target_base + page * paging::PAGE;
            let phys = seg.frames[seg_offset as usize + page as usize];
            match paging::map_page(l1, va, phys, access, &mut tables, &mut table_count) {
                Ok(()) => mapped += 1,
                Err(paging::MapError::Overlap) => {
                    for undo in 0..mapped {
                        paging::unmap_page(l1, target_base + undo * paging::PAGE);
                    }
                    task.tables = tables;
                    task.table_count = table_count;
                    self.tasks[task_id as usize] = task;
                    return Err(EACCES);
                }
                Err(_) => {
                    for undo in 0..mapped {
                        paging::unmap_page(l1, target_base + undo * paging::PAGE);
                    }
                    task.tables = tables;
                    task.table_count = table_count;
                    self.tasks[task_id as usize] = task;
                    return Err(ENOSPC);
                }
            }
        }
        for page in 0..page_count {
            task.map_va[task.map_count] = target_base + page * paging::PAGE;
            task.map_seg[task.map_count] = seg_id;
            task.map_count += 1;
        }
        task.tables = tables;
        task.table_count = table_count;
        self.tasks[task_id as usize] = task;
        self.segs[seg_id as usize].mapped_refs += page_count;
        Ok(())
    }

    fn memseg_unmap(
        &mut self,
        task_handle: u64,
        target_base: u64,
        page_count: u64,
    ) -> Result<(), i64> {
        if page_count == 0 {
            return Err(EINVAL);
        }
        if !target_base.is_multiple_of(paging::PAGE) {
            return Err(EFAULT);
        }
        let span = page_count.checked_mul(paging::PAGE).ok_or(EFAULT)?;
        if target_base < USER_BASE
            || target_base
                .checked_add(span)
                .is_none_or(|end| end > USER_END)
        {
            return Err(EFAULT);
        }
        let task_cap = self.authorize(task_handle, RIGHT_TASK_MANAGE_VSPACE)?;
        let task_id = match task_cap.obj {
            Obj::Task(id) => id,
            Obj::Segment(_) => return Err(EACCES),
        };
        let l1 = self.tasks[task_id as usize].l1_phys;
        for page in 0..page_count {
            if !paging::is_mapped(l1, target_base + page * paging::PAGE) {
                return Err(ENOENT);
            }
        }
        let mut task = self.tasks[task_id as usize];
        for page in 0..page_count {
            let va = target_base + page * paging::PAGE;
            paging::unmap_page(l1, va);
            if let Some(position) = (0..task.map_count).find(|&k| task.map_va[k] == va) {
                let seg_id = task.map_seg[position] as usize;
                let last = task.map_count - 1;
                task.map_va[position] = task.map_va[last];
                task.map_seg[position] = task.map_seg[last];
                task.map_count -= 1;
                if (1..=MAX_SEGS).contains(&seg_id) && self.segs[seg_id].mapped_refs > 0 {
                    self.segs[seg_id].mapped_refs -= 1;
                }
            }
        }
        self.tasks[task_id as usize] = task;
        Ok(())
    }

    fn memseg_destroy(&mut self, seg_handle: u64) -> Result<(), i64> {
        let cap = self.authorize(seg_handle, RIGHT_SEG_DESTROY)?;
        let seg_id = match cap.obj {
            Obj::Segment(id) => id,
            Obj::Task(_) => return Err(EACCES),
        };
        let mut seg = self.segs[seg_id as usize];
        if !seg.alive {
            return Err(EACCES);
        }
        if seg.mapped_refs != 0 {
            return Err(EACCES);
        }
        for &frame in seg.frames.iter().take(seg.pages as usize) {
            frames::free(frame);
        }
        seg.alive = false;
        seg.frames = [0; MAX_SEG_PAGES];
        self.segs[seg_id as usize] = seg;
        Ok(())
    }

    // ---- 调度与陷阱 ----

    fn do_yield(&mut self, frame: &mut TrapFrame) {
        frame.x[0] = 0;
        let current = self.current;
        self.tasks[current as usize].frame = *frame;
        self.tasks[current as usize].state = TState::Ready;
        let next = self.pick_next_after(current).unwrap_or(current);
        if next == current {
            self.tasks[current as usize].state = TState::Running;
        } else {
            self.tasks[next as usize].state = TState::Running;
            self.current = next;
            *frame = self.tasks[next as usize].frame;
            prima_hal::activate::<LocalRoot>(self.tasks[next as usize].l1_phys);
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        self.tasks
            .iter()
            .filter_map(|task| match task.state {
                TState::Sleeping(end) => Some(end),
                _ => None,
            })
            .min()
    }

    fn rearm(&mut self) {
        if self.timer_users != 0 && self.quantum.is_none() {
            self.quantum = Some(boot::counter().saturating_add((boot::timer_hz() / 50).max(1000)));
        }
        match self.next_deadline().into_iter().chain(self.quantum).min() {
            Some(end) => boot::arm_absolute(end),
            None => boot::timer_disable(),
        }
    }

    fn expire(&mut self) {
        let now = boot::counter();
        for task in &mut self.tasks {
            if matches!(task.state,TState::Sleeping(end) if end<=now) {
                task.state = TState::Ready;
                task.frame.x[0] = 1;
            }
        }
        if self.quantum.is_some_and(|end| end <= now) {
            self.tick += 1;
            self.quantum = None;
        }
        self.rearm();
    }

    fn next_or_idle(&mut self, after: u32) -> Option<u32> {
        loop {
            if let Some(next) = self.pick_next_after(after) {
                return Some(next);
            }
            self.next_deadline()?;
            // EL1 masks IRQ. The timer wakes WFI without reentering STATE.
            self.rearm();
            boot::wfi();
            let id = boot::gic_ack();
            self.expire();
            if id < 1020 {
                boot::gic_eoi(id);
            }
        }
    }

    fn sleep_until(&mut self, frame: &mut TrapFrame, ns: u64) {
        let Some(epoch) = self.epoch else {
            frame.x[0] = encode_errno(EAGAIN);
            return;
        };
        let Some(end) = prima_hal::time::deadline_cycles(epoch, ns, boot::timer_hz()) else {
            frame.x[0] = encode_errno(EINVAL);
            return;
        };
        if boot::counter() >= end {
            frame.x[0] = 1;
            return;
        }
        let current = self.current;
        let task = &mut self.tasks[current as usize];
        task.frame = *frame;
        task.state = TState::Sleeping(end);
        self.expire();
        self.schedule_after_block_or_exit(frame, current);
    }

    fn schedule_after_block_or_exit(&mut self, frame: &mut TrapFrame, dead: u32) -> bool {
        self.current = 0;
        let next = self.next_or_idle(dead);
        match next {
            Some(next) => {
                self.current = next;
                self.tasks[next as usize].state = TState::Running;
                *frame = self.tasks[next as usize].frame;
                prima_hal::activate::<LocalRoot>(self.tasks[next as usize].l1_phys);
                true
            }
            None => {
                self.finish();
            }
        }
    }

    fn preempt(&mut self, frame: &mut TrapFrame) {
        let current = self.current;
        if current == 0 {
            return;
        }
        self.tasks[current as usize].frame = *frame;
        let Some(next) = self.pick_next_after(current) else {
            return;
        };
        self.tasks[current as usize].state = TState::Ready;
        self.tasks[next as usize].state = TState::Running;
        self.current = next;
        *frame = self.tasks[next as usize].frame;
        prima_hal::activate::<LocalRoot>(self.tasks[next as usize].l1_phys);
    }

    fn recv(&mut self, frame: &mut TrapFrame, nonblock: bool) {
        let current = self.current;
        let mut task = self.tasks[current as usize];
        if task.has_mailbox {
            let payload = task.mailbox;
            task.has_mailbox = false;
            task.mailbox = 0;
            self.tasks[current as usize] = task;
            frame.x[0] = payload;
            return;
        }
        if nonblock {
            frame.x[0] = encode_errno(EAGAIN);
            return;
        }
        frame.x[0] = 0;
        self.tasks[current as usize].frame = *frame;
        self.tasks[current as usize].state = TState::BlockedRecv;
        let Some(next) = self.next_or_idle(current) else {
            panic!("all tasks blocked in recv");
        };
        self.tasks[next as usize].state = TState::Running;
        self.current = next;
        *frame = self.tasks[next as usize].frame;
        prima_hal::activate::<LocalRoot>(self.tasks[next as usize].l1_phys);
    }

    fn send(&mut self, receiver_raw: u64, send_cap: u64, payload: u64) -> Result<u64, i64> {
        let receiver = u32::try_from(receiver_raw).map_err(|_| EINVAL)?;
        let cap = self.authorize(send_cap, RIGHT_TASK_SEND)?;
        let target = match cap.obj {
            Obj::Task(id) => id,
            Obj::Segment(_) => return Err(EACCES),
        };
        if target != receiver {
            return Err(EACCES);
        }
        if !self.object_alive(&Obj::Task(target)) {
            return Err(EACCES);
        }
        let mut task = self.tasks[target as usize];
        if task.state == TState::BlockedRecv {
            task.frame.x[0] = payload;
            task.has_mailbox = false;
            task.mailbox = 0;
            task.state = TState::Ready;
            self.tasks[target as usize] = task;
            return Ok(0);
        }
        if task.has_mailbox {
            return Err(EAGAIN);
        }
        task.has_mailbox = true;
        task.mailbox = payload;
        self.tasks[target as usize] = task;
        Ok(0)
    }

    fn task_info(&self, selector: u64, argument: u64) -> u64 {
        if selector != 4 {
            return encode_errno(EINVAL);
        }
        let cap = match self.resolve_cap(argument) {
            Ok(cap) => cap,
            Err(EINVAL) => return encode_errno(EINVAL),
            Err(_) => return encode_errno(EINVAL),
        };
        if cap.rights & RIGHT_TASK_SEND == 0 || !self.object_alive(&cap.obj) {
            return encode_errno(EACCES);
        }
        match cap.obj {
            Obj::Task(id) => u64::from(id),
            Obj::Segment(_) => encode_errno(EACCES),
        }
    }

    fn on_trap(&mut self, frame: &mut TrapFrame, kind: u64) {
        match kind {
            0 => panic!("EL1 synchronous trap"),
            1 => panic!("unexpected EL1 IRQ"),
            2 => {
                let esr = boot::read_esr_el1();
                let ec = esr >> 26;
                match ec {
                    0x15 => {
                        let number = frame.x[8];
                        let args = [
                            frame.x[0], frame.x[1], frame.x[2], frame.x[3], frame.x[4], frame.x[5],
                        ];
                        self.dispatch(frame, number, args);
                    }
                    0x20 | 0x24 => {
                        self.fault_count += 1;
                        report::emit(CASE_FAULT_ISOLATED, 0);
                        let dead = self.current;
                        self.terminate_task(dead);
                        let _ = self.schedule_after_block_or_exit(frame, dead);
                    }
                    _ => panic!("unexpected EL0 synchronous exception"),
                }
            }
            3 => {
                let intid = boot::gic_ack();
                if intid == boot::TIMER_INTID {
                    self.expire();
                }
                boot::gic_eoi(intid);
                if intid == boot::TIMER_INTID {
                    self.preempt(frame);
                }
            }
            _ => panic!("unexpected trap kind"),
        }
    }

    fn dispatch(&mut self, frame: &mut TrapFrame, number: u64, args: [u64; 6]) {
        let result: u64 = match number {
            0 => encode_errno(EINVAL),
            SYS_TIME_ENABLE => {
                self.epoch.get_or_insert_with(boot::counter);
                0
            }
            SYS_MONO_NOW_NS => self
                .epoch
                .and_then(|base| {
                    prima_hal::time::ns_from_cycles(base, boot::counter(), boot::timer_hz())
                })
                .filter(|ns| *ns <= i64::MAX as u64)
                .unwrap_or(encode_errno(EAGAIN)),
            SYS_WAIT_UNTIL_NS => {
                self.sleep_until(frame, args[0]);
                return;
            }
            SYS_ECHO => args[0] ^ ECHO_MASK,
            SYS_TASK_ID => u64::from(self.current),
            SYS_YIELD => {
                self.do_yield(frame);
                return;
            }
            SYS_CAP_DERIVE => match self.cap_derive(args[0], args[1]) {
                Ok(handle) => handle,
                Err(error) => encode_errno(error),
            },
            SYS_CAP_DROP => match self.cap_drop(args[0]) {
                Ok(()) => 0,
                Err(error) => encode_errno(error),
            },
            SYS_MEMSEG_CREATE => match self.memseg_create(args[0], args[1]) {
                Ok(handle) => handle,
                Err(error) => encode_errno(error),
            },
            SYS_MEMSEG_MAP => {
                match self.memseg_map(args[0], args[1], args[2], args[3], args[4], args[5]) {
                    Ok(()) => 0,
                    Err(error) => encode_errno(error),
                }
            }
            SYS_MEMSEG_UNMAP => match self.memseg_unmap(args[0], args[1], args[2]) {
                Ok(()) => 0,
                Err(error) => encode_errno(error),
            },
            SYS_MEMSEG_DESTROY => match self.memseg_destroy(args[0]) {
                Ok(()) => 0,
                Err(error) => encode_errno(error),
            },
            SYS_SEND => match self.send(args[0], args[1], args[2]) {
                Ok(value) => value,
                Err(error) => encode_errno(error),
            },
            SYS_RECV => {
                self.recv(frame, false);
                return;
            }
            SYS_RECV_NONBLOCK => {
                self.recv(frame, true);
                return;
            }
            SYS_TASK_CREATE => match self.spawn(args[0]) {
                Ok(handle) => handle,
                Err(error) => encode_errno(error),
            },
            SYS_TASK_DESTROY => {
                let outcome = (|| -> Result<(), i64> {
                    let cap = self.authorize(args[0], RIGHT_TASK_DESTROY)?;
                    let target = match cap.obj {
                        Obj::Task(id) => id,
                        Obj::Segment(_) => return Err(EACCES),
                    };
                    if target == self.current {
                        return Err(EACCES);
                    }
                    self.terminate_task(target);
                    Ok(())
                })();
                match outcome {
                    Ok(()) => 0,
                    Err(error) => encode_errno(error),
                }
            }
            SYS_TASK_INFO => self.task_info(args[0], args[1]),
            SYS_PROCESS_EXIT => {
                let dead = self.current;
                self.terminate_task(dead);
                let _ = self.schedule_after_block_or_exit(frame, dead);
                return;
            }
            SYS_A64_REPORT => {
                if case_name(args[0] as u32).is_some() {
                    report::emit(args[0] as u32, args[1] as i64);
                    0
                } else {
                    encode_errno(EINVAL)
                }
            }
            _ => encode_errno(ENOSYS),
        };
        frame.x[0] = result;
    }
}
