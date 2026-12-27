#!/usr/bin/env python3
"""7.1-B host-only state/authorization checker and negative fixtures.

The checker compares the mapped subset shared by cosir, the x86_64 kernel and
the OSTD contracts against the field mapping in lean/README.md:

* authorization set: Capability {owner, obj, rights, active, parent} plus
  locations (HeldBy / InMessage / InNamespace);
* observable returns: success value or error, with failure atomicity;
* container reclaimability: namespace entry <-> location bidirectionality and
  MountTargetDead for destroyed mounted targets;
* resource balance: frame ownership and invalidation confirmation, quota
  charged == released + active.

Fixtures mutate one invariant at a time to prove the checker rejects:
  1. failed return yet namespace name deleted;
  2. page frame handed to another domain before invalidation confirmation;
  3. duplicate completion refunds quota twice.

This module is a *host-only* fixture. `assert_host_only` verifies that no
release image builder or cargo manifest references it; it must never be part
of boot/release images.
"""

import argparse
import copy
from dataclasses import dataclass, field
from pathlib import Path
import re
import sys

sys.dont_write_bytecode = True

ROOT = Path(__file__).resolve().parent.parent
FIXTURE_TOKEN = 'stage7_1_state_auth_check'

# Mapping rows required to exist in the checked-in Lean formal definitions.
LEAN_ANCHORS = {
    'lean/Formal/State.lean': ['structure Capability', 'owner', 'obj', 'rights', 'active',
                               'parent', 'inductive Location', 'structure State'],
    'lean/Formal/Container.lean': ['structure Namespace', 'def bindNs', 'def unbindNs', 'W4Ok'],
    'lean/Formal/Revoke.lean': ['def revoked', 'def revoke'],
    'lean/Formal/Drop.lean': ['def drop'],
    'lean/Formal/Move.lean': ['def applyMove'],
    'lean/Formal/Quota.lean': ['def admitA', 'def releaseA', 'def transfer', 'WellFormed'],
    'lean/Formal/QuotaPool.lean': ['def admit', 'def release', 'WellFormed'],
}


@dataclass
class Violation:
    kind: str
    detail: str


@dataclass
class Outcome:
    ok: bool
    value: object = None
    error: str | None = None


@dataclass
class Capability:
    owner: int
    obj: str
    rights: frozenset
    parent: int | None = None
    active: bool = True


@dataclass
class Frame:
    owner: str | None = None          # domain label, None when not owned
    state: str = 'free'               # free | mapped | quarantined
    targets: set = field(default_factory=set)
    confirmed: set = field(default_factory=set)

    def pending(self):
        return self.targets - self.confirmed


@dataclass
class Model:
    caps: dict = field(default_factory=dict)
    locations: dict = field(default_factory=dict)   # cap -> tuple
    bindings: dict = field(default_factory=dict)    # (ns, path) -> (kind, cap)
    objects: dict = field(default_factory=dict)     # name -> bool live
    frames: dict = field(default_factory=dict)      # frame -> Frame
    quota: 'QuotaLedger | None' = None
    audit_used: int = 0
    audit_limit: int = 10_000

    def snapshot(self):
        """State projection compared by the failure-atomicity check."""
        return dict(
            caps={k: copy.deepcopy(v) for k, v in sorted(self.caps.items())},
            locations=dict(sorted(self.locations.items())),
            bindings=dict(sorted(self.bindings.items())),
            objects=dict(sorted(self.objects.items())),
            frames={k: copy.deepcopy(v) for k, v in sorted(self.frames.items())},
            quota=None if self.quota is None else self.quota.snapshot(),
        )


def fresh_model(audit_limit=10_000):
    model = Model(audit_limit=audit_limit)
    model.objects.update({'task:1': True, 'task:2': True, 'ns:1': True,
                          'segment:image': True, 'segment:data': True})
    ns_rights = frozenset({'derive', 'ns_resolve', 'ns_bind', 'ns_unbind',
                           'ns_mount', 'ns_unmount', 'ns_destroy'})
    model.caps[1] = Capability(1, 'segment:data', frozenset({'derive', 'seg_map_r'}))
    model.caps[2] = Capability(1, 'ns:1', ns_rights)
    model.caps[3] = Capability(1, 'task:1', frozenset({'derive', 'task_send'}))
    model.caps[4] = Capability(1, 'segment:data',
                               frozenset({'derive', 'seg_map_r', 'seg_map_w'}), parent=1)
    for cap in (1, 2, 3, 4):
        model.locations[cap] = ('held_by', 1)
    return model


