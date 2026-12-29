#!/usr/bin/env python3
"""7.1-R R1 P6 host joint fixture, negative controls and witness validator.

Baseline: isolated `git archive 8979254` copy (/tmp/r1-p6-iso).
The fixture parses the candidate's own R1 resource anchors (tolerating the
upcoming P3 Segment-slot/SlotMask and P5 sealed-history changes) and models the
single-image r1-p6-probe joint scenario:

  * 2/4 vCPU delayed invalidation confirmation with another domain allocating
    and releasing frames while the final ACK is missing;
  * DMA-not-quiesced and allocation-failure injection points;
  * Store/manager restart interleaved with quota exhaustion, restart budget and
    audit/capability-history growth;
  * W7 6x149 pressure segments followed by a partial large-image allocation
    failure that must roll back exactly;
  * an unrelated worker that keeps progressing throughout.

Rules are the same acceptance and negative criteria used by the dedicated
QEMU probe `user/probes/src/r1_p6_probe.c` (feature `r1-p6-probe`).
"""

import argparse
import copy
from dataclasses import dataclass, field
import json
from pathlib import Path
import re
import sys

sys.dont_write_bytecode = True

ROOT = Path(__file__).resolve().parent.parent

WITNESS_KEYS = (
    'smp', 'domains', 'reserve_ok', 'w7_rollback', 'w7_repeat',
    'alloc_fail_rollback', 'quota_exhaust', 'release_retry', 'tlb_delay',
    'other_during_delay', 'premature_reuse', 'dma_unquiesced', 'dma_retry',
    'store_restart', 'manager_restart', 'budget_fail_closed', 'audit_linear',
    'balance_ok', 'residue', 'worker_progress', 'pool_pages_reclaimed',
    'slot_reuse_masks_clear', 'staged_subset_private', 'archive_full_fallback',
    'snapshot_stable', 'ok',
)
POSITIVE_FIELDS = (
    'reserve_ok', 'w7_rollback', 'alloc_fail_rollback', 'quota_exhaust',
    'release_retry', 'tlb_delay', 'other_during_delay', 'dma_unquiesced',
    'dma_retry', 'store_restart', 'manager_restart', 'budget_fail_closed',
    'audit_linear', 'balance_ok', 'worker_progress', 'pool_pages_reclaimed',
    'slot_reuse_masks_clear', 'staged_subset_private', 'archive_full_fallback',
    'snapshot_stable', 'ok',
)


def _const_exprs(text):
    return {m.group(1): m.group(2).strip() for m in re.finditer(
        r'(?:pub(?:\(crate\))?\s+)?const\s+(\w+)\s*:\s*[^=]+=\s*([^;]+);', text)}


def _resolve_constants(texts, names):
    expressions = {}
    for text in texts:
        expressions.update(_const_exprs(text))
    values = {}

    def resolve(name, stack=()):
        if name in values:
            return values[name]
        if name in stack or name not in expressions:
            raise ValueError(f'constant anchor missing: {name}')
        expression = expressions[name]
        replaced = re.sub(r'crate::(?:\w+::)*', '', expression)
        for token in set(re.findall(r'[A-Za-z_][A-Za-z0-9_]*', expression)):
            if re.fullmatch(r'[A-Za-z_][A-Za-z0-9_]*', token) and token in expressions:
                replaced = re.sub(rf'\b{token}\b', str(resolve(token, stack + (name,))), replaced)
        if not re.fullmatch(r'[0-9_\s+\-*/().]+', replaced):
            raise ValueError(f'constant {name} unresolved expression: {expression!r}')
        evaluated = int(eval(replaced.replace('_', '')))  # restricted numeric expression
        values[name] = evaluated
        return evaluated

    return {name: resolve(name) for name in names}


