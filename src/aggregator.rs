use crate::models::{CallStackNode, EventType, SourceFrame, TraceEvent};
use crate::source_map::SourceMapper;
use crate::tracer::{Saturation, add_flagged};
use std::collections::HashMap;

/// Stage 3 of the pipeline: fold the flat [`TraceEvent`] stream into a [`CallStackNode`] tree.
///
/// Raw events are a sequence of boundaries and cost deltas, which no profiler viewer can read:
/// a flamegraph wants a tree where each frame carries what ran inside it (exclusive) and what it
/// caused to run (inclusive). This stage is that reconstruction.
///
/// The fold is deliberately not a map keyed by call path. A run can emit a million sampled `Step`
/// events, and building a path key per event would allocate for every one of them; open frames
/// live on a stack instead and a step only touches the innermost one, so accounting allocates per
/// *call*, not per instruction (`AGENTS.md`'s OOM constraint).
#[derive(Default)]
pub struct ProfileAggregator {
    // No cost state on purpose: the open-frame stack belongs to one fold, so a single aggregator
    // can be reused across runs without leaking cost from the previous trace. The one thing kept
    // is the last fold's answer to "did any counter clamp?" (#275), which `aggregate` resets.
    saturated: Saturation,
}

/// Placeholder frame for a WASM boundary the source mapper could not resolve.
///
/// Until Stage 2 resolves program counters (see [`SourceMapper`]), every WASM frame lands here,
/// and today every event carries `pc = 0` (see [`invoke_function`]), so a whole run collapses
/// into one frame. That is the honest output of the input it is given, and `wasm[0]` says so on
/// the flamegraph instead of inventing a name.
///
/// [`invoke_function`]: crate::tracer::invoke_function
fn wasm_frame(pc: usize) -> SourceFrame {
    SourceFrame {
        function_name: format!("wasm[{pc}]"),
        file_path: None,
        line_number: None,
    }
}

/// Frame for a Soroban host call.
///
/// The event says execution crossed into the host at `pc`, and the tracer names no host
/// function, so the call site is the best available label. Host frames stay distinct from the
/// WASM frame at the same `pc` because the two are different meters: host cost is the budget's
/// CPU instructions, while WASM cost is engine fuel read at the host bindings (#253).
fn host_frame(pc: usize) -> SourceFrame {
    SourceFrame {
        function_name: format!("host[{pc}]"),
        file_path: None,
        line_number: None,
    }
}

/// Frame for the tree returned by an event stream that opened no boundary at all.
///
/// Named separately from `wasm[pc]` so "there was nothing to aggregate" is distinguishable from
/// "everything ran unresolved".
fn empty_frame() -> SourceFrame {
    SourceFrame {
        function_name: "unsymbolized".to_string(),
        file_path: None,
        line_number: None,
    }
}

/// A frame that has been entered but not yet charged or closed.
fn open_node(frame: SourceFrame) -> CallStackNode {
    CallStackNode {
        frame,
        exclusive_cpu: 0,
        inclusive_cpu: 0,
        exclusive_mem: 0,
        inclusive_mem: 0,
        exclusive_hostcalls: 0,
        inclusive_hostcalls: 0,
        max_depth: 1,
        call_count: 1,
        children: HashMap::new(),
    }
}

/// Charge a cost delta to the frame that was executing, i.e. the innermost open one.
///
/// Saturating, matching [`ExecutionTracer::record_step`]: an absurd counter should show as an
/// absurd cost rather than roll over into a plausible small one.
///
/// [`ExecutionTracer::record_step`]: crate::tracer::ExecutionTracer::record_step
fn charge(open: &mut [CallStackNode], cpu_cost: u64, mem_cost: u64, sat: &mut Saturation) {
    if let Some(frame) = open.last_mut() {
        charge_to(frame, cpu_cost, mem_cost, sat);
    }
}

fn charge_to(frame: &mut CallStackNode, cpu_cost: u64, mem_cost: u64, sat: &mut Saturation) {
    frame.exclusive_cpu = add_flagged(frame.exclusive_cpu, cpu_cost, &mut sat.cpu);
    frame.exclusive_mem = add_flagged(frame.exclusive_mem, mem_cost, &mut sat.memory);
}

/// Merge a finished frame into its parent, or record it as a top-level frame.
///
/// Children are keyed by function name the way [`CallStackNode`] requires, so the same function
/// reached twice shares one node and their costs add up — which is what a flamegraph shows for a
/// helper called in a loop. A frame whose parent has the *same* name (recursion, or two frames the
/// trace cannot tell apart) folds into that parent rather than nesting beneath it, the way
/// flamegraph consumers collapse repeated stack frames; it also bounds the tree by distinct
/// functions instead of by call depth.
fn close(
    frame: CallStackNode,
    open: &mut [CallStackNode],
    roots: &mut Vec<CallStackNode>,
    sat: &mut Saturation,
) {
    let Some(parent) = open.last_mut() else {
        roots.push(frame);
        return;
    };

    if parent.frame.function_name == frame.frame.function_name {
        merge(parent, frame, sat);
        return;
    }

    let key = frame.frame.function_name.clone();
    match parent.children.get_mut(&key) {
        Some(existing) => merge(existing, frame, sat),
        None => {
            parent.children.insert(key, frame);
        }
    }
}

