//! Host-only 7-A expected grants. Manifest kinds identify instances, never
//! live cookies. Keep endpoint delegation separate from Store policy.
use prima_abi::boot_image::{KIND_INIT as INIT, MAX_ENTRIES};
use prima_initgen::rights::Right;
use prima_runtime::protocol::*;
use std::collections::{BTreeMap, BTreeSet};

const MANAGER: u64 = SERVICE_IMAGE_KIND_SERVICEMGR;
const STORE: u64 = SERVICE_BEHAVIOR_STORE;
const QUOTA: u64 = SERVICE_IMAGE_KIND_ABI_ISOLATION_QUOTA;
const FAULT: u64 = SERVICE_IMAGE_KIND_ABI_ISOLATION_FAULT;
const DUAL: u64 = SERVICE_IMAGE_KIND_LINUX_MATRIX;
const DERIVE: u64 = 1 << Right::Derive as u32;
const SEND: u64 = 1 << Right::TaskSend as u32;
const READ: u8 = 1;
const RESOLVE: u64 = 1 << Right::NsResolve as u32;
const MAP_READ: u64 = 1 << Right::SegMapR as u32;

/// create_service's root_rights, initial0 and initial1 (distinct objects).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Initial {
    namespace: u64,
    manager_send: u64,
    code: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Route {
    consumer: u64,
    owner: u8,
    view: u8,
    path: &'static str,
    operations: u8,
}
#[derive(Clone, Debug)]
struct Input {
    components: Vec<u64>,
    // consumer, provider, startup (false = runtime only), optional
    edges: Vec<(u64, u64, bool, bool)>,
    routes: Vec<Route>,
    // Minimum relevant subset of the created Store task capability.
    source: u64,
    manager: u64,
    endpoint: u64,
    handles: BTreeMap<u8, usize>,
    initial: BTreeMap<u64, Initial>,
}
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    startup: Vec<u64>,
    grants: Vec<Route>,
    authority: [u64; 3],
    handles: BTreeMap<u8, usize>,
    initial: BTreeMap<u64, Initial>,
}

fn baseline(profile: u64, components: Vec<u64>) -> Result<Input, String> {
    let (linux, native) = match profile {
        DUAL => (DUAL, SERVICE_IMAGE_KIND_C_PROBE),
        QUOTA | FAULT => (SERVICE_IMAGE_KIND_LINUX, profile),
        _ => return Err("unknown profile".into()),
    };
    let mut edges = vec![
        (SERVICE_BEHAVIOR_ALPHA, INIT, true, false),
        (MANAGER, INIT, true, false),
    ];
    for service in [SERVICE_BEHAVIOR_LOG, SERVICE_BEHAVIOR_NS, STORE] {
        edges.push((service, MANAGER, true, false));
    }
    for client in [native, linux] {
        edges.push((client, STORE, true, false));
        edges.push((MANAGER, client, false, false));
    }
    if profile == DUAL {
        edges.push((native, SERVICE_IMAGE_KIND_ECHO_ARGS, true, false));
        edges.push((native, SERVICE_IMAGE_KIND_TTY, true, false));
    } else if profile == QUOTA {
        edges.push((linux, native, true, false));
    } else {
        edges.push((native, linux, true, false));
    }
    let mut routes = vec![];
    let mut handles = BTreeMap::new();
    let mut grant = |consumer, owner, view, path, count| {
        routes.push(Route {
            consumer,
            owner,
            view,
            path,
            operations: READ,
        });
        handles.insert(owner, count);
    };
    grant(
        native,
        SERVICE_ROOT_NATIVE,
        SERVICE_ROOT_SHARED,
        "/shared/note",
        1,
    );
    if profile == QUOTA {
        grant(
            native,
            SERVICE_ROOT_NATIVE,
            SERVICE_ROOT_NATIVE,
            "/README",
            8,
        );
        grant(
            linux,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_LINUX,
            "/fixture.txt",
            1,
        );
    } else if profile == DUAL {
        grant(
            linux,
            SERVICE_ROOT_LINUX,
            SERVICE_ROOT_SHARED,
            "/shared/note",
            1,
        );
    }
    let initial = [
        SERVICE_BEHAVIOR_LOG,
        SERVICE_BEHAVIOR_NS,
        STORE,
        linux,
        native,
        SERVICE_IMAGE_KIND_TTY,
    ]
    .into_iter()
    .filter(|&k| k != SERVICE_IMAGE_KIND_TTY || profile == DUAL)
    .map(|kind| {
        (
            kind,
            Initial {
                namespace: if kind == linux {
                    RESOLVE | DERIVE
                } else {
                    RESOLVE
                },
                manager_send: SEND,
                code: MAP_READ,
            },
        )
    })
    .collect();
    Ok(Input {
        initial,
        components,
        edges,
        routes,
        source: DERIVE | SEND,
        manager: DERIVE | SEND,
        endpoint: SEND,
        handles,
    })
}