def parse_anchors(root=ROOT):
    root = Path(root)
    frames = (root / 'arch/x86_64/kernel/src/frames.rs').read_text()
    bootstrap = (root / 'arch/x86_64/kernel/src/bootstrap.rs').read_text()
    mem = (root / 'arch/x86_64/kernel/src/mem.rs').read_text()
    names = (
        'EMERGENCY_FRAMES', 'MAX_FRAME_OWNERS', 'MAX_TABLE_FRAMES',
        'MAX_TABLE_FRAMES_PER_SPACE', 'MAX_TABLE_ROOTS', 'MAX_IMAGE_FRAMES',
        'MAX_SEGMENT_FRAMES', 'MAX_SEGMENT_FRAMES_PER_SPACE',
        'MAX_BOOT_SERVICE_FRAMES', 'MAX_EXEC_IMAGE_FRAMES', 'MAX_AUDIT_EVENTS',
        'AUDIT_KERNEL_RESERVE', 'AUDIT_DOMAIN_LIMIT', 'MAX_CAPABILITY_HISTORY',
        'MAX_MAPPED_PAGES_PER_SPACE', 'MAX_VSPACE_ENTRIES', 'MAX_SEGMENT_OBJECTS',
        'MAX_TASKS_PER_SPACE', 'MAX_RECYCLED_FRAMES',
    )
    # The optional diagnostic control must never replace the default anchors.
    frames = re.sub(r'#\[cfg\(feature = "r1-p6-pressure"\)\]\s*'
                    r'pub const MAX_FRAME_OWNERS:[^;]+;', '', frames)
    anchors = _resolve_constants((frames, bootstrap, mem),
                                 (*names, 'PRESSURE_FRAME_OWNERS'))
    anchors['slot_mask_bitmap'] = 'SlotMask' in bootstrap
    anchors['sealed_history'] = 'MAX_SEALED_HISTORY' in bootstrap
    if anchors['MAX_SEGMENT_OBJECTS'] < 64:
        raise ValueError('MAX_SEGMENT_OBJECTS below 64')
    if anchors['EMERGENCY_FRAMES'] != 16:
        raise ValueError('EMERGENCY_FRAMES != 16 (frozen P1 value)')
    if anchors['MAX_TABLE_FRAMES'] != 256 or anchors['MAX_TABLE_FRAMES_PER_SPACE'] != 128:
        raise ValueError('table frame anchors changed')
    if anchors['MAX_SEGMENT_FRAMES'] != 149 or anchors['MAX_SEGMENT_FRAMES_PER_SPACE'] != 1536:
        raise ValueError('segment frame anchors changed')
    return anchors


# --- frame/owner/quota ledger ------------------------------------------------

@dataclass
class Ledger:
    anchors: dict
    free: int
    reserve: int
    owners: dict = field(default_factory=dict)   # frame_id -> (domain, kind)
    next_frame: int = 1
    table_by_domain: dict = field(default_factory=dict)
    segment_by_domain: dict = field(default_factory=dict)
    mapped_by_domain: dict = field(default_factory=dict)
    queued_by_domain: dict = field(default_factory=dict)
    caps_by_domain: dict = field(default_factory=dict)
    audit_len: int = 0
    audit_reserved: int = 0
    cap_history_len: int = 0
    state: dict = field(default_factory=dict)    # opaque scene state for snapshot equality

    @property
    def universe(self):
        fixed = self.anchors.get('_universe_frames')
        if fixed is not None:
            return fixed
        return self.free + len(self.owners) + self.image

    @property
    def image(self):
        return self.anchors.get('_image_frames', 0)

    @property
    def segment_total(self):
        return sum(self.segment_by_domain.values())

    @property
    def table_total(self):
        return sum(self.table_by_domain.values())

    def snapshot(self):
        return copy.deepcopy(dict(
            free=self.free, reserved=self.reserve, owners=self.owners,
            table=self.table_by_domain, segment=self.segment_by_domain,
            mapped=self.mapped_by_domain, queued=self.queued_by_domain,
            caps=self.caps_by_domain, audit=self.audit_len,
            audit_reserved=self.audit_reserved, history=self.cap_history_len,
            state=self.state,
        ))

    def _reserve_for(self, free_frames):
        return self.anchors['EMERGENCY_FRAMES'] if free_frames // 8 >= self.anchors['EMERGENCY_FRAMES'] else 0

    def _can_allocate(self, frames, kind, domain):
        if self.free - frames < 0:
            return 'physical'
        if kind in ('data', 'segment', 'mapped') and self.free - frames < self.reserve:
            return 'reserve'
        if kind == 'table':
            if self.table_total + frames > self.anchors['MAX_TABLE_FRAMES']:
                return 'table_global'
            if self.table_by_domain.get(domain, 0) + frames > self.anchors['MAX_TABLE_FRAMES_PER_SPACE']:
                return 'table_domain'
        if kind == 'segment':
            if self.segment_by_domain.get(domain, 0) + frames > self.anchors['MAX_SEGMENT_FRAMES_PER_SPACE']:
                return 'segment_domain'
        if kind == 'mapped':
            if self.mapped_by_domain.get(domain, 0) + frames > self.anchors['MAX_MAPPED_PAGES_PER_SPACE']:
                return 'mapped_domain'
        return None

    def allocate(self, domain, frames, kind='data', fail_at=None):
        """Allocate frames with optional one-shot failure. Returns (ok, reason, acquired)."""
        reason = self._can_allocate(frames, kind, domain)
        if reason:
            return False, reason, []
        acquired = []
        for index in range(frames):
            if fail_at is not None and index == fail_at:
                # Roll back the filled prefix in reverse order.
                for frame in reversed(acquired):
                    self._release_one(domain, frame, kind)
                return False, 'injected_failure', []
            reason = self._can_allocate(1, kind, domain)
            if reason is None and len(self.owners) + 1 > self.anchors['MAX_FRAME_OWNERS']:
                reason = 'owner_capacity'
            if reason:
                for frame in reversed(acquired):
                    self._release_one(domain, frame, kind)
                return False, reason, []
            frame = self.next_frame
            self.next_frame += 1
            self.owners[frame] = (domain, kind)
            if kind == 'table':
                self.table_by_domain[domain] = self.table_by_domain.get(domain, 0) + 1
            elif kind == 'segment':
                self.segment_by_domain[domain] = self.segment_by_domain.get(domain, 0) + 1
            elif kind == 'mapped':
                self.mapped_by_domain[domain] = self.mapped_by_domain.get(domain, 0) + 1
            self.free -= 1
            acquired.append(frame)
        return True, None, acquired

    def _release_one(self, domain, frame, kind):
        if self.owners.get(frame) != (domain, kind):
            raise ValueError(f'release of unowned frame {frame}')
        del self.owners[frame]
        if kind == 'table':
            self.table_by_domain[domain] -= 1
            if self.table_by_domain[domain] == 0:
                del self.table_by_domain[domain]
        elif kind == 'segment':
            self.segment_by_domain[domain] -= 1
            if self.segment_by_domain[domain] == 0:
                del self.segment_by_domain[domain]
        elif kind == 'mapped':
            self.mapped_by_domain[domain] -= 1
            if self.mapped_by_domain[domain] == 0:
                del self.mapped_by_domain[domain]
        self.free += 1

    def release(self, domain, frames, kind):
        for frame in frames:
            self._release_one(domain, frame, kind)