def cap_held(model, caller, cap):
    return model.locations.get(cap) == ('held_by', caller)


def structural(model, cap):
    return cap in (2, 3)


def audit_preflight(model, needed):
    return model.audit_used + needed <= model.audit_limit


def op_bind(model, caller, ns_cap, path, cap):
    if not cap_held(model, caller, ns_cap) or 'ns_bind' not in model.caps[ns_cap].rights:
        return Outcome(False, error='MissingRight')
    if not cap_held(model, caller, cap) or structural(model, cap):
        return Outcome(False, error='NotHeld/Structural')
    key = (ns_cap, path)
    if key in model.bindings:
        return Outcome(False, error='Overlap')
    if not audit_preflight(model, 2):
        model.audit_used += 0
        return Outcome(False, error='AuditFull')
    model.bindings[key] = ('bound', cap)
    model.locations[cap] = ('in_namespace', ns_cap, path)
    model.audit_used += 2
    return Outcome(True)


def op_unbind(model, caller, ns_cap, path, inject_mutation=False):
    """Kernel semantics preflight audit before clearing the entry (STAB-3)."""
    if not cap_held(model, caller, ns_cap) or 'ns_unbind' not in model.caps[ns_cap].rights:
        return Outcome(False, error='MissingRight')
    key = (ns_cap, path)
    entry = model.bindings.get(key)
    if entry is None or entry[0] != 'bound':
        return Outcome(False, error='NotFound')
    if not audit_preflight(model, 2):
        if inject_mutation:
            # Mutant: delete name before detecting AuditFull.
            cap = model.bindings.pop(key)[1]
            model.locations[cap] = ('held_by', caller)
        return Outcome(False, error='AuditFull')
    cap = model.bindings.pop(key)[1]
    model.locations[cap] = ('held_by', caller)
    model.audit_used += 2
    return Outcome(True, value=cap)


def op_drop(model, caller, cap):
    """§4.5 single-location drop (record kept); kernel additionally retires."""
    if cap not in model.caps or not cap_held(model, caller, cap):
        return Outcome(False, error='NotHeld')
    if structural(model, cap):
        return Outcome(False, error='StructuralCap')
    model.locations.pop(cap, None)
    return Outcome(True)


def op_derive(model, caller, parent, rights):
    if not cap_held(model, caller, parent) or 'derive' not in model.caps[parent].rights:
        return Outcome(False, error='MissingRight')
    if not model.caps[parent].active:
        return Outcome(False, error='TargetDead')
    if not set(rights) <= model.caps[parent].rights:
        return Outcome(False, error='RightsExceeded')
    new_id = max(model.caps) + 1
    model.caps[new_id] = Capability(caller, model.caps[parent].obj, frozenset(rights),
                                    parent=parent)
    model.locations[new_id] = ('held_by', caller)
    return Outcome(True, value=new_id)


def op_revoke(model, root, holder):
    if root not in model.caps or not cap_held(model, holder, root):
        return Outcome(False, error='HolderMismatch')
    if structural(model, root):
        return Outcome(False, error='StructuralCap')
    if not model.caps[root].active:
        return Outcome(False, error='AlreadyRevoked')
    children = {}
    for cap_id, cap in model.caps.items():
        if cap.parent is not None:
            children.setdefault(cap.parent, []).append(cap_id)
    revoked = []
    pending = [root]
    while pending:
        current = pending.pop()
        if current in revoked:
            continue
        revoked.append(current)
        pending.extend(children.get(current, []))
    for cap_id in revoked:
        model.caps[cap_id].active = False
        if model.locations.get(cap_id, (None,))[0] == 'held_by':
            model.locations.pop(cap_id, None)
    return Outcome(True, value=sorted(revoked))


def op_destroy_namespace(model, caller, ns_cap):
    if not cap_held(model, caller, ns_cap):
        return Outcome(False, error='NotHeld')
    doomed = [key for key in model.bindings if key[0] == ns_cap]
    for key in doomed:
        _, cap = model.bindings.pop(key)
        model.caps[cap].active = False
        model.locations.pop(cap, None)
    model.objects[model.caps[ns_cap].obj] = False
    return Outcome(True)