/// Add one frame's costs and subtree into an existing frame of the same name.
fn merge(into: &mut CallStackNode, from: CallStackNode, sat: &mut Saturation) {
    into.exclusive_cpu = add_flagged(into.exclusive_cpu, from.exclusive_cpu, &mut sat.cpu);
    into.exclusive_mem = add_flagged(into.exclusive_mem, from.exclusive_mem, &mut sat.memory);
    into.exclusive_hostcalls = add_flagged(
        into.exclusive_hostcalls,
        from.exclusive_hostcalls,
        &mut sat.hostcalls,
    );
    into.call_count = add_flagged(into.call_count, from.call_count, &mut sat.calls);
    into.max_depth = into.max_depth.max(from.max_depth);

    for (key, child) in from.children {
        match into.children.get_mut(&key) {
            Some(existing) => merge(existing, child, sat),
            None => {
                into.children.insert(key, child);
            }
        }
    }
}

/// Fill in each node's inclusive cost, returning this subtree's inclusive (cpu, mem).
///
/// Done in one post-order pass after the fold rather than incremented while closing frames:
/// `inclusive` is defined as exclusive cost plus everything the frame caused to run, so deriving
/// it from the finished tree cannot double-count a merged frame, and the invariant
/// `inclusive == exclusive + sum(children.inclusive)` holds at every node by construction.
fn compute_inclusive(node: &mut CallStackNode, sat: &mut Saturation) -> (u64, u64, u64) {
    let mut cpu = node.exclusive_cpu;
    let mut mem = node.exclusive_mem;
    let mut hostcalls = node.exclusive_hostcalls;

    for child in node.children.values_mut() {
        let (child_cpu, child_mem, child_hostcalls) = compute_inclusive(child, sat);
        cpu = add_flagged(cpu, child_cpu, &mut sat.cpu);
        mem = add_flagged(mem, child_mem, &mut sat.memory);
        hostcalls = add_flagged(hostcalls, child_hostcalls, &mut sat.hostcalls);
    }

    node.inclusive_cpu = cpu;
    node.inclusive_mem = mem;
    node.inclusive_hostcalls = hostcalls;
    let child_max_depth = node
        .children
        .values()
        .map(|child| child.max_depth)
        .max()
        .unwrap_or(0);
    if !node.children.is_empty() {
        node.max_depth = node.max_depth.max(1 + child_max_depth);
    }
    (cpu, mem, hostcalls)
}

/// Combine top-level frames into the single tree this stage returns.
///
/// One traced run has exactly one host-initiated call, so `roots` normally holds one frame. If a
/// drained tracer is reused across invocations, multiple roots are kept as siblings beneath a
/// synthetic root rather than nesting unrelated entries under the first one — a choice, because
/// [`CallStackNode`] gives the pipeline one frame to return rather than a forest.
fn fold_roots(roots: Vec<CallStackNode>, sat: &mut Saturation) -> CallStackNode {
    let mut roots = roots.into_iter();

    let Some(first) = roots.next() else {
        return open_node(empty_frame());
    };

    let remaining: Vec<CallStackNode> = roots.collect();
    if remaining.is_empty() {
        return first;
    }

    // Keep unrelated top-level frames as siblings instead of nesting them under the
    // first frame. A synthetic root holds them so the returned tree stays one node.
    let mut root = open_node(SourceFrame {
        function_name: "<profile>".to_string(),
        file_path: None,
        line_number: None,
    });
    let mut all = vec![first];
    all.extend(remaining);
    for frame in all {
        let key = frame.frame.function_name.clone();
        match root.children.get_mut(&key) {
            Some(existing) => merge(existing, frame, sat),
            None => {
                root.children.insert(key, frame);
            }
        }
    }
    root
}

impl ProfileAggregator {
    /// Create an aggregator. It carries no state between folds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Which counters clamped at `u64::MAX` during the most recent [`aggregate`] (#275).
    ///
    /// [`aggregate`]: ProfileAggregator::aggregate
    pub fn saturation(&self) -> Saturation {
        self.saturated
    }