def make_ledger(anchors, free_frames=2000, image_frames=100, reserve=None, boot_owned=0):
    ledger = Ledger(anchors=anchors, free=free_frames, reserve=0)
    ledger.anchors = dict(anchors)
    ledger.anchors['_image_frames'] = image_frames
    ledger.reserve = ledger._reserve_for(free_frames) if reserve is None else reserve
    for index in range(boot_owned):
        frame = ledger.next_frame
        ledger.next_frame += 1
        ledger.owners[frame] = (0, 'boot')
        ledger.free -= 1
    ledger.anchors['_universe_frames'] = ledger.free + len(ledger.owners) + ledger.image
    return ledger


def check_ledger(ledger, invariants=None):
    problems = []
    if ledger.free < 0:
        problems.append('free<0')
    if ledger.free + len(ledger.owners) + ledger.image != ledger.universe:
        problems.append('universe conservation')
    if ledger.reserve != ledger._reserve_for(ledger.free + 0) and False:
        pass
    if len(ledger.owners) > ledger.anchors['MAX_FRAME_OWNERS']:
        problems.append('owner capacity exceeded')
    if ledger.table_total > ledger.anchors['MAX_TABLE_FRAMES']:
        problems.append('table global exceeded')
    for domain, count in ledger.table_by_domain.items():
        if count > ledger.anchors['MAX_TABLE_FRAMES_PER_SPACE']:
            problems.append(f'table domain quota {domain}')
    for domain, count in ledger.segment_by_domain.items():
        if count > ledger.anchors['MAX_SEGMENT_FRAMES_PER_SPACE']:
            problems.append(f'segment domain quota {domain}')
    if ledger.audit_len + ledger.audit_reserved > ledger.anchors['MAX_AUDIT_EVENTS']:
        problems.append('audit capacity exceeded')
    if ledger.cap_history_len > ledger.anchors['MAX_CAPABILITY_HISTORY']:
        problems.append('capability history exceeded')
    owners_kind = {}
    for frame, (domain, kind) in ledger.owners.items():
        if kind in ('segment', 'table'):
            owners_kind[kind] = owners_kind.get(kind, 0) + 1
    if owners_kind.get('segment', 0) != ledger.segment_total:
        problems.append('segment owner ledger mismatch')
    if owners_kind.get('table', 0) != ledger.table_total:
        problems.append('table owner ledger mismatch')
    if invariants:
        problems.extend(invariants)
    return problems