def op_unmount(model, caller, ns_cap, path):
    key = (ns_cap, path)
    entry = model.bindings.get(key)
    if entry is None or entry[0] != 'mount':
        return Outcome(False, error='NotFound')
    _, cap = model.bindings.pop(key)
    model.locations.pop(cap, None)
    return Outcome(True)


def mount_target_dead(model, ns_cap, entry):
    kind, cap = entry
    if kind != 'mount' or cap not in model.caps:
        return False
    target = model.caps[cap].obj
    return not model.caps[cap].active or not model.objects.get(target, False)


# --- frames / invalidation -------------------------------------------------

def unmap_frame(model, frame_id, targets):
    frame = model.frames[frame_id]
    if frame.owner is None:
        return Outcome(False, error='NotMapped')
    frame.owner = None
    frame.state = 'quarantined'
    frame.targets = set(targets)
    frame.confirmed = set()
    return Outcome(True)


def confirm_invalidation(model, frame_id, cpu):
    frame = model.frames[frame_id]
    if cpu not in frame.targets:
        return Outcome(False, error='InvalidCpuTarget')
    if cpu in frame.confirmed:
        return Outcome(True, value=False)       # idempotent duplicate
    frame.confirmed.add(cpu)
    if not frame.pending() and frame.state == 'quarantined':
        frame.state = 'free'
    return Outcome(True, value=True)


def allocate_frame(model, frame_id, domain, inject_premature=False):
    frame = model.frames[frame_id]
    if frame.owner is not None:
        return Outcome(False, error='StillOwned')
    if frame.pending() and not inject_premature:
        return Outcome(False, error='InvalidationPending')
    # Mutant skips the pending check and hands the frame to another domain
    # while unconfirmed targets remain recorded.
    frame.owner = domain
    frame.state = 'mapped'
    if not inject_premature:
        frame.targets.clear()
        frame.confirmed.clear()
    return Outcome(True)


# --- quota ledger (subset of prima-runtime IoQuotaLedger) ------------------

@dataclass
class Lease:
    id: int
    domain: int
    disk_bytes: int