fn visit(
    node: u64,
    graph: &BTreeMap<u64, Vec<u64>>,
    stack: &mut Vec<u64>,
    order: &mut Vec<u64>,
) -> Result<(), String> {
    if order.contains(&node) {
        return Ok(());
    }
    if let Some(i) = stack.iter().position(|n| *n == node) {
        stack.push(node);
        return Err(format!("startup cycle {:?}", &stack[i..]));
    }
    stack.push(node);
    for &dep in &graph[&node] {
        visit(dep, graph, stack, order)?;
    }
    stack.pop();
    order.push(node);
    Ok(())
}

fn check(profile: u64, mut input: Input) -> Result<Plan, String> {
    let expected = baseline(profile, vec![])?;
    let mut graph = BTreeMap::new();
    input.components.sort();
    for &kind in &input.components {
        if graph.insert(kind, vec![]).is_some() {
            return Err(format!("duplicate {kind:#x}"));
        }
    }
    if graph.len() > MAX_ENTRIES {
        return Err("manifest capacity".into());
    }
    input.edges.sort();
    for &(client, provider, start, optional) in &input.edges {
        if !graph.contains_key(&client) {
            return Err(format!("missing {client:#x}"));
        }
        if !graph.contains_key(&provider) {
            if optional {
                continue;
            }
            return Err(format!("missing {provider:#x}"));
        }
        if start {
            graph.get_mut(&client).unwrap().push(provider);
        }
    }
    for edge in expected.edges {
        if !input.edges.contains(&edge) {
            return Err(format!("missing dependency {edge:?}"));
        }
    }
    let mut startup = vec![];
    for &node in graph.keys() {
        visit(node, &graph, &mut vec![], &mut startup)?;
    }
    if input.initial != expected.initial {
        return Err(format!(
            "create_service initial grants mismatch {:?}",
            input.initial
        ));
    }
    if input.source & !(DERIVE | SEND) != 0
        || input.source & DERIVE == 0
        || input.manager & !input.source != 0
    {
        return Err("Store root -> manager: invalid derivation".into());
    }
    if input.manager & DERIVE == 0 {
        return Err("manager -> client: missing Derive".into());
    }
    if input.endpoint != SEND || input.endpoint & !input.manager != 0 {
        return Err("manager -> client: expected TaskSend only".into());
    }
    input.routes.sort();
    let mut remaining: BTreeSet<_> = expected.routes.into_iter().collect();
    for route in &input.routes {
        if !remaining.remove(route) {
            return Err(format!(
                "manager -> Store {route:?}: denied, expected own view or shared read only"
            ));
        }
    }
    if !remaining.is_empty() {
        return Err(format!("missing grants {remaining:?}"));
    }
    let total = input
        .handles
        .values()
        .try_fold(0usize, |sum, n| sum.checked_add(*n))
        .ok_or("OFD overflow")?;
    if total > SERVICE_FILE_HANDLES
        || input
            .handles
            .values()
            .any(|n| *n > SERVICE_FILE_HANDLES_PER_OWNER)
    {
        return Err("OFD capacity".into());
    }
    if input.handles != expected.handles {
        return Err("owner reservation mismatch".into());
    }
    Ok(Plan {
        initial: input.initial,
        startup,
        grants: input.routes,
        authority: [input.source, input.manager, input.endpoint],
        handles: input.handles,
    })
}

#[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean"))]
fn inspect(profile: u64, entries: &crate::image::Manifest) -> Result<Plan, String> {
    let input = baseline(profile, entries.iter().map(|e| e.0).collect())?;
    let known: BTreeSet<_> = input
        .edges
        .iter()
        .flat_map(|&(c, p, _, _)| [c, p])
        .collect();
    for &kind in &input.components {
        if !known.contains(&kind) {
            return Err(format!("unexpected component {kind:#x}"));
        }
    }
    let plan = check(profile, input)?;
    let index = |kind| {
        entries
            .iter()
            .position(|e| e.0 == kind)
            .ok_or_else(|| format!("missing {kind:#x}"))
    };
    let supervisor = entries
        .iter()
        .position(|e| e.0 == SERVICE_IMAGE_KIND_SUPERVISOR);
    if entries.first().map(|e| e.0) != Some(INIT)
        || entries[0].1
            != crate::image::build_init_elf(
                index(SERVICE_BEHAVIOR_ALPHA)?,
                index(MANAGER)?,
                supervisor,
            )?
    {
        return Err("init handoff mismatch".into());
    }
    for (kind, bytes) in entries {
        if *kind == SERVICE_IMAGE_KIND_ECHO_ARGS {
            if *bytes != crate::image::pack_program_args(&["cat", "/shared/note"], &[])? {
                return Err("wrong cat arguments".into());
            }
        } else if !bytes.starts_with(b"\x7fELF") {
            return Err(format!("invalid ELF {kind:#x}"));
        }
    }
    if profile == DUAL {
        prima_abi::program_contract::validate(
            &entries[index(SERVICE_IMAGE_KIND_C_PROBE)?].1,
            prima_abi::program_contract::POSIX_STATIC,
            1,
        )
        .map_err(|e| format!("cat contract {e:?}"))?;
    }
    Ok(plan)
}