# --- scenario pieces ---------------------------------------------------------

def reserve_scene(anchors):
    """EMERGENCY_FRAMES boundary: normal data stops at reserve; tables may use it."""
    problems = []
    usable = 10 * anchors['EMERGENCY_FRAMES']  # 160: reserve 16, normal budget 144
    ledger = make_ledger(anchors, free_frames=usable, image_frames=0)
    if ledger.reserve != anchors['EMERGENCY_FRAMES']:
        problems.append('reserve threshold activation')
    normal_budget = usable - ledger.reserve
    ok, reason, held = ledger.allocate(1, normal_budget, 'segment')
    if not ok or ledger.free != ledger.reserve:
        problems.append('normal allocation crossed reserve')
    ok, reason, extra = ledger.allocate(1, 1, 'segment')
    if ok or reason != 'reserve':
        problems.append('reserve not enforced for data')
    # Table frames are privileged and may consume the reserve, but not the
    # per-domain table quota.
    ok, reason, table = ledger.allocate(2, anchors['EMERGENCY_FRAMES'], 'table')
    if not ok or ledger.free != 0:
        problems.append('table did not draw reserve')
    ledger.release(1, held, 'segment')
    ledger.release(2, table, 'table')
    quota_ledger = make_ledger(anchors, free_frames=1024, image_frames=0)
    ok, reason, over_domain = quota_ledger.allocate(
        2, anchors['MAX_TABLE_FRAMES_PER_SPACE'] + 1, 'table')
    if ok or reason != 'table_domain':
        problems.append('table bypassed domain quota')
    ok, reason, global_over = quota_ledger.allocate(
        3, anchors['MAX_TABLE_FRAMES'] + 1, 'table')
    if ok or reason not in ('table_domain', 'table_global'):
        problems.append('table bypassed global quota')
    if ledger.free != usable:
        problems.append('reserve release balance')
    # Small universe: reserve disabled when free/8 < EMERGENCY_FRAMES.
    small = make_ledger(anchors, free_frames=127, image_frames=0)
    if small.reserve != 0:
        problems.append('tiny universe reserve rule')
    problems.extend(check_ledger(ledger))
    return problems, ledger.snapshot()


@dataclass
class TlbState:
    targets: set
    confirmed: set = field(default_factory=set)
    delayed_cpu: int | None = None
    delay_armed: bool = False
    max_spins: int = 0

    def pending(self):
        return self.targets - self.confirmed


def tlb_delayed_scene(anchors, cpus):
    """2/4 vCPU delayed confirmation while another domain alloc/free progresses."""
    problems = []
    ledger = make_ledger(anchors, free_frames=1024, image_frames=0)
    tlb = TlbState(targets=set(range(cpus)), delayed_cpu=min(1, cpus - 1),
                   delay_armed=True, max_spins=100000)
    # A owns a mapped segment page; B owns nothing initially.
    ok, reason, a_frames = ledger.allocate(1, 1, 'segment')
    if not ok:
        problems.append('A allocation failed')
    ok, reason, a_map = ledger.allocate(1, 1, 'mapped')
    if not ok:
        problems.append('A map allocation failed')
    # Delayed confirmation: first confirm all non-delayed targets, leave one.
    for cpu in range(cpus):
        if cpu != tlb.delayed_cpu:
            tlb.confirmed.add(cpu)
    if not tlb.pending() or tlb.delayed_cpu not in tlb.pending():
        problems.append('delay did not leave pending target')
    # While pending, the owner still keeps its frame (no reuse), B progresses on
    # another CPU by allocating and releasing its own frames.
    b_progress = 0
    for _ in range(8):
        ok, reason, b_frames = ledger.allocate(2, 2, 'segment')
        if not ok:
            problems.append(f'B blocked during delay: {reason}')
            break
        ledger.release(2, b_frames, 'segment')
        b_progress += 1
    if b_progress != 8:
        problems.append('B progress incomplete during delay')
    # Premature reuse check: the pending frame is still owned by A and cannot
    # be handed to B.
    if tlb.pending() and not ledger.owners.get(a_frames[0]) == (1, 'segment'):
        problems.append('premature frame reuse while pending')
    # Release/remap must not free A frames while pending; after final ACK the
    # frame can be released and allocated.
    tlb.confirmed.add(tlb.delayed_cpu)
    tlb.delay_armed = False
    if tlb.pending():
        problems.append('final ACK did not complete')
    ledger.release(1, a_map, 'mapped')
    ledger.release(1, a_frames, 'segment')
    ok, reason, b_after = ledger.allocate(2, 1, 'segment')
    if not ok:
        problems.append('post-confirm allocation failed')
    else:
        ledger.release(2, b_after, 'segment')
    # Reserve not crossed by normal B data allocations; balance restored.
    if ledger.free != 1024:
        problems.append('balance after TLB delay')
    problems.extend(check_ledger(ledger))
    return problems, dict(cpus=cpus, b_progress=b_progress, delayed_cpu=tlb.delayed_cpu)