class QuotaLedger:
    """Block-request ledger mirroring IoQuotaLedger block invariants."""

    def __init__(self, per_domain_bytes, per_domain_requests, global_bytes,
                 global_requests, lease_slots, max_domains=16):
        self.limits = dict(per_domain_bytes=per_domain_bytes,
                           per_domain_requests=per_domain_requests,
                           global_bytes=global_bytes,
                           global_requests=global_requests)
        self.lease_slots = lease_slots
        self.max_domains = max_domains
        self.leased = []
        self.next_id = 1
        self.used = {}            # domain -> [bytes, requests]
        self.global_used = [0, 0]
        self.stats = {}           # domain -> counters
        self.global_stats = self._empty_stats()

    @staticmethod
    def _empty_stats():
        return dict(admitted=0, charged_b=0, charged_r=0, released_b=0, released_r=0,
                    settled_b=0, completed=0, failed=0, cancelled=0, abandoned=0)

    def snapshot(self):
        return dict(leased=copy.deepcopy(self.leased), used=copy.deepcopy(self.used),
                    global_used=list(self.global_used),
                    stats=copy.deepcopy(self.stats),
                    global_stats=copy.deepcopy(self.global_stats))

    def _domain_stats(self, domain):
        if domain not in self.stats:
            self.stats[domain] = self._empty_stats()
            if len(self.stats) > self.max_domains:
                # Keep the model bounded; mirrors idle-slot reuse only for
                # the simple fixture where domains are never idle on overflow.
                return self.stats[domain]
        return self.stats[domain]

    def _fits(self, domain, amount, requests):
        if domain != 0:
            used = self.used.setdefault(domain, [0, 0])
            if used[0] + amount > self.limits['per_domain_bytes']:
                return 'DomainExhausted'
            if used[1] + requests > self.limits['per_domain_requests']:
                return 'DomainExhausted'
        if self.global_used[0] + amount > self.limits['global_bytes']:
            return 'GlobalExhausted'
        if self.global_used[1] + requests > self.limits['global_requests']:
            return 'GlobalExhausted'
        return None

    def admit_block(self, domain, amount, requests=1):
        if len(self.leased) >= self.lease_slots:
            return Outcome(False, error='LeaseTableFull')
        refusal = self._fits(domain, amount, requests)
        if refusal:
            return Outcome(False, error=refusal)
        used = self.used.setdefault(domain, [0, 0])
        used[0] += amount
        used[1] += requests
        self.global_used[0] += amount
        self.global_used[1] += requests
        lease = Lease(self.next_id, domain, amount)
        self.next_id += 1
        self.leased.append(lease)
        stats = self._domain_stats(domain)
        for scope in (stats, self.global_stats):
            scope['admitted'] += 1
            scope['charged_b'] += amount
            scope['charged_r'] += requests
        return Outcome(True, value=lease)

    def _take(self, lease):
        index = next((i for i, item in enumerate(self.leased)
                      if item.id == lease.id), None)
        if index is None:
            return None
        return self.leased.pop(index)

    def _release(self, stored, requests=1):
        self.used[stored.domain][0] -= stored.disk_bytes
        self.used[stored.domain][1] -= requests
        self.global_used[0] -= stored.disk_bytes
        self.global_used[1] -= requests

    def settle_block(self, lease, outcome, inject_duplicate=False):
        stored = self._take(lease)
        if stored is None:
            if inject_duplicate:
                # Mutant: a second completion refunds quota again.
                last = Lease(lease.id, lease.domain, lease.disk_bytes)
                self.used.setdefault(lease.domain, [0, 0])
                if lease.domain not in self.stats:
                    self.stats[lease.domain] = self._empty_stats()
                self.used[lease.domain][0] -= last.disk_bytes
                self.used[lease.domain][1] -= 1
                self.global_used[0] -= last.disk_bytes
                self.global_used[1] -= 1
                for scope in (self.stats[lease.domain], self.global_stats):
                    scope['released_b'] += last.disk_bytes
                    scope['released_r'] += 1
                    scope['completed'] += 1
                return Outcome(True)
            return Outcome(False, error='UnknownLease')
        self._release(stored)
        stats = self._domain_stats(stored.domain)
        for scope in (stats, self.global_stats):
            scope['released_b'] += stored.disk_bytes
            scope['released_r'] += 1
            if outcome == 'Completed':
                scope['settled_b'] += stored.disk_bytes
                scope['completed'] += 1
            elif outcome == 'Failed':
                scope['failed'] += 1
            elif outcome == 'Cancelled':
                scope['cancelled'] += 1
            else:
                raise ValueError(f'unknown outcome {outcome}')
        return Outcome(True)

    def reclaim_domain(self, domain):
        doomed = [lease for lease in self.leased if lease.domain == domain]
        for lease in doomed:
            self._take(lease)
            self._release(lease)
        if doomed:
            stats = self._domain_stats(domain)
            for scope in (stats, self.global_stats):
                scope['abandoned'] += len(doomed)
                scope['released_b'] += sum(lease.disk_bytes for lease in doomed)
                scope['released_r'] += len(doomed)
        return len(doomed)

    def is_consistent(self):
        """Mirror of IoQuotaLedger::is_consistent for the two block dimensions."""
        lease_global = [0, 0]
        lease_domain = {}
        for lease in self.leased:
            lease_global[0] += lease.disk_bytes
            lease_global[1] += 1
            entry = lease_domain.setdefault(lease.domain, [0, 0])
            entry[0] += lease.disk_bytes
            entry[1] += 1
        if lease_global != self.global_used:
            return False
        for domain, used in self.used.items():
            active = lease_domain.get(domain, [0, 0])
            if used != active:
                return False
            stats = self.stats.get(domain)
            if stats is None:
                if active != [0, 0]:
                    return False
                continue
            if stats['charged_b'] != stats['released_b'] + used[0]:
                return False
            if stats['charged_r'] != stats['released_r'] + used[1]:
                return False
        total_b = sum(used[0] for used in self.used.values())
        total_r = sum(used[1] for used in self.used.values())
        if [total_b, total_r] != self.global_used:
            return False
        g = self.global_stats
        if g['charged_b'] != g['released_b'] + self.global_used[0]:
            return False
        if g['charged_r'] != g['released_r'] + self.global_used[1]:
            return False
        terminals = g['completed'] + g['failed'] + g['cancelled'] + g['abandoned']
        return terminals + len(self.leased) == g['admitted']


# --- invariant checks ------------------------------------------------------