    /// Fold a trace into a call tree, resolving each boundary's program counter with `mapper`.
    ///
    /// How each event kind is handled, and why:
    ///
    /// * `Call` charges its own delta to the *caller* — the cost recorded between two events
    ///   accrued before the callee ran — then opens a frame for the callee. The stream's first
    ///   `Call` has no caller, so its delta becomes the entry cost of the frame it opens.
    /// * `Step` charges the innermost open frame, which is the definition of exclusive cost. If
    ///   steps arrive with no frame open (a trace taken partway through a run) the frame is
    ///   opened from the event's `pc` rather than the cost being dropped.
    /// * `HostCall`/`HostReturn` open and close a host frame. They arrive paired, and the tracer
    ///   records zero on entry and the whole budget delta on return, so all host cost lands
    ///   inside the host frame instead of on whichever function happened to close last.
    /// * `Return` charges the frame being closed, then pops it.
    ///
    /// Two input shapes are tolerated rather than treated as errors, because both are reachable
    /// from a real contract. A run that traps mid-call never records its `Return` events, so
    /// whatever frames are still open when the stream ends are folded up the stack and kept —
    /// dropping them would discard exactly the expensive tail a profiler exists to show. An
    /// unmatched `Return` (whose `Call` was already drained by [`flush_trace`]) is ignored instead
    /// of panicking.
    ///
    /// `inclusive_*` is filled in on the returned tree, so a caller can read either half without
    /// recomputing it.
    ///
    /// # Current fidelity
    ///
    /// The tree can only be as deep as the boundaries the engine reports and only as named as
    /// Stage 2 allows. `wasmi` reports no inner WASM-to-WASM calls and every event carries
    /// `pc = 0`, so today's real trace folds into one `wasm[0]` frame holding a single `host[0]`
    /// child with all the measured budget — the contract's own work is attributed to the WASM
    /// frame, and nothing inside it is separated. That is the honest output of the input it is
    /// given, and the unnamed frames say so on the flamegraph instead of inventing names. The
    /// tests below therefore feed synthetic event streams — the shape a deeper trace will produce
    /// once Phases 2 and 3 land — so the fold itself is covered now.
    ///
    /// [`flush_trace`]: crate::tracer::ExecutionTracer::flush_trace
    pub fn aggregate(&mut self, events: Vec<TraceEvent>, mapper: &SourceMapper) -> CallStackNode {
        let mut open: Vec<CallStackNode> = Vec::new();
        let mut roots: Vec<CallStackNode> = Vec::new();
        let mut sat = Saturation::default();

        // Stage 2 answers with the whole inline stack, innermost first; the tree keys on the frame
        // that is actually executing, which is the first of them. Folding the rest of the stack
        // into the tree as synthetic depth is a later decision, not #156's, and taking the innermost
        // frame keeps every boundary named the way Phases 2 and 3 pinned them.
        let wasm_node = |pc| {
            let frame = mapper
                .resolve(pc)
                .into_iter()
                .next()
                .unwrap_or_else(|| wasm_frame(pc));
            open_node(frame)
        };

        for event in events {
            match event.event_type {
                EventType::Call => {
                    // `wasm_node` is called before the borrow of `open` below ends, so the callee
                    // is built first and only then charged to — or pushed onto — the stack.
                    let mut callee = wasm_node(event.pc);
                    match open.last_mut() {
                        // The delta was spent on the way in, by whoever is calling.
                        Some(caller) => charge_to(caller, event.cpu_cost, event.mem_cost, &mut sat),
                        // Nothing is open yet, so this is the traced run's own entry cost.
                        None => charge_to(&mut callee, event.cpu_cost, event.mem_cost, &mut sat),
                    }
                    open.push(callee);
                }
                EventType::Step => {
                    if open.is_empty() {
                        open.push(wasm_node(event.pc));
                    }
                    charge(&mut open, event.cpu_cost, event.mem_cost, &mut sat);
                }
                EventType::HostCall => {
                    charge(&mut open, event.cpu_cost, event.mem_cost, &mut sat);
                    let mut node = open_node(host_frame(event.pc));
                    node.exclusive_hostcalls = 1;
                    open.push(node);
                }
                // Both return kinds charge the frame that is ending, then hand it to its parent.
                EventType::HostReturn | EventType::Return => {
                    if let Some(mut frame) = open.pop() {
                        charge_to(&mut frame, event.cpu_cost, event.mem_cost, &mut sat);
                        close(frame, &mut open, &mut roots, &mut sat);
                    }
                }
            }
        }

        // A trapped run leaves frames open; fold them into their parents so the partial trace
        // survives instead of being lost with the missing Returns.
        while let Some(frame) = open.pop() {
            close(frame, &mut open, &mut roots, &mut sat);
        }

        let mut tree = fold_roots(roots, &mut sat);
        compute_inclusive(&mut tree, &mut sat);
        self.saturated = sat;
        tree
    }