#[cfg(any(feature = "linux-probe", feature = "linux-proxy-lean"))]
pub(crate) fn observe(profile: u64, entries: &crate::image::Manifest) {
    if std::env::var_os("PRIMA_OBSERVE_ROUTES").is_some() {
        eprintln!("7-A profile={profile:#x} {:?}", inspect(profile, entries));
    }
}

#[cfg(feature = "linux-proxy-lean")]
fn checked_publish(
    profile: u64,
    manifest: crate::image::Manifest,
    publish: impl FnOnce(crate::image::Manifest) -> Result<(), String>,
) -> Result<(), String> {
    inspect(profile, &manifest)?;
    publish(manifest)
}

#[cfg(feature = "linux-proxy-lean")]
pub(crate) fn test_images(dir: &std::path::Path) -> Result<(), String> {
    use crate::{image, linux_proxy};
    for profile in [DUAL, QUOTA, FAULT] {
        let build = || {
            if profile == DUAL {
                image::dual_manifest(&dir.join("routes.img"))
            } else {
                linux_proxy::isolation_manifest(dir, profile)
            }
        };
        let off = build()?;
        let mut on = build()?;
        let plan = inspect(profile, &on)?;
        let before = dir.join(format!("routes-{profile:x}-off.img"));
        let after = dir.join(format!("routes-{profile:x}-on.img"));
        image::write_manifest(&before, off)?;
        checked_publish(profile, on.clone(), |entries| {
            image::write_manifest(&after, entries)
        })?;
        let read = |path| std::fs::read(path).map_err(|e| format!("ramdisk read: {e}"));
        if read(&before)? != read(&after)? {
            return Err(format!("ramdisk changed {profile:#x}"));
        }
        for i in 0..on.len() {
            let entry = on.remove(i);
            let kind = entry.0;
            let rejected = inspect(profile, &on).is_err();
            on.insert(i, entry);
            if !rejected {
                return Err(format!("accepted missing {kind:#x}"));
            }
        }
        for kind in [
            INIT,
            if profile == DUAL {
                SERVICE_IMAGE_KIND_C_PROBE
            } else {
                profile
            },
        ] {
            let i = on.iter().position(|e| e.0 == kind).unwrap();
            on[i].1[0] ^= 1;
            if inspect(profile, &on).is_ok() {
                return Err(format!("accepted corrupt {kind:#x}"));
            }
            on[i].1[0] ^= 1;
        }
        if profile == DUAL {
            use prima_abi::program_contract as contract;
            let i = on
                .iter()
                .position(|e| e.0 == SERVICE_IMAGE_KIND_C_PROBE)
                .unwrap();
            let note: Vec<_> = contract::note(contract::POSIX_STATIC, 1)
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            let at = on[i]
                .1
                .windows(note.len())
                .position(|bytes| bytes == note)
                .ok_or("cat note missing")?;
            on[i].1[at + 32] ^= 1;
            if !inspect(profile, &on).is_err_and(|e| e.starts_with("cat contract")) {
                return Err("accepted changed persona".into());
            }
            on[i].1[at + 32] ^= 1;
        }
        // Never consider an old image evidence. The only publication path
        // here runs after validation and must remain unreachable.
        on.retain(|e| e.0 != STORE);
        let rejected = dir.join(format!(
            "routes-{profile:x}-rejected-{}.img",
            std::process::id()
        ));
        if rejected.try_exists().map_err(|e| e.to_string())? {
            return Err("stale rejection artifact".into());
        }
        let result = checked_publish(profile, on, |entries| {
            image::write_manifest(&rejected, entries)
        });
        if result != Err(format!("missing {STORE:#x}"))
            || rejected.try_exists().map_err(|e| e.to_string())?
        {
            return Err("wrong missing Store failure".into());
        }
        println!("PASS routes {profile:#x} bytes=identical invalid_published=0 {plan:?}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Input {
        baseline(
            DUAL,
            vec![
                INIT,
                SERVICE_BEHAVIOR_ALPHA,
                MANAGER,
                STORE,
                SERVICE_BEHAVIOR_LOG,
                SERVICE_BEHAVIOR_NS,
                SERVICE_IMAGE_KIND_TTY,
                SERVICE_IMAGE_KIND_C_PROBE,
                SERVICE_IMAGE_KIND_ECHO_ARGS,
                DUAL,
            ],
        )
        .unwrap()
    }
    #[test]
    fn stable_shared_read() {
        let mut x = fixture();
        let a = check(DUAL, x.clone()).unwrap();
        x.components.reverse();
        x.edges.reverse();
        x.routes.reverse();
        assert_eq!(check(DUAL, x).unwrap(), a);
        assert_ne!(a.grants[0].owner, a.grants[1].owner);
    }
    #[test]
    fn private_view_denied() {
        let mut x = fixture();
        x.routes[1].view = SERVICE_ROOT_NATIVE;
        let err = check(DUAL, x).unwrap_err();
        assert!(err.contains("consumer: 263") && err.contains("view: 2") && err.contains("denied"));
    }
    #[test]
    fn shared_write_denied() {
        let mut x = fixture();
        x.routes[0].operations |= 2;
        assert!(check(DUAL, x).unwrap_err().contains("shared read only"));
    }
    #[test]
    fn missing_provider() {
        let mut x = fixture();
        x.components.retain(|k| *k != STORE);
        assert_eq!(check(DUAL, x).unwrap_err(), "missing 0x5");
    }
    #[test]
    fn duplicate_provider() {
        let mut x = fixture();
        x.components.push(STORE);
        assert_eq!(check(DUAL, x).unwrap_err(), "duplicate 0x5");
    }
    #[test]
    fn reports_full_cycle() {
        let mut x = fixture();
        x.edges.push((MANAGER, DUAL, true, false));
        assert_eq!(
            check(DUAL, x).unwrap_err(),
            "startup cycle [256, 263, 5, 256]"
        );
    }
    #[test]
    fn runtime_cycle_allowed() {
        let mut x = fixture();
        x.edges.push((DUAL, MANAGER, false, false));
        assert!(check(DUAL, x).is_ok());
    }
    #[test]
    fn manager_needs_derive() {
        let mut x = fixture();
        x.manager = SEND;
        assert_eq!(
            check(DUAL, x).unwrap_err(),
            "manager -> client: missing Derive"
        );
    }
    #[test]
    fn first_invalid_hop() {
        let mut x = fixture();
        x.source = DERIVE;
        x.endpoint |= DERIVE;
        assert_eq!(
            check(DUAL, x).unwrap_err(),
            "Store root -> manager: invalid derivation"
        );
    }
    #[test]
    fn no_downstream_escalation() {
        let mut x = fixture();
        x.endpoint |= DERIVE;
        assert_eq!(
            check(DUAL, x).unwrap_err(),
            "manager -> client: expected TaskSend only"
        );
    }
    #[test]
    fn checked_budget() {
        let mut x = fixture();
        x.handles.insert(1, usize::MAX);
        assert_eq!(check(DUAL, x).unwrap_err(), "OFD overflow");
    }
    #[test]
    fn owner_capacity() {
        let mut x = fixture();
        x.handles.insert(1, 9);
        assert_eq!(check(DUAL, x).unwrap_err(), "OFD capacity");
    }
    #[test]
    fn native_cannot_inherit_linux_root_derivation() {
        let mut x = fixture();
        x.initial
            .get_mut(&SERVICE_IMAGE_KIND_C_PROBE)
            .unwrap()
            .namespace |= DERIVE;
        assert!(
            check(DUAL, x)
                .unwrap_err()
                .contains("initial grants mismatch")
        );
    }
    #[test]
    fn missing_owner_grant_rejected() {
        let mut x = fixture();
        x.routes.pop();
        assert!(check(DUAL, x).unwrap_err().starts_with("missing grants"));
    }
    #[test]
    fn excessive_manifest_rejected() {
        let mut x = fixture();
        x.components.extend(1000..1000 + MAX_ENTRIES as u64);
        assert_eq!(check(DUAL, x).unwrap_err(), "manifest capacity");
    }
    #[test]
    fn missing_optional_no_fallback() {
        let mut x = fixture();
        let plan = check(DUAL, x.clone()).unwrap();
        x.edges.push((DUAL, 999, true, true));
        assert_eq!(check(DUAL, x).unwrap(), plan);
    }
}