def check_invariants(model):
    violations = []
    # Authorization set / CDT well-formedness for active capabilities.
    for cap_id, cap in sorted(model.caps.items()):
        if cap.active and cap.parent is not None:
            parent = model.caps.get(cap.parent)
            if parent is None or not parent.active or parent.obj != cap.obj or cap.parent >= cap_id:
                violations.append(Violation('cdt_wellformed',
                                            f'cap {cap_id} parent {cap.parent} invalid'))
        loc = model.locations.get(cap_id)
        if loc is not None and loc[0] == 'held_by' and not model.objects.get(f'task:{loc[1]}', True):
            violations.append(Violation('dangling_holder', f'cap {cap_id} holder {loc[1]} dead'))
        if loc is not None and loc[0] == 'in_namespace':
            binding = model.bindings.get((loc[1], loc[2]))
            if binding is None or binding[1] != cap_id:
                violations.append(Violation('container_consistency',
                                            f'cap {cap_id} location missing binding {loc[1:] }'))
        if cap.active and loc is not None and loc[0] in ('held_by', 'in_namespace'):
            pass
        if not cap.active and loc is not None and loc[0] == 'held_by':
            violations.append(Violation('revoked_held',
                                        f'inactive cap {cap_id} still HeldBy'))
    for key, (kind, cap_id) in sorted(model.bindings.items()):
        if cap_id not in model.caps:
            violations.append(Violation('container_consistency',
                                        f'binding {key} refers to missing cap {cap_id}'))
            continue
        if model.caps[cap_id].active:
            expected = ('in_namespace', key[0], key[1])
            if model.locations.get(cap_id) != expected:
                violations.append(Violation('container_consistency',
                                            f'binding {key} active cap {cap_id} location mismatch'))
        if mount_target_dead(model, key[0], (kind, cap_id)) and kind == 'mount':
            # Dead mounts are allowed to stay until unmount (spec §11.7).
            pass
    # Frame invalidation gate.
    for frame_id, frame in sorted(model.frames.items()):
        if not frame.confirmed <= frame.targets:
            violations.append(Violation('invalidation_tracking',
                                        f'frame {frame_id} confirmed not subset of targets'))
        if frame.pending() and frame.owner is not None:
            violations.append(Violation('premature_frame_delivery',
                                        f'frame {frame_id} delivered to {frame.owner} '
                                        f'with pending {sorted(frame.pending())}'))
        if frame.pending() and frame.state != 'quarantined':
            violations.append(Violation('premature_frame_reuse',
                                        f'frame {frame_id} state {frame.state} while pending'))
    if model.quota is not None and not model.quota.is_consistent():
        violations.append(Violation('quota_balance', 'quota ledger not consistent'))
    return violations


def check_transition(before, after, outcome):
    """Failure atomicity: an error return must leave the state projection equal."""
    violations = []
    if not outcome.ok and before != after:
        changed = sorted(key for key in before if before[key] != after[key])
        violations.append(Violation('failure_atomicity',
                                    f'error {outcome.error} changed {changed}'))
    return violations


def lean_view(model):
    """Mapped observable fields: auth set, returns handled by caller,
    container entries and resource balances (representation differences noted)."""
    auth = {cap_id: dict(owner=cap.owner, obj=cap.obj, rights=sorted(cap.rights),
                         active=cap.active, parent=cap.parent,
                         location=model.locations.get(cap_id))
            for cap_id, cap in sorted(model.caps.items())}
    container = sorted((ns, path, kind, cap) for (ns, path), (kind, cap)
                       in model.bindings.items())
    frames = {fid: dict(owner=f.owner, state=f.state, targets=sorted(f.targets),
                        confirmed=sorted(f.confirmed))
              for fid, f in sorted(model.frames.items())}
    balance = None if model.quota is None else dict(
        global_used=list(model.quota.global_used),
        active=[
            dict(id=lease.id, domain=lease.domain, bytes=lease.disk_bytes)
            for lease in model.quota.leased
        ])
    return dict(auth=auth, container=container, frames=frames, quota=balance)