    /// Fold several exports' traces into one artifact tree.
    ///
    /// A single export goes through [`aggregate`](ProfileAggregator::aggregate) unchanged, so a
    /// one-`--fn` run produces the same tree it always has. Two or more exports are folded
    /// separately — each export's trace has its own boundary stack and cost — and each folded
    /// tree is placed beneath a frame named after its export. Those export frames are kept as
    /// siblings under `fold_roots`'s synthetic `<profile>` root, so two exports that both reach
    /// `wasm[0]` stay distinguishable by their export name.
    pub fn aggregate_exports(
        &mut self,
        exports: Vec<(String, Vec<TraceEvent>)>,
        mapper: &SourceMapper,
    ) -> CallStackNode {
        if exports.len() == 1 {
            let events = exports
                .into_iter()
                .next()
                .map(|(_, events)| events)
                .unwrap_or_default();
            return self.aggregate(events, mapper);
        }

        let mut sat = Saturation::default();
        let mut roots = Vec::with_capacity(exports.len());
        for (export, events) in exports {
            let mut export_aggregator = ProfileAggregator::new();
            let tree = export_aggregator.aggregate(events, mapper);
            sat = sat.merge(export_aggregator.saturated);

            let mut root = open_node(SourceFrame {
                function_name: export,
                file_path: None,
                line_number: None,
            });
            root.children.insert(tree.frame.function_name.clone(), tree);
            roots.push(root);
        }

        let mut tree = fold_roots(roots, &mut sat);
        compute_inclusive(&mut tree, &mut sat);
        self.saturated = sat;
        tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(pc: usize, event_type: EventType, cpu_cost: u64, mem_cost: u64) -> TraceEvent {
        TraceEvent {
            pc,
            event_type,
            cpu_cost,
            mem_cost,
        }
    }

    /// Stage 2 resolves nothing yet, so every frame in these tests is named by its `pc`.
    fn aggregate(events: Vec<TraceEvent>) -> CallStackNode {
        ProfileAggregator::new().aggregate(events, &SourceMapper::unmapped())
    }

    /// #306: charging an open frame adds the CPU and memory deltas to its exclusive costs.
    #[test]
    fn charge_adds_cpu_and_memory_cost_to_the_open_frame() {
        let mut open = [open_node(empty_frame())];
        let mut sat = Saturation::default();

        charge(&mut open, 3, 4, &mut sat);

        assert_eq!(open[0].exclusive_cpu, 3);
        assert_eq!(open[0].exclusive_mem, 4);
    }

    /// #305: opening a frame initializes its costs and call metadata.
    #[test]
    fn open_node_initializes_an_empty_frame() {
        let node = open_node(SourceFrame {
            function_name: "f".into(),
            file_path: None,
            line_number: None,
        });

        assert_eq!(node.frame.function_name, "f");
        assert_eq!(node.exclusive_cpu, 0);
        assert_eq!(node.inclusive_cpu, 0);
        assert_eq!(node.exclusive_mem, 0);
        assert_eq!(node.inclusive_mem, 0);
        assert_eq!(node.exclusive_hostcalls, 0);
        assert_eq!(node.inclusive_hostcalls, 0);
        assert_eq!(node.max_depth, 1);
        assert_eq!(node.call_count, 1);
        assert!(node.children.is_empty());
    }

    /// #304: an empty aggregation result is explicitly unsymbolized.
    #[test]
    fn empty_frame_is_unsymbolized_without_source_location() {
        let frame = empty_frame();

        assert_eq!(frame.function_name, "unsymbolized");
        assert!(frame.file_path.is_none());
        assert!(frame.line_number.is_none());
    }

    /// #303: host frames include their program counter and no source location.
    #[test]
    fn host_frame_names_the_program_counter_without_source_location() {
        let frame = host_frame(7);

        assert_eq!(frame.function_name, "host[7]");
        assert!(frame.file_path.is_none());
        assert!(frame.line_number.is_none());
    }

    #[test]
    fn aggregate_single_step_pins_frame_name_and_costs() {
        let frame = ProfileAggregator::new().aggregate(
            vec![
                event(1, EventType::Call, 0, 0),
                event(1, EventType::Step, 40, 5),
                event(1, EventType::Return, 0, 0),
            ],
            &SourceMapper::unmapped(),
        );

        assert_eq!(frame.frame.function_name, "wasm[1]");
        assert_eq!(frame.exclusive_cpu, 40);
        assert_eq!(frame.exclusive_mem, 5);
        assert_eq!(frame.inclusive_cpu, 40);
    }

    #[test]
    fn a_call_and_return_pair_becomes_one_frame_holding_every_step_cost() {
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 40, 5),
            event(1, EventType::Step, 60, 5),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.frame.function_name, "wasm[1]");
        assert_eq!(tree.exclusive_cpu, 100);
        assert_eq!(tree.inclusive_cpu, 100);
        assert_eq!(tree.exclusive_mem, 10);
        assert!(tree.children.is_empty());
    }

    #[test]
    fn a_nested_call_becomes_a_child_and_the_parent_is_inclusive_of_it() {
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 10, 0),
            event(2, EventType::Call, 0, 0),
            event(2, EventType::Step, 70, 0),
            event(2, EventType::Return, 0, 0),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.exclusive_cpu, 10, "only the parent's own steps");
        assert_eq!(tree.inclusive_cpu, 80, "its steps plus the callee's");
        assert_eq!(tree.children["wasm[2]"].exclusive_cpu, 70);
        assert_eq!(tree.children["wasm[2]"].inclusive_cpu, 70);
    }

    #[test]
    fn the_cost_of_entering_a_call_lands_on_the_caller() {
        // `cpu_cost` is the delta since the previous event, so what a Call records was spent
        // before the callee ran. Charging it to the callee would move cost into the wrong frame.
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 5, 1),
            event(2, EventType::Call, 7, 2),
            event(2, EventType::Return, 0, 0),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(
            tree.exclusive_cpu, 12,
            "the caller's own steps plus the walk into the callee"
        );
        assert_eq!(tree.exclusive_mem, 3);
        assert_eq!(tree.children["wasm[2]"].exclusive_cpu, 0);
    }

    #[test]
    fn the_entry_cost_of_the_first_call_belongs_to_the_frame_it_opens() {
        // The stream's first boundary arrives outside any frame, so this delta has no caller.
        // Dropping it would under-report every traced run by its own entry cost.
        let tree = aggregate(vec![
            event(1, EventType::Call, 5, 1),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.frame.function_name, "wasm[1]");
        assert_eq!(tree.exclusive_cpu, 5);
        assert_eq!(tree.exclusive_mem, 1);
    }

    #[test]
    fn the_same_function_reached_twice_shares_one_frame_with_pooled_cost() {
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(2, EventType::Call, 0, 0),
            event(2, EventType::Step, 30, 0),
            event(2, EventType::Return, 0, 0),
            event(2, EventType::Call, 0, 0),
            event(2, EventType::Step, 45, 0),
            event(2, EventType::Return, 0, 0),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(
            tree.children.len(),
            1,
            "two visits to the same frame must not print as two flamegraph bars"
        );
        assert_eq!(tree.children["wasm[2]"].exclusive_cpu, 75);
        assert_eq!(tree.inclusive_cpu, 75);
    }

    #[test]
    fn a_self_recursive_function_pools_into_one_frame() {
        // Recursion repeats a name down the stack, not just side by side. Folding a frame into a
        // parent of the same name is what flamegraph consumers do with repeated stack frames, and
        // it keeps a deeply recursive contract from producing a tree as deep as its call stack.
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 30, 0),
            event(1, EventType::Return, 0, 0),
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 45, 0),
            event(1, EventType::Return, 0, 0),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.frame.function_name, "wasm[1]");
        assert!(
            tree.children.is_empty(),
            "the recursion folded into its caller"
        );
        assert_eq!(tree.exclusive_cpu, 75);
        assert_eq!(tree.inclusive_cpu, 75);
    }

    #[test]
    fn recursion_keeps_a_call_count_instead_of_hiding_it() {
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 30, 0),
            event(1, EventType::Return, 0, 0),
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 45, 0),
            event(1, EventType::Return, 0, 0),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.children.len(), 0);
        assert_eq!(tree.call_count, 3);
    }

    #[test]
    fn unrelated_roots_are_siblings_under_a_synthetic_root() {
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 10, 0),
            event(1, EventType::Return, 0, 0),
            event(2, EventType::Call, 0, 0),
            event(2, EventType::Step, 20, 0),
            event(2, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.frame.function_name, "<profile>");
        assert!(tree.children.contains_key("wasm[1]"));
        assert!(tree.children.contains_key("wasm[2]"));
        assert_eq!(tree.max_depth, 2);
    }

    #[test]
    fn named_exports_keep_distinct_roots_under_the_profile_frame() {
        let mut aggregator = ProfileAggregator::new();
        let tree = aggregator.aggregate_exports(
            vec![
                (
                    "transfer".to_string(),
                    vec![
                        event(1, EventType::Call, 0, 0),
                        event(1, EventType::Step, 10, 0),
                        event(1, EventType::Return, 0, 0),
                    ],
                ),
                (
                    "mint".to_string(),
                    vec![
                        event(1, EventType::Call, 0, 0),
                        event(1, EventType::Step, 20, 0),
                        event(1, EventType::Return, 0, 0),
                    ],
                ),
            ],
            &SourceMapper::unmapped(),
        );

        assert_eq!(tree.frame.function_name, "<profile>");
        assert_eq!(
            tree.children["transfer"].children["wasm[1]"].exclusive_cpu,
            10
        );
        assert_eq!(tree.children["mint"].children["wasm[1]"].exclusive_cpu, 20);
        assert_eq!(tree.inclusive_cpu, 30);
    }

    #[test]
    fn a_single_named_export_has_no_synthetic_wrapper() {
        let mut aggregator = ProfileAggregator::new();
        let tree = aggregator.aggregate_exports(
            vec![(
                "transfer".to_string(),
                vec![
                    event(1, EventType::Call, 0, 0),
                    event(1, EventType::Step, 10, 0),
                    event(1, EventType::Return, 0, 0),
                ],
            )],
            &SourceMapper::unmapped(),
        );

        assert_eq!(tree.frame.function_name, "wasm[1]");
        assert_eq!(tree.inclusive_cpu, 10);
    }

    #[test]
    fn host_cost_gets_a_frame_of_its_own_beneath_the_caller() {
        // The tracer records zero on HostCall and the whole budget delta on HostReturn, so this
        // pairing is what keeps measured host cost off whichever WASM frame closed last.
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::HostCall, 0, 0),
            event(1, EventType::HostReturn, 1000, 250),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.children["host[1]"].exclusive_cpu, 1000);
        assert_eq!(tree.children["host[1]"].exclusive_mem, 250);
        assert_eq!(
            tree.exclusive_cpu, 0,
            "the contract frame spent nothing itself"
        );
        assert_eq!(tree.inclusive_cpu, 1000);
    }

    #[test]
    fn a_run_that_traps_mid_call_keeps_its_open_frames() {
        // A trap ends the run without the `Return` events, so this is the whole-trace shape of
        // an out-of-fuel contract: the expensive tail must survive.
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 10, 0),
            event(2, EventType::Call, 0, 0),
            event(2, EventType::Step, 70, 0),
        ]);

        assert_eq!(tree.frame.function_name, "wasm[1]");
        assert_eq!(tree.exclusive_cpu, 10);
        assert_eq!(tree.children["wasm[2]"].exclusive_cpu, 70);
        assert_eq!(
            tree.inclusive_cpu, 80,
            "no cost was lost with the missing returns"
        );
    }

    #[test]
    fn steps_arriving_before_any_boundary_still_get_a_frame() {
        // A trace taken partway through a run starts mid-function. The cost is the point of the
        // exercise, so it opens a frame from the event's own pc rather than being dropped.
        let tree = aggregate(vec![
            event(7, EventType::Step, 20, 3),
            event(7, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.frame.function_name, "wasm[7]");
        assert_eq!(tree.exclusive_cpu, 20);
        assert_eq!(tree.exclusive_mem, 3);
    }

    #[test]
    fn an_unmatched_return_and_an_empty_trace_both_yield_an_empty_root() {
        // A `Return` whose `Call` was already drained by a previous fold has no frame to close.
        for events in [vec![event(1, EventType::Return, 99, 99)], Vec::new()] {
            let tree = aggregate(events);

            assert_eq!(tree.frame.function_name, "unsymbolized");
            assert_eq!(tree.exclusive_cpu, 0);
            assert_eq!(tree.inclusive_cpu, 0);
            assert!(tree.children.is_empty());
        }
    }

    #[test]
    fn boundaries_that_share_a_pc_fold_into_one_frame_without_losing_cost() {
        // This is what today's engine actually delivers: every event carries `pc = 0`, so nested
        // calls are indistinguishable. The depth is wrong until Phase 2, the total is not.
        let tree = aggregate(vec![
            event(0, EventType::Call, 0, 0),
            event(0, EventType::Step, 10, 0),
            event(0, EventType::Call, 0, 0),
            event(0, EventType::Step, 5, 0),
            event(0, EventType::Return, 0, 0),
            event(0, EventType::Return, 0, 0),
        ]);

        assert_eq!(tree.frame.function_name, "wasm[0]");
        assert!(tree.children.is_empty());
        assert_eq!(tree.exclusive_cpu, 15);
    }

    /// Assert the inclusive/exclusive relationship at every node, returning the subtree total so
    /// the sum can be checked against what the parent recorded.
    fn inclusive_total(node: &CallStackNode) -> (u64, u64) {
        let mut cpu = node.exclusive_cpu;
        let mut mem = node.exclusive_mem;

        for child in node.children.values() {
            let (child_cpu, child_mem) = inclusive_total(child);
            cpu += child_cpu;
            mem += child_mem;
        }

        assert_eq!(
            node.inclusive_cpu, cpu,
            "{} must carry its own cost plus its children's",
            node.frame.function_name
        );
        assert_eq!(node.inclusive_mem, mem, "{}", node.frame.function_name);
        (node.inclusive_cpu, node.inclusive_mem)
    }

    #[test]
    fn every_frame_satisfies_inclusive_equalling_exclusive_plus_children() {
        // `formatter` prints exclusive cost while callers read inclusive totals; a tree where a
        // merged or repeated frame double-counted would silently agree with itself.
        let tree = aggregate(vec![
            event(1, EventType::Call, 0, 0),
            event(1, EventType::Step, 10, 2),
            event(2, EventType::Call, 0, 0),
            event(2, EventType::Step, 5, 1),
            event(3, EventType::Call, 0, 0),
            event(3, EventType::Step, 7, 0),
            event(3, EventType::Return, 0, 0),
            event(2, EventType::Return, 0, 0),
            event(1, EventType::HostCall, 0, 0),
            event(1, EventType::HostReturn, 100, 20),
            event(1, EventType::Return, 0, 0),
        ]);

        assert_eq!(inclusive_total(&tree), (122, 23));
        assert_eq!(tree.exclusive_cpu, 10);
        assert_eq!(tree.children["wasm[2]"].inclusive_cpu, 12);
        assert_eq!(tree.children["host[1]"].inclusive_cpu, 100);
    }

    #[test]
    fn folding_the_same_trace_twice_gives_the_same_tree() {
        let nested = || {
            vec![
                event(1, EventType::Call, 0, 0),
                event(1, EventType::Step, 40, 0),
                event(1, EventType::Return, 0, 0),
            ]
        };

        let mapper = SourceMapper::unmapped();
        let mut aggregator = ProfileAggregator::new();
        let first = aggregator.aggregate(nested(), &mapper);
        let second = aggregator.aggregate(nested(), &mapper);

        assert_eq!(first, second, "the fold must retain nothing between runs");

        // A run that costs nothing reports nothing rather than the previous run's cost.
        let empty = aggregator.aggregate(Vec::new(), &mapper);
        assert_eq!(empty.exclusive_cpu, 0);
    }

    #[test]
    fn an_inlined_stack_names_the_frame_on_its_innermost_frame() {
        // Stage 2 now answers with the whole inline stack, and the tree still keys on the first of
        // them: at address `14` the code that is running is `wrapping_add`, and the call site is a
        // fact about that frame -- not a second frame the engine ever entered. Turning the stack
        // into synthetic depth would invent WASM boundaries the tracer cannot report, which is what
        // `only_the_outer_invocation_is_recorded_as_a_boundary` pins about the engine.
        let fixture = include_bytes!("../fixtures/dwarf_probe/dwarf_probe.wasm");
        let mapper = SourceMapper::new(fixture).expect("the fixture carries DWARF");

        let tree = ProfileAggregator::new().aggregate(
            vec![
                event(14, EventType::Call, 0, 0),
                event(14, EventType::Step, 40, 0),
                event(14, EventType::Return, 0, 0),
            ],
            &mapper,
        );

        assert_eq!(tree.frame.function_name, "<u64>::wrapping_add");
        assert_eq!(tree.frame.line_number, Some(2612), "the inlined core line");
        assert_eq!(tree.inclusive_cpu, 40);
        assert!(tree.children.is_empty(), "one call, one frame: {tree:?}");
    }

    #[test]
    fn an_address_with_no_frame_still_falls_back_to_its_pc_name() {
        // The empty stack is the degraded answer, not an error: an address in the gaps between
        // function bodies (`16` is a size prefix) names nothing, so the frame keeps the `wasm[pc]`
        // name the tracer already had and the cost stays attributed to something.
        let fixture = include_bytes!("../fixtures/dwarf_probe/dwarf_probe.wasm");
        let mapper = SourceMapper::new(fixture).expect("the fixture carries DWARF");

        let tree = ProfileAggregator::new().aggregate(
            vec![
                event(16, EventType::Call, 0, 0),
                event(16, EventType::Step, 7, 0),
                event(16, EventType::Return, 0, 0),
            ],
            &mapper,
        );

        assert_eq!(tree.frame.function_name, "wasm[16]");
        assert_eq!(tree.frame.file_path, None);
        assert_eq!(tree.inclusive_cpu, 7);
    }

    /// #275: a counter driven to `u64::MAX` keeps saturating — no panic, no wrap — and the fold
    /// now says which metric it clamped, so the figure can be reported as a floor.
    #[test]
    fn a_saturated_cpu_counter_is_flagged_and_still_clamped() {
        let mut aggregator = ProfileAggregator::new();
        let tree = aggregator.aggregate(
            vec![
                event(0, EventType::Call, 0, 0),
                event(0, EventType::Step, u64::MAX, 5),
                event(0, EventType::Step, 1, 5),
                event(0, EventType::Return, 0, 0),
            ],
            &SourceMapper::unmapped(),
        );

        assert_eq!(tree.exclusive_cpu, u64::MAX, "saturating, not wrapping");
        assert_eq!(tree.exclusive_mem, 10, "the metric that fit is untouched");
        let saturation = aggregator.saturation();
        assert!(saturation.cpu && !saturation.memory, "{saturation:?}");
        assert_eq!(saturation.metrics(), vec!["cpu"]);
    }

    /// The inclusive pass saturates on its own even when no single frame did: two children at
    /// `u64::MAX / 2 + 1` each fit, their sum does not.
    #[test]
    fn a_counter_that_saturates_only_when_children_are_summed_is_flagged() {
        let half = u64::MAX / 2 + 1;
        let mut aggregator = ProfileAggregator::new();
        let tree = aggregator.aggregate(
            vec![
                event(0, EventType::Call, 0, 0),
                event(0, EventType::HostCall, 0, 0),
                event(0, EventType::HostReturn, 0, half),
                event(1, EventType::Call, 0, 0),
                event(1, EventType::Step, 0, half),
                event(1, EventType::Return, 0, 0),
                event(0, EventType::Return, 0, 0),
            ],
            &SourceMapper::unmapped(),
        );

        assert_eq!(tree.inclusive_mem, u64::MAX);
        assert!(aggregator.saturation().memory);
        assert!(!aggregator.saturation().cpu);
    }

    /// A normal fold flags nothing, and the flags belong to the latest fold only: a reused
    /// aggregator does not carry an old run's saturation into a clean one.
    #[test]
    fn a_clean_fold_flags_nothing_even_after_a_saturated_one() {
        let mut aggregator = ProfileAggregator::new();
        aggregator.aggregate(
            vec![
                event(0, EventType::Call, 0, 0),
                event(0, EventType::Step, u64::MAX, 0),
                event(0, EventType::Step, 1, 0),
            ],
            &SourceMapper::unmapped(),
        );
        assert!(aggregator.saturation().any());

        aggregator.aggregate(
            vec![
                event(0, EventType::Call, 0, 0),
                event(0, EventType::Step, 40, 2),
                event(0, EventType::Return, 0, 0),
            ],
            &SourceMapper::unmapped(),
        );
        assert!(!aggregator.saturation().any());
        assert_eq!(aggregator.saturation().warning(), None);
    }

    /// #307: charging past `u64::MAX` saturates on CPU while memory gets its delta.
    #[test]
    fn charge_to_saturates_cpu_at_u64_max_and_still_adds_memory() {
        let mut frame = open_node(empty_frame());
        frame.exclusive_cpu = u64::MAX;
        frame.exclusive_mem = 0;
        let mut sat = Saturation::default();

        charge_to(&mut frame, 1, 2, &mut sat);

        assert_eq!(frame.exclusive_cpu, u64::MAX);
        assert_eq!(frame.exclusive_mem, 2);
    }

    /// #308: closing a frame with no open parent records it as a root.
    #[test]
    fn close_with_empty_open_stack_pushes_the_frame_as_a_root() {
        let mut roots: Vec<CallStackNode> = Vec::new();
        let mut sat = Saturation::default();

        close(open_node(empty_frame()), &mut [], &mut roots, &mut sat);

        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].frame.function_name, "unsymbolized");
    }

    /// #309: merging adds exclusive counters from the incoming frame into the target.
    #[test]
    fn merge_adds_exclusive_cpu_mem_and_hostcalls() {
        let mut into = open_node(empty_frame());
        into.exclusive_cpu = 1;
        into.exclusive_mem = 2;
        into.exclusive_hostcalls = 3;

        let mut from = open_node(empty_frame());
        from.exclusive_cpu = 4;
        from.exclusive_mem = 5;
        from.exclusive_hostcalls = 6;

        let mut sat = Saturation::default();
        merge(&mut into, from, &mut sat);

        assert_eq!(into.exclusive_cpu, 5);
        assert_eq!(into.exclusive_mem, 7);
        assert_eq!(into.exclusive_hostcalls, 9);
    }

    /// #310: inclusive CPU is the node's exclusive CPU plus its child's inclusive CPU.
    #[test]
    fn compute_inclusive_adds_child_costs_to_the_parent() {
        let mut node = open_node(empty_frame());
        node.exclusive_cpu = 10;
        node.exclusive_mem = 20;
        node.exclusive_hostcalls = 3;

        let mut child = open_node(SourceFrame {
            function_name: "child".to_string(),
            file_path: None,
            line_number: None,
        });
        child.exclusive_cpu = 5;
        child.inclusive_cpu = 5;
        child.exclusive_mem = 7;
        child.inclusive_mem = 7;
        child.exclusive_hostcalls = 2;
        child.inclusive_hostcalls = 2;
        node.children.insert("child".to_string(), child);

        let mut sat = Saturation::default();
        let totals = compute_inclusive(&mut node, &mut sat);

        assert_eq!(totals, (15, 27, 5));
        assert_eq!(node.inclusive_cpu, 15);
    }

    /// #311: folding an empty list of roots yields an empty `unsymbolized` root.
    #[test]
    fn fold_roots_with_empty_vec_returns_unsymbolized_root() {
        let mut sat = Saturation::default();

        let tree = fold_roots(Vec::new(), &mut sat);

        assert_eq!(tree.frame.function_name, "unsymbolized");
        assert!(tree.children.is_empty());
        assert!(!sat.any());
    }

    /// Pins `wasm_frame(7)` (#302): the placeholder for a WASM boundary the mapper could not
    /// resolve is named by its program counter and carries no source location. The expected values
    /// are read from the function's own body (`format!("wasm[{pc}]")`, `file_path: None`,
    /// `line_number: None`), not recorded from a run.
    #[test]
    fn wasm_frame_names_the_pc_and_has_no_source_location() {
        let frame = wasm_frame(7);

        assert_eq!(frame.function_name, "wasm[7]");
        assert!(frame.file_path.is_none());
        assert!(frame.line_number.is_none());
    }

    #[test]
    fn new_aggregator_with_no_events_pins_unsymbolized_zero_frame() {
        let frame = ProfileAggregator::new().aggregate(Vec::new(), &SourceMapper::unmapped());

        assert_eq!(frame.frame.function_name, "unsymbolized");
        assert_eq!(frame.exclusive_cpu, 0);
    }
}