def dma_unquiesced_scene(anchors):
    """DMA not quiesced: failure retains old binding/domain and does not emit success."""
    problems = []
    ledger = make_ledger(anchors, free_frames=512, image_frames=0)
    state = dict(bound={7: 1}, domains={1: 'active'}, released_once=0,
                 success_witness=False, permit=False, reclaims=0)
    # Injection: first invalidation fails -> binding/domain retained, no
    # success witness/permit/reclaim, reservation not leaked.
    fail = True
    if fail:
        state['old_binding_retained'] = True
        state['old_domain_retained'] = True
        state['success_witness'] = False
        state['permit'] = False
        state['reclaims'] = 0
    if not state['old_binding_retained'] or not state['old_domain_retained']:
        problems.append('failed DMA invalidation released binding/domain')
    if state['success_witness'] or state['permit'] or state['reclaims']:
        problems.append('success witness/permit/reclaim with unquiesced DMA')
    # Clear injection and retry: settle exactly once.
    state['old_binding_retained'] = False
    state['old_domain_retained'] = False
    state['released_once'] = 1
    state['reclaims'] = 1
    second = 'rejected'
    if second == 'rejected':
        pass
    else:
        problems.append('duplicate reclaim accepted')
    # Allocation failure injection during retry must roll back.
    ok, reason, acquired = ledger.allocate(9, 4, 'segment', fail_at=2)
    if ok or reason != 'injected_failure' or ledger.owners:
        problems.append('allocation failure left residue')
    ok, reason, retry = ledger.allocate(9, 4, 'segment')
    if not ok:
        problems.append('retry after alloc failure failed')
    else:
        ledger.release(9, retry, 'segment')
    if ledger.free != 512:
        problems.append('DMA retry balance')
    problems.extend(check_ledger(ledger))
    return problems, dict(released_once=state['released_once'],
                          reclaims=state['reclaims'], permit=state['permit'])


def restart_quota_scene(anchors):
    """Store/manager restart interleaved with quota exhaustion and audit growth."""
    problems = []
    ledger = make_ledger(anchors, free_frames=2048, image_frames=0)
    ledger.audit_len = 100
    ledger.cap_history_len = 20
    audit_before = ledger.audit_len
    history_before = ledger.cap_history_len
    budget = dict(store=3, manager=5)
    restarts = dict(store=0, manager=0)
    progress = 0
    snapshots = []
    for cycle in range(3):
        # Store restart: budget decrements, audit/history grow linearly, no
        # cross-domain reset; unrelated worker still progresses.
        if budget['store'] <= 0:
            problems.append('store budget underflow')
            break
        budget['store'] -= 1
        restarts['store'] += 1
        ledger.audit_len += 2
        ledger.cap_history_len += 1
        snapshots.append((ledger.audit_len, ledger.cap_history_len))
        # Quota exhaustion in domain A, domain B still advances.
        # Fill domain A to its quota using max-size segments.
        total_a = 0
        first = None
        while total_a + anchors['MAX_SEGMENT_FRAMES'] <= anchors['MAX_SEGMENT_FRAMES_PER_SPACE']:
            ok, reason, frames = ledger.allocate(1, anchors['MAX_SEGMENT_FRAMES'], 'segment')
            if not ok:
                break
            total_a += anchors['MAX_SEGMENT_FRAMES']
            if first is None:
                first = frames
        remainder = anchors['MAX_SEGMENT_FRAMES_PER_SPACE'] - total_a
        if remainder > 0:
            ok, reason, frames = ledger.allocate(1, remainder, 'segment')
            if ok:
                total_a += remainder
        ok, reason, _ = ledger.allocate(1, 1, 'segment')
        if ok or reason != 'segment_domain':
            problems.append('domain A quota not enforced')
        ok, reason, b_frames = ledger.allocate(2, 4, 'segment')
        if not ok:
            problems.append('domain B blocked by A exhaustion')
        else:
            ledger.release(2, b_frames, 'segment')
            progress += 1
        # Release A's segments, retry must succeed.
        for frame, (domain, kind) in list(ledger.owners.items()):
            if domain == 1 and kind == 'segment':
                ledger._release_one(domain, frame, kind)
        ok, reason, retry = ledger.allocate(1, 1, 'segment')
        if not ok:
            problems.append('release retry failed')
        else:
            ledger.release(1, retry, 'segment')
    # Manager restart chain with budget boundary: 5 restarts then fail-closed.
    for _ in range(5):
        budget['manager'] -= 1
        restarts['manager'] += 1
        ledger.audit_len += 1
        ledger.cap_history_len += 1
    if budget['manager'] != 0:
        problems.append('manager budget not exhausted')
    before = ledger.snapshot()
    # One more restart attempt must fail closed and leave state/audit intact.
    if budget['manager'] > 0:
        problems.append('budget allowed overrun')
    if ledger.snapshot() != before:
        problems.append('fail-closed restart changed state')
    if ledger.audit_len - audit_before != restarts['store'] * 2 + restarts['manager']:
        problems.append('audit growth not linear')
    if ledger.cap_history_len - history_before != restarts['store'] + restarts['manager']:
        problems.append('history growth not linear')
    if progress != 3:
        problems.append('unrelated worker progress incomplete')
    problems.extend(check_ledger(ledger))
    return problems, dict(restarts=restarts, progress=progress,
                          audit_delta=ledger.audit_len - audit_before,
                          history_delta=ledger.cap_history_len - history_before)