def assert_host_only(root=ROOT):
    """Reject any release image / cargo manifest reference to this fixture."""
    root = Path(root)
    scanned = []
    patterns = []
    for rel in ('xtask/src/image.rs', 'xtask/src/main.rs', 'xtask/Cargo.toml', 'Cargo.toml',
                'prima-initgen/Cargo.toml', 'scripts/ci.py'):
        path = root / rel
        if path.is_file():
            scanned.append(rel)
            for lineno, line in enumerate(path.read_text().splitlines(), 1):
                if FIXTURE_TOKEN in line:
                    patterns.append(f'{rel}:{lineno}')
    workspace = (root / 'Cargo.toml').read_text() if (root / 'Cargo.toml').is_file() else ''
    members = re.findall(r'"([^"]+)"', workspace)
    if any('stage7_1_state_auth_check' in member for member in members):
        patterns.append('Cargo.toml members')
    if not scanned:
        raise ValueError('no release image inputs found to scan')
    if patterns:
        raise ValueError('fixture referenced by release inputs: ' + ', '.join(patterns))
    return scanned


def check_lean_mapping(root=ROOT):
    root = Path(root)
    missing = []
    for rel, anchors in LEAN_ANCHORS.items():
        path = root / rel
        if not path.is_file():
            missing.append(f'{rel}: missing file')
            continue
        text = path.read_text()
        for anchor in anchors:
            if anchor not in text:
                missing.append(f'{rel}: missing {anchor!r}')
    readme = root / 'lean/README.md'
    if not readme.is_file() or '映照契约' not in readme.read_text():
        missing.append('lean/README.md: missing mapping contract')
    if missing:
        raise ValueError('Lean mapping anchors missing: ' + '; '.join(missing))
    return list(LEAN_ANCHORS)


# --- fixtures for the three counterexamples --------------------------------

def fixture_failed_unbind_deletes_name():
    """Counterexample 1: error return yet namespace entry was deleted."""
    model = fresh_model(audit_limit=3)
    first = op_bind(model, 1, 2, 'lib', 4)
    assert first.ok, first.error
    before = model.snapshot()
    outcome = op_unbind(model, 1, 2, 'lib', inject_mutation=True)
    after = model.snapshot()
    assert not outcome.ok and outcome.error == 'AuditFull'
    violations = check_transition(before, after, outcome) + check_invariants(model)
    return violations


def fixture_failed_unbind_control():
    """Control: preflight rejects before mutating, same error code."""
    model = fresh_model(audit_limit=3)
    assert op_bind(model, 1, 2, 'lib', 4).ok
    before = model.snapshot()
    outcome = op_unbind(model, 1, 2, 'lib')
    after = model.snapshot()
    assert not outcome.ok and outcome.error == 'AuditFull'
    return check_transition(before, after, outcome) + check_invariants(model)


def fixture_premature_frame_delivery(cpus=2, inject=True):
    """Counterexample 2: frame delivered to another domain before confirm."""
    model = fresh_model()
    assert cpus >= 2
    model.frames[1] = Frame(owner='domain-A', state='mapped')
    target = model.frames[1]
    assert unmap_frame(model, 1, list(range(cpus))).ok
    # Out-of-order confirmations: confirm only the highest CPU first.
    assert confirm_invalidation(model, 1, cpus - 1).ok
    assert target.pending() == set(range(cpus - 1))
    if not inject:
        refused = allocate_frame(model, 1, 'domain-B')
        if refused.ok:
            raise AssertionError('control should refuse pending allocation')
        return check_invariants(model), refused
    outcome = allocate_frame(model, 1, 'domain-B', inject_premature=True)
    return check_invariants(model), outcome


def single_core_frame_control():
    """Single-core baseline: unmap -> confirm 0 -> allocate to B succeeds."""
    model = fresh_model()
    model.frames[1] = Frame(owner='domain-A', state='mapped')
    assert not allocate_frame(model, 1, 'domain-B').ok  # still owned
    assert unmap_frame(model, 1, [0]).ok
    refused = allocate_frame(model, 1, 'domain-B')
    assert not refused.ok and refused.error == 'InvalidationPending'
    assert confirm_invalidation(model, 1, 0).ok
    assert confirm_invalidation(model, 1, 0).ok       # duplicate is idempotent
    assert allocate_frame(model, 1, 'domain-B').ok
    assert check_invariants(model) == []
    return lean_view(model)


def fixture_duplicate_quota_refund():
    """Counterexample 3: same completion event refunds quota twice."""
    production = dict(per_domain_bytes=16 * 1024 * 1024, per_domain_requests=4096,
                      global_bytes=64 * 1024 * 1024, global_requests=16384)
    ledger = QuotaLedger(production['per_domain_bytes'], production['per_domain_requests'],
                         production['global_bytes'], production['global_requests'],
                         lease_slots=64)
    admitted = ledger.admit_block(7, 4112)
    assert admitted.ok, admitted.error
    lease = admitted.value
    first = ledger.settle_block(lease, 'Completed')
    assert first.ok
    before = ledger.snapshot()
    second = ledger.settle_block(lease, 'Completed', inject_duplicate=True)
    after = ledger.snapshot()
    violations = check_transition(before, after, second)
    if not ledger.is_consistent():
        violations.append(Violation('quota_balance', 'duplicate completion refunded twice'))
    return violations


def production_quota_scene():
    """Host check of R5 production first-limit (64 lease slots before 4096)."""
    ledger = QuotaLedger(16 * 1024 * 1024, 4096, 64 * 1024 * 1024, 16384, lease_slots=64)
    leases = []
    for _ in range(64):
        outcome = ledger.admit_block(7, 4112)
        assert outcome.ok, outcome.error
        leases.append(outcome.value)
    refused_a = ledger.admit_block(7, 4112)
    refused_b = ledger.admit_block(8, 4112)
    assert not refused_a.ok and refused_a.error == 'LeaseTableFull'
    assert not refused_b.ok and refused_b.error == 'LeaseTableFull'
    assert ledger.is_consistent()
    for lease in leases:
        assert ledger.settle_block(lease, 'Completed').ok
    assert ledger.global_used == [0, 0]
    assert ledger.is_consistent()
    assert ledger.global_stats['admitted'] == 64
    assert ledger.global_stats['completed'] == 64
    # Fixture distinguishes domain exhaustion from lease table full.
    reduced = QuotaLedger(16 * 1024 * 1024, 1, 64 * 1024 * 1024, 16384, lease_slots=64)
    one = reduced.admit_block(7, 4112)
    assert one.ok
    two = reduced.admit_block(7, 4112)
    other = reduced.admit_block(8, 4112)
    assert not two.ok and two.error == 'DomainExhausted'
    assert other.ok
    assert reduced.settle_block(one.value, 'Failed').ok
    assert reduced.settle_block(other.value, 'Cancelled').ok
    assert reduced.is_consistent()
    return dict(production_lease_slots=64, production_domain_requests=4096,
                fixture_domain_requests=1, first_refusal='LeaseTableFull',
                reduced_refusal='DomainExhausted')


def run_checks(root=ROOT):
    lines = []
    scanned = assert_host_only(root)
    lines.append(f'PASS host-only fixture scan files={len(scanned)} token={FIXTURE_TOKEN}')
    anchors = check_lean_mapping(root)
    lines.append(f'PASS lean mapping anchors modules={len(anchors)}')
    assert fixture_failed_unbind_control() == []
    lines.append('PASS control failed unbind keeps entry')
    v1 = fixture_failed_unbind_deletes_name()
    kinds = sorted({v.kind for v in v1})
    assert 'failure_atomicity' in kinds, kinds
    lines.append(f'PASS counterexample failed-return-name-deleted rejected={kinds}')
    single_core_frame_control()
    for cpus in (2, 4):
        violations, outcome = fixture_premature_frame_delivery(cpus=cpus, inject=False)
        assert violations == [], violations
        assert not outcome.ok and outcome.error == 'InvalidationPending'
    lines.append('PASS single-core control and 2/4-vcpu pending allocation refusal')
    v2, _ = fixture_premature_frame_delivery(cpus=2, inject=True)
    assert any(v.kind == 'premature_frame_delivery' for v in v2), v2
    lines.append('PASS counterexample premature-frame-delivery rejected')
    v3 = fixture_duplicate_quota_refund()
    assert any(v.kind in ('quota_balance', 'failure_atomicity') for v in v3), v3
    lines.append('PASS counterexample duplicate-quota-refund rejected')
    scene = production_quota_scene()
    lines.append(f'PASS production quota scene {scene}')
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', default=str(ROOT))
    parser.add_argument('--check', action='store_true', help='run all fixtures and checks')
    args = parser.parse_args(argv)
    try:
        lines = run_checks(Path(args.root))
    except (AssertionError, ValueError) as error:
        print(f'FAIL {error}')
        return 1
    for line in lines:
        print(line)
    return 0


if __name__ == '__main__':
    sys.exit(main())