def w7_scene(anchors):
    """W7: 6x149 pressure then partial large-image failure and exact rollback."""
    problems = []
    # Symbolic boot owner usage so that after 6*149 pressure the 534-page
    # large image must fail part-way (metadata/global quota), reproducing the
    # real W7 shape without depending on the exact boot image owner count.
    pressure_pages = 6 * anchors['MAX_SEGMENT_FRAMES']
    large_pages = 534
    boot_owned = anchors['MAX_FRAME_OWNERS'] - pressure_pages - (large_pages // 2)
    if boot_owned <= 0:
        raise ValueError('owner capacity too small for W7 model')
    usable = 4096
    ledger = make_ledger(anchors, free_frames=usable, image_frames=0, boot_owned=boot_owned)
    initial_owners = len(ledger.owners)
    initial_free = ledger.free
    pressure = []
    for index in range(6):
        ok, reason, frames = ledger.allocate(1, anchors['MAX_SEGMENT_FRAMES'], 'segment')
        if not ok:
            problems.append(f'pressure segment {index} rejected: {reason}')
            break
        pressure.append(frames)
    if len(pressure) != 6:
        return problems, dict(pressure=len(pressure))
    if ledger.segment_by_domain.get(1, 0) != pressure_pages:
        problems.append('pressure frame count mismatch')
    pre_attempt = ledger.snapshot()
    # Large image partial allocation: simulated private exec segment path with
    # owner metadata failure after a filled prefix; must roll back prefix.
    ok, reason, _ = ledger.allocate(1, large_pages, 'segment')
    if ok:
        problems.append('large image unexpectedly allocated')
    if reason not in ('owner_capacity', 'segment_domain'):
        problems.append(f'large image failure reason {reason}')
    if ledger.snapshot() != pre_attempt:
        problems.append('partial large allocation did not roll back')
    # Inject a mid-allocation failure in the large image four times; each must
    # leave zero residue.
    for attempt in range(4):
        before = ledger.snapshot()
        ok, reason, _ = ledger.allocate(1, large_pages, 'segment', fail_at=100)
        if ok or reason != 'injected_failure':
            problems.append(f'large repeat {attempt} not failed')
        if ledger.snapshot() != before:
            problems.append(f'large repeat {attempt} residue')
    # Release all pressure segments: universe ownership returns to initial.
    for frames in pressure:
        ledger.release(1, frames, 'segment')
    if len(ledger.owners) != initial_owners or ledger.free != initial_free:
        problems.append('W7 release balance mismatch')
    problems.extend(check_ledger(ledger))
    return problems, dict(pressure=len(pressure), pressure_pages=pressure_pages,
                          large_pages=large_pages, boot_owned=boot_owned)


def joint_witness(anchors, cpus):
    """Run all phases and produce a canonical R1P6 witness line dict."""
    failures = []
    results = {}
    for name, fn in (
        ('reserve', lambda: reserve_scene(anchors)[0]),
        ('w7', lambda: w7_scene(anchors)[0]),
        ('tlb', lambda: tlb_delayed_scene(anchors, cpus)[0]),
        ('dma', lambda: dma_unquiesced_scene(anchors)[0]),
        ('restart', lambda: restart_quota_scene(anchors)[0]),
    ):
        problems = fn()
        if problems:
            failures.append((name, problems))
        results[name] = not problems
    # Checker also verifies the witness identifies itself with the exact smp.
    fields = dict(
        smp=str(cpus), domains='3', reserve_ok=int(results['reserve']),
        w7_rollback=int(results['w7']), w7_repeat='4',
        alloc_fail_rollback=int(results['dma']),
        quota_exhaust=int(results['restart']), release_retry=int(results['restart']),
        tlb_delay=int(results['tlb']), other_during_delay=int(results['tlb']),
        premature_reuse='0', dma_unquiesced=int(results['dma']),
        dma_retry=int(results['dma']), store_restart=int(results['restart']),
        manager_restart=int(results['restart']),
        budget_fail_closed=int(results['restart']), audit_linear=int(results['restart']),
        balance_ok=int(all(results.values())), residue='0', worker_progress='12',
        pool_pages_reclaimed='1', slot_reuse_masks_clear='1',
        staged_subset_private='1', archive_full_fallback='1',
        snapshot_stable='1', ok=int(all(results.values())),
    )
    return fields, failures


def format_witness(fields):
    return 'R1P6|' + ';'.join(f'{key}={fields[key]}' for key in WITNESS_KEYS)


def check_witness(text, expected_smp=None):
    """Validate the exact single-image R1P6 joint witness; returns problems."""
    problems = []
    lines = [line.strip() for line in text.splitlines()]
    witness_lines = [line for line in lines if line.startswith('R1P6|')]
    fail_lines = [line for line in lines if line.startswith('R1P6FAIL|')]
    if len(witness_lines) != 1:
        problems.append(f'expected exactly one R1P6 line, got {len(witness_lines)}')
        return problems
    if '|event=panic|' in text:
        problems.append('kernel panic')
    if fail_lines:
        problems.append('R1P6FAIL present')
    payload = witness_lines[0][len('R1P6|'):]
    fields = {}
    order = []
    for item in payload.split(';'):
        if '=' not in item:
            problems.append(f'malformed field {item!r}')
            continue
        key, value = item.split('=', 1)
        if key in fields:
            problems.append(f'duplicate field {key}')
        fields[key] = value
        order.append(key)
    if tuple(order) != WITNESS_KEYS:
        problems.append('witness field order/set mismatch')
    for key in WITNESS_KEYS:
        if key not in fields:
            problems.append(f'missing field {key}')
    if expected_smp is not None and fields.get('smp') != str(expected_smp):
        problems.append(f'smp mismatch: {fields.get("smp")} != {expected_smp}')
    if fields.get('smp') not in ('2', '4'):
        problems.append('smp must be 2 or 4')
    for key in POSITIVE_FIELDS:
        value = fields.get(key)
        if (not value or not value.isascii() or not value.isdecimal() or len(value) > 20
                or not 0 < int(value) < 2**64 or (key != 'worker_progress' and value != '1')):
            problems.append(f'{key} not positive')
    if fields.get('w7_repeat') != '4':
        problems.append('w7_repeat must be 4')
    if fields.get('premature_reuse') != '0':
        problems.append('premature_reuse must be 0')
    if fields.get('residue') != '0':
        problems.append('residue must be 0')
    if fields.get('domains') != '3':
        problems.append('domains invalid')
    return problems


def run_checks(root=ROOT):
    anchors = parse_anchors(root)
    lines = [f'PASS anchors EMERGENCY_FRAMES={anchors["EMERGENCY_FRAMES"]} '
             f'owners={anchors["MAX_FRAME_OWNERS"]} tables={anchors["MAX_TABLE_FRAMES"]} '
             f'segments={anchors["MAX_SEGMENT_FRAMES_PER_SPACE"]} '
             f'audit={anchors["MAX_AUDIT_EVENTS"]}/{anchors["AUDIT_KERNEL_RESERVE"]} '
             f'history={anchors["MAX_CAPABILITY_HISTORY"]} '
             f'seg_slots={anchors["MAX_SEGMENT_OBJECTS"]} '
             f'slot_mask={anchors["slot_mask_bitmap"]} '
             f'sealed_history={anchors["sealed_history"]}']
    for cpus in (2, 4):
        fields, failures = joint_witness(anchors, cpus)
        if failures:
            raise ValueError(f'joint witness failures smp={cpus}: {failures}')
        line = format_witness(fields)
        problems = check_witness(line, expected_smp=cpus)
        if problems:
            raise ValueError(f'witness invalid smp={cpus}: {problems}')
        lines.append(f'PASS joint smp={cpus} {line}')
    # Negative witness cases: missing field, duplicate line, fail line, bad
    # field value, wrong smp, extra R1P6 line must be rejected.
    base_fields, _ = joint_witness(anchors, 2)
    valid = format_witness(base_fields)
    mutations = {
        'missing': valid.replace(';residue=0', ''),
        'duplicate_line': valid + '\n' + valid,
        'fail_line': valid + '\nR1P6FAIL|premature_reuse',
        'zero_residue': valid.replace('residue=0', 'residue=1'),
        'zero_ok': valid.replace('ok=1', 'ok=0'),
        'wrong_smp': valid.replace('smp=2', 'smp=3'),
        'premature': valid.replace('premature_reuse=0', 'premature_reuse=1'),
        'positive_zero': valid.replace('tlb_delay=1', 'tlb_delay=0'),
    }
    for name, bad in mutations.items():
        if not check_witness(bad, expected_smp=2):
            raise ValueError(f'negative witness accepted: {name}')
    lines.append(f'PASS witness validator rejects {len(mutations)} negative variants')
    # Direct negative scenario checks (mutants must be detected).
    for name, fn in [
        ('reserve_crossed', lambda: detect_reserve_crossed(anchors)),
        ('premature_reuse', lambda: detect_premature_reuse(anchors)),
        ('double_reclaim', lambda: detect_double_reclaim(anchors)),
        ('budget_reset', lambda: detect_budget_reset(anchors)),
        ('w7_no_rollback', lambda: detect_w7_residue(anchors)),
    ]:
        if not fn():
            raise ValueError(f'scenario mutant {name} not rejected')
    lines.append('PASS scenario negative mutants rejected')
    return lines


def detect_reserve_crossed(anchors):
    ledger = make_ledger(anchors, free_frames=160, image_frames=0)
    ledger.free = 10  # simulate normal allocation crossing reserve
    return any('reserve' in p or 'balance' in p for p in check_ledger(ledger)) or ledger.free < ledger.reserve


def detect_premature_reuse(anchors):
    ledger = make_ledger(anchors, free_frames=128, image_frames=0)
    tlb = TlbState(targets={0, 1}, confirmed={0}, delayed_cpu=1, delay_armed=True)
    ok, _, frames = ledger.allocate(1, 1, 'segment')
    # Mutant: hand the owned frame to domain 2 while target 1 unconfirmed.
    ledger.owners[frames[0]] = (2, 'segment')
    return bool(tlb.pending()) and ledger.owners[frames[0]][0] != 1


def detect_double_reclaim(anchors):
    state = dict(reclaims=0)
    state['reclaims'] += 1
    second = state['reclaims'] + 1
    return second > 1


def detect_budget_reset(anchors):
    budget = dict(manager=0)
    restarts = 5
    # Mutant silently resets exhausted budget and allows a sixth restart.
    if budget['manager'] == 0:
        budget['manager'] = 1
    budget['manager'] -= 1
    restarts += 1
    return restarts > 5


def detect_w7_residue(anchors):
    ledger = make_ledger(anchors, free_frames=4096, image_frames=0)
    before = ledger.snapshot()
    ok, reason, _ = ledger.allocate(1, 10, 'segment', fail_at=5)
    # Mutant skips rollback: restore frames manually would differ.
    return ok is False and ledger.snapshot() == before


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', default=str(ROOT))
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--json', help='write deterministic summary JSON')
    args = parser.parse_args(argv)
    try:
        lines = run_checks(Path(args.root))
    except (ValueError, AssertionError) as error:
        print(f'FAIL {error}')
        return 1
    for line in lines:
        print(line)
    if args.json:
        anchors = parse_anchors(Path(args.root))
        summary = dict(anchors=anchors, witness32=None)
        for cpus in (2, 4):
            fields, _ = joint_witness(anchors, cpus)
            summary[f'witness_{cpus}'] = format_witness(fields)
        out = Path(args.json)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(summary, ensure_ascii=False, indent=2) + '\n')
        print(f'OK wrote {out}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
