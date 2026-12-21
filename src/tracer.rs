use crate::models::{EventType, TraceEvent};
use soroban_env_host::{Host, budget::AsBudget};
// `error` is deliberately absent. With the subscriber #214 installs, an `error!` on a fatal path
// prints a second copy of the sentence `main` already prints, with a module path in front of it;
// the three sites that logged here are `debug!` now, so the breadcrumb survives for `-vv` while
// the user-facing text stays single-sourced in the CLI.
use tracing::{debug, error, info, trace};

/// Collects costed execution events while a WASM contract runs under `wasmi`.
///
/// The tracer is fed by the engine hooks in [`invoke_function`] and by
/// [`instantiate_module`]; it owns no engine state itself, so it can be cloned,
/// inspected, and drained independently of the run being profiled.
///
/// Two knobs bound the trace's size and cost, both inherited from the PRD's OOM
/// constraints: [`with_sample_rate`] throttles how many `Step` events are emitted,
/// and [`with_instruction_ceiling`] stops a runaway contract from buffering an
/// unbounded number of events.
///
/// [`invoke_function`]: crate::tracer::invoke_function
/// [`instantiate_module`]: crate::tracer::instantiate_module
/// [`with_sample_rate`]: ExecutionTracer::with_sample_rate
/// [`with_instruction_ceiling`]: ExecutionTracer::with_instruction_ceiling
#[derive(Default, Debug, Clone)]
pub struct ExecutionTracer {
    /// Every event emitted so far, in execution order.
    pub events: Vec<TraceEvent>,
    // Accumulated CPU cost required before the next `Step` event is emitted.
    sample_rate: u64,
    // Hard limit on `record_step` calls; exceeding it aborts the trace.
    instruction_ceiling: u64,
    // Steps recorded so far, counted regardless of whether they were sampled.
    instruction_count: u64,
    // Cost carried forward from steps that have not crossed the sample threshold yet.
    current_step_cost: u64,
    current_mem_cost: u64,
    // Budget snapshots captured at matching `record_host_call`s, so nested host calls
    // cannot overwrite an outer snapshot.
    host_snapshots: Vec<(u64, u64)>,
    // Engine fuel a host binding measured that could not be charged onto its `HostCall` event, held
    // for the next step (#253). Only reachable if an event was recorded between the hook and the
    // binding, which the hook as written never does; kept so such a segment is never dropped.
    pending_segment_fuel: u64,
    // Which counters hit `u64::MAX` while this trace was built (#275).
    saturated: Saturation,
}

/// Which cost counters saturated at `u64::MAX` while a profile was built (#275).
///
/// Every counter in the tracer and the aggregator adds with `saturating_add`, which is right — a
/// counter that wrapped would report a small, plausible number — but a saturated counter is just as
/// silent: `u64::MAX` reads as a large figure rather than as "this is a floor". These flags are the
/// signal that it happened, set at the add that clamped and reported once, as a `warning:` line, by
/// whoever prints the run (see [`Saturation::warning`]).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Saturation {
    /// A CPU counter: engine fuel for wasm segments, budget instructions for host frames.
    pub cpu: bool,
    /// A memory-bytes counter.
    pub memory: bool,
    /// A host-call counter.
    pub hostcalls: bool,
    /// A frame's call counter.
    pub calls: bool,
}

impl Saturation {
    /// Whether any counter saturated.
    pub fn any(&self) -> bool {
        self.cpu || self.memory || self.hostcalls || self.calls
    }

    /// Both sets of flags at once: a metric saturated if it saturated in either.
    pub fn merge(self, other: Saturation) -> Saturation {
        Saturation {
            cpu: self.cpu || other.cpu,
            memory: self.memory || other.memory,
            hostcalls: self.hostcalls || other.hostcalls,
            calls: self.calls || other.calls,
        }
    }

    /// The saturated metrics, named the way `--metric` spells them (`calls` has no flag of its own).
    pub fn metrics(&self) -> Vec<&'static str> {
        [
            (self.cpu, "cpu"),
            (self.memory, "memory"),
            (self.hostcalls, "hostcalls"),
            (self.calls, "calls"),
        ]
        .into_iter()
        .filter_map(|(hit, name)| hit.then_some(name))
        .collect()
    }

    /// The one line to print on stderr after `warning: `, or `None` for a run where nothing
    /// saturated — so a normal run prints nothing at all.
    ///
    /// One sentence for every affected metric rather than one per counter: a run that saturates
    /// tends to saturate in many frames at once, and the reader needs to know *which* numbers are
    /// floors, not how many adds clamped.
    pub fn warning(&self) -> Option<String> {
        let metrics = self.metrics();
        if metrics.is_empty() {
            return None;
        }
        Some(format!(
            "a cost counter saturated at u64::MAX ({max}) while this profile was built, so its \
             {list} figures are a floor, not a total: the real cost was larger than the counter \
             can hold. Profile a smaller input, or one export at a time.",
            max = u64::MAX,
            list = metrics.join(", "),
        ))
    }
}

/// `a + b`, clamped at `u64::MAX`, raising `flag` when it clamped.
///
/// The arithmetic is exactly `saturating_add` — nothing here can panic — and the flag is the only
/// difference: it is what lets a clamped counter be reported instead of read as a measurement.
pub(crate) fn add_flagged(a: u64, b: u64, flag: &mut bool) -> u64 {
    match a.checked_add(b) {
        Some(sum) => sum,
        None => {
            *flag = true;
            u64::MAX
        }
    }
}

impl ExecutionTracer {
    /// Create a tracer with the MVP defaults: sample every ~100 CPU units, and abort
    /// past 100M instructions (the PRD's ceiling for a contract run).
    pub fn new() -> Self {
        Self {
            sample_rate: 100,
            instruction_ceiling: 100_000_000,
            ..Default::default()
        }
    }

    /// Set the CPU cost that must accumulate before a `Step` event is emitted.
    ///
    /// Lower means finer-grained cost attribution and more memory spent on the event
    /// buffer; higher means a smaller trace at the cost of detail.
    pub fn with_sample_rate(mut self, sample_rate: u64) -> Self {
        self.sample_rate = sample_rate;
        self
    }

    /// Set the maximum number of steps accepted before
    /// [`record_step`](crate::tracer::ExecutionTracer::record_step) starts failing.
    ///
    /// This bounds the trace buffer; the run's fuel budget, which is derived from the same number,
    /// is what stops a loop that never reaches a boundary (#252, `src/main.rs`).
    pub fn with_instruction_ceiling(mut self, ceiling: u64) -> Self {
        self.instruction_ceiling = ceiling;
        self
    }

    /// The ceiling set by [`with_instruction_ceiling`], so the run that owns this tracer can size
    /// the engine's fuel budget from the same `--instruction-limit` (#252).
    ///
    /// [`with_instruction_ceiling`]: ExecutionTracer::with_instruction_ceiling
    pub fn instruction_ceiling(&self) -> u64 {
        self.instruction_ceiling
    }

    /// Which counters saturated while this trace was recorded (#275).
    pub fn saturation(&self) -> Saturation {
        self.saturated
    }

    /// Charge the engine fuel spent by the wasm segment that ended at a host binding (#253).
    ///
    /// Called from the binding itself — the one place a `Caller`, and so the fuel meter, is in
    /// scope — which runs just after the `CallingHost` hook recorded its `HostCall`. The cost goes
    /// onto that event, because the aggregator charges a `HostCall`'s cost to the frame that made
    /// the call: the wasm that ran the segment. Charging a later event instead would misattribute it
    /// whenever the host call never returns — a trap inside the host leaves the host frame open, and
    /// the next cost would land on it. If the last event is not a `HostCall` the fuel is held for
    /// the next step rather than dropped.
    pub fn charge_wasm_segment(&mut self, fuel: u64) {
        match self.events.last_mut() {
            Some(event) if event.event_type == EventType::HostCall => {
                event.cpu_cost = add_flagged(event.cpu_cost, fuel, &mut self.saturated.cpu);
            }
            _ => {
                self.pending_segment_fuel =
                    add_flagged(self.pending_segment_fuel, fuel, &mut self.saturated.cpu);
            }
        }
    }

    /// Take the fuel [`charge_wasm_segment`] is holding, leaving nothing behind.
    ///
    /// [`charge_wasm_segment`]: ExecutionTracer::charge_wasm_segment
    pub fn take_wasm_segment(&mut self) -> u64 {
        std::mem::take(&mut self.pending_segment_fuel)
    }

    /// Charge the run's last wasm segment — the fuel spent after the final host binding, or the
    /// whole call for a contract that never reaches one — together with everything still held
    /// below the sampling threshold, to the frame the call's `Return` closes (#253).
    ///
    /// `invoke_function` calls this once the engine has handed control back, which is after the
    /// `ReturningFromWasm` hook has already recorded that `Return`, so the cost is added to the
    /// event rather than pushed after it: a step after the outer frame has closed would open a
    /// second, unrelated root in the aggregated tree. If no `Return` was recorded the cost becomes
    /// a `Step` of its own instead of being dropped.
    pub fn close_wasm_segment(&mut self, fuel: u64) {
        let held = self.take_wasm_segment();
        let mut cpu = add_flagged(fuel, held, &mut self.saturated.cpu);
        cpu = add_flagged(cpu, self.current_step_cost, &mut self.saturated.cpu);
        let mem = self.current_mem_cost;
        self.current_step_cost = 0;
        self.current_mem_cost = 0;
        if cpu == 0 && mem == 0 {
            return;
        }
        match self.events.last_mut() {
            Some(event) if event.event_type == EventType::Return => {
                event.cpu_cost = add_flagged(event.cpu_cost, cpu, &mut self.saturated.cpu);
                event.mem_cost = add_flagged(event.mem_cost, mem, &mut self.saturated.memory);
            }
            _ => self.events.push(TraceEvent {
                pc: 0,
                event_type: EventType::Step,
                cpu_cost: cpu,
                mem_cost: mem,
            }),
        }
    }

    /// Account for one executed instruction, emitting a `Step` event once enough cost
    /// has accumulated to cross the sample threshold.
    ///
    /// Costs are carried forward between calls rather than dropped, so the sum of all
    /// emitted `cpu_cost` values equals the total cost passed in (minus whatever is
    /// still below threshold in the buffer at the end of the run). Saturation, not
    /// wrapping, is deliberate: a contract that racks up absurd counters should show a
    /// huge sampled cost, not silently roll over to a small one.
    ///
    /// Returns `Err` after the instruction ceiling is passed, which the caller should
    /// treat as a halt signal — the trace up to that point is still valid and readable
    /// via [`flush_trace`].
    ///
    /// [`flush_trace`]: ExecutionTracer::flush_trace
    pub fn record_step(
        &mut self,
        pc: usize,
        cpu_cost: u64,
        mem_cost: u64,
    ) -> Result<(), &'static str> {
        trace!(
            "Stepping at PC: {}, cpu: {}, mem: {}",
            pc, cpu_cost, mem_cost
        );
        self.instruction_count = self.instruction_count.saturating_add(1);
        if self.instruction_count > self.instruction_ceiling {
            debug!("Instruction ceiling exceeded at PC: {}", pc);
            return Err("Instruction ceiling exceeded");
        }

        self.current_step_cost =
            add_flagged(self.current_step_cost, cpu_cost, &mut self.saturated.cpu);
        self.current_mem_cost =
            add_flagged(self.current_mem_cost, mem_cost, &mut self.saturated.memory);
        if self.current_step_cost >= self.sample_rate {
            self.events.push(TraceEvent {
                pc,
                event_type: EventType::Step,
                cpu_cost: self.current_step_cost,
                mem_cost: self.current_mem_cost,
            });
            self.current_step_cost = 0;
            self.current_mem_cost = 0;
        }
        Ok(())
    }

    /// Record entry into a WASM function. Emitted unconditionally: boundaries are the
    /// spine of the call tree the aggregator later rebuilds, so sampling them would
    /// lose frames entirely.
    pub fn record_call(&mut self, pc: usize, cpu_cost: u64, mem_cost: u64) {
        debug!("WASM Call at PC: {}", pc);
        self.events.push(TraceEvent {
            pc,
            event_type: EventType::Call,
            cpu_cost,
            mem_cost,
        });
    }

    /// Record exit from a WASM function, pairing with the nearest [`record_call`].
    ///
    /// [`record_call`]: ExecutionTracer::record_call
    pub fn record_return(&mut self, pc: usize, cpu_cost: u64, mem_cost: u64) {
        debug!("WASM Return at PC: {}", pc);
        self.events.push(TraceEvent {
            pc,
            event_type: EventType::Return,
            cpu_cost,
            mem_cost,
        });
    }

    /// Note that execution is entering the Soroban host, and snapshot the budget.
    ///
    /// The event is recorded with zero cost; the host binding then adds the wasm fuel spent before
    /// the call (see [`charge_wasm_segment`]), which the aggregator charges to the calling frame. The
    /// host budget is cumulative, so the cost of the host call itself is only knowable on return, as the delta from this snapshot in
    /// [`record_host_return`]. Missing this snapshot would attribute every host call
    /// since the start of the run to whichever function returns last.
    ///
    /// Budget reads are `unwrap_or(0)` — a host that cannot report its budget should
    /// degrade into an uncosted trace, not abort the run being profiled.
    ///
    /// [`record_host_return`]: ExecutionTracer::record_host_return
    /// [`charge_wasm_segment`]: ExecutionTracer::charge_wasm_segment
    pub fn record_host_call(&mut self, pc: usize, host: &Host) {
        debug!("Host Call at PC: {}", pc);
        let budget = host.as_budget();
        self.host_snapshots.push((
            budget.get_cpu_insns_consumed().unwrap_or(0),
            budget.get_mem_bytes_consumed().unwrap_or(0),
        ));

        self.events.push(TraceEvent {
            pc,
            event_type: EventType::HostCall,
            cpu_cost: 0,
            mem_cost: 0,
        });
    }

    /// Close the host frame opened by [`record_host_call`], charging it the budget it
    /// consumed while we were inside.
    ///
    /// Only the most recent snapshot is kept, which assumes host calls do not nest. If
    /// a host function were to re-enter WASM, the inner return would overwrite the
    /// outer snapshot and the outer cost would be reported against the wrong frame.
    ///
    /// [`record_host_call`]: ExecutionTracer::record_host_call
    pub fn record_host_return(&mut self, pc: usize, host: &Host) {
        debug!("Host Return at PC: {}", pc);
        let budget = host.as_budget();
        let current_cpu = budget.get_cpu_insns_consumed().unwrap_or(0);
        let current_mem = budget.get_mem_bytes_consumed().unwrap_or(0);

        let (snapshot_cpu, snapshot_mem) = self.host_snapshots.pop().unwrap_or((0, 0));
        let diff_cpu = current_cpu.saturating_sub(snapshot_cpu);
        let diff_mem = current_mem.saturating_sub(snapshot_mem);

        self.events.push(TraceEvent {
            pc,
            event_type: EventType::HostReturn,
            cpu_cost: diff_cpu,
            mem_cost: diff_mem,
        });
    }

    /// Hand the accumulated events over to the next pipeline stage, leaving the tracer
    /// empty.
    ///
    /// Use this when the trace is consumed; it avoids copying what can be up to 100M
    /// events. [`trace`] is the non-destructive alternative for inspection and tests.
    ///
    /// [`trace`]: ExecutionTracer::trace
    pub fn flush_trace(&mut self) -> Vec<TraceEvent> {
        std::mem::take(&mut self.events)
    }

    /// Return a copy of the events recorded so far, keeping them in the buffer.
    ///
    /// Despite the name, this does not drive execution: the run is already being traced
    /// by the engine hooks installed in [`invoke_function`], and this only reads what
    /// they have collected.
    ///
    /// [`invoke_function`]: crate::tracer::invoke_function
    pub fn trace(&mut self) -> Vec<TraceEvent> {
        self.events.clone()
    }
}

/// Read a contract's WASM from disk, rejecting anything that is not a WASM module.
///
/// The four-byte magic check fails fast with a clear error; otherwise `wasmi` would
/// surface a confusing parse failure on whatever file the user pointed us at.
pub fn load_wasm_file(path: &str) -> std::io::Result<Vec<u8>> {
    info!("Loading WASM file from {}", path);
    const MAX_WASM_BYTES: u64 = 10 * 1024 * 1024;
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > MAX_WASM_BYTES {
        error!("WASM file too large: {} bytes", metadata.len());
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "WASM file exceeds 10 MiB limit",
        ));
    }
    let bytes = std::fs::read(path)?;
    if bytes.len() < 4 || &bytes[0..4] != b"\0asm" {
        debug!("Invalid WASM signature for file: {}", path);
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Invalid WASM signature",
        ));
    }
    Ok(bytes)
}

/// Build a `wasmi` engine with fuel metering enabled.
///
/// Fuel is what makes costing possible at all: with `consume_fuel` off, the engine
/// runs without counting instructions and there is nothing to attribute to a frame.
///
/// Compilation is eager (#252, #253). `wasmi`'s default translates each function on its first
/// call and charges the store's fuel for it — 7 units per byte of body, measured as 1,071 of the
/// 3,573 units `dwarf_probe.wasm`'s `caller_of_heavy` spent on its first call against 2,502 on
/// every later one — so the run's budget and the first segment's cost would both include the
/// engine compiling the contract. Translated up front, at `Module::new`, before any store has
/// fuel, every unit a run spends is the contract executing.
pub fn setup_engine() -> wasmi::Engine {
    let mut config = wasmi::Config::default();
    config.consume_fuel(true);
    config.compilation_mode(wasmi::CompilationMode::Eager);
    config.allow_start_fn(false);
    config.set_max_stack_height(512 * 1024);
    wasmi::Engine::new(&config)
}

/// Compile WASM bytes into a `wasmi` module ready for instantiation.
///
/// Validation happens here, so a malformed but magic-numbered file fails at this step
/// rather than mid-trace.
pub fn parse_module(
    engine: &wasmi::Engine,
    wasm_bytes: &[u8],
) -> Result<wasmi::Module, wasmi::Error> {
    wasmi::Module::new(engine, wasm_bytes)
}

/// Provide a host for traces that never touch chain state.
///
/// A default `Host` carries its own budget, which is what [`record_host_call`] and
/// [`record_host_return`] read; profiling pure-computation contracts therefore needs
/// no ledger setup.
///
/// [`record_host_call`]: ExecutionTracer::record_host_call
/// [`record_host_return`]: ExecutionTracer::record_host_return
pub fn setup_mock_env() -> Host {
    Host::default()
}

/// The `wasmi` store state the profiler needs reachable from inside engine callbacks.
pub struct ProfilerState {
    pub tracer: ExecutionTracer,
    pub host: Host,
    /// The engine's remaining fuel at the latest segment boundary (#253).
    ///
    /// [`invoke_function`] writes it when the traced call starts, every host binding reads the
    /// meter, charges `last_fuel - now` to the wasm that ran since, and writes `now` back, and
    /// `invoke_function` charges the remainder when the call ends. Consecutive readings therefore
    /// differ by exactly the fuel the engine charged for the wasm between them, which is the cost
    /// the call hook — handed no fuel — could never see. Whatever a constructor puts here is
    /// overwritten before it is read.
    ///
    /// [`invoke_function`]: crate::tracer::invoke_function
    pub last_fuel: u64,
}

/// Instantiate a module against the real Soroban host and run its start function.
///
/// The linker comes from [`link_soroban_host`](crate::host::link_soroban_host), so a contract that
/// imports `vec_new` or `obj_from_u64` instantiates and runs the real host implementation while it
/// does. What the host itself cannot serve — ledger state, contract-to-contract calls — traps from
/// inside the run rather than failing here; see the module documentation on `soroban_cost_profiler::host`.
#[tracing::instrument(skip(engine, store, module))]
pub fn instantiate_module(
    engine: &wasmi::Engine,
    store: &mut wasmi::Store<ProfilerState>,
    module: &wasmi::Module,
) -> Result<wasmi::Instance, wasmi::Error> {
    info!("Instantiating WASM module");
    let linker = crate::host::link_soroban_host(engine)?;
    linker.instantiate_and_start(store, module)
}

/// Run an exported function while recording the boundaries it crosses.
///
/// A call hook is installed on the store before the call, and `wasmi` runs it at the
/// boundaries it actually sees: one `CallingWasm`/`ReturningFromWasm` pair for the call this
/// function starts, plus a `CallingHost`/`ReturningFromHost` pair for every host function the
/// contract invokes. Results are written into `results`, which the caller must size to the
/// function's return arity.
///
/// Three consequences, all traceable to what `wasmi` 2.0 exposes to a call hook:
///
/// * **WASM-to-WASM calls are invisible.** The engine fires the WASM half of the hook only
///   where a host-initiated call enters it, not for calls made from inside running wasm. A
///   contract that calls five helpers still produces exactly one `Call` and one `Return`
///   event, so the trace names the entry point but not the call tree beneath it — which is
///   why [`ProfileAggregator::aggregate`] cannot be written against these events alone.
///   `only_the_outer_invocation_is_recorded_as_a_boundary` in `tests/meter_probe.rs` pins
///   this, and says what to change rather than delete when a per-call hook exists.
/// * Every event is recorded at `pc = 0`. A call hook is given no program counter — `wasmi` 2.0's
///   only execution hook passes the hook *variant* and nothing else, no callee and no offset — so the
///   cost of a whole call lands on its single boundary. Even an internal instruction pointer would
///   not help: the engine re-encodes wasm bytecode into its own instruction stream during
///   translation and keeps no table back to the original offsets, so the finest address a tracer
///   could ever be handed is a function body's start. That is the space [`CodeMap`] indexes, and
///   #153 is the translation into it; see [`SourceMapper`] for what real offsets would unlock, and
///   why DWARF alone is not enough.
/// * The hook is handed no fuel either, so wasm cost is read where a `Caller` *is* in scope
///   (#253): at every Soroban host binding (`src/host.rs`), which charges the engine fuel spent
///   since the previous reading onto the `HostCall` it follows, and here, after the call, for the
///   tail. A step is still recorded per boundary — that is what the instruction ceiling counts —
///   and costs nothing of its own: the synthetic unit it used to carry is gone. Wasm cost is in **engine fuel**, the unit
///   Soroban's own `WasmInsnExec` model prices (4 CPU instructions per unit in this host's
///   defaults); host frames keep the budget's own CPU instructions from [`record_host_return`].
///   What remains unresolvable is *where* inside the wasm the fuel went: a contract that never
///   reaches a host binding has one total, charged to its one frame.
///
/// [`ProfileAggregator::aggregate`]: crate::aggregator::ProfileAggregator::aggregate
/// [`CodeMap`]: crate::source_map::CodeMap
/// [`SourceMapper`]: crate::source_map::SourceMapper
/// [`record_host_return`]: ExecutionTracer::record_host_return
#[tracing::instrument(skip(store, instance, params, results))]
pub fn invoke_function(
    store: &mut wasmi::Store<ProfilerState>,
    instance: &wasmi::Instance,
    func_name: &str,
    params: &[wasmi::Val],
    results: &mut [wasmi::Val],
) -> Result<(), wasmi::Error> {
    info!("Invoking function: {}", func_name);

    // Record the boundaries the engine reports: this call's entry and exit, plus each host
    // call in between. Calls the contract makes to its own functions do not reach here.
    store.call_hook(|state: &mut ProfilerState, hook_type| {
        // Remaining fuel is not reachable from inside this callback; the host bindings read it
        // instead and charge it onto the `HostCall` recorded here (#253).
        match hook_type {
            wasmi::CallHook::CallingWasm => {
                state.tracer.record_call(0, 0, 0);
            }
            wasmi::CallHook::ReturningFromWasm => {
                state.tracer.record_return(0, 0, 0);
            }
            wasmi::CallHook::CallingHost => {
                state.tracer.record_host_call(0, &state.host);
            }
            wasmi::CallHook::ReturningFromHost => {
                state.tracer.record_host_return(0, &state.host);
            }
        }
        // One step per boundary, counted by the instruction ceiling. It carries only what a binding
        // could not charge onto its `HostCall` (never, as the hook is written), and after a host
        // call, with the host frame just closed, that lands on the wasm frame that ran it.
        let cost = if matches!(hook_type, wasmi::CallHook::ReturningFromHost) {
            state.tracer.take_wasm_segment()
        } else {
            0
        };
        if let Err(e) = state.tracer.record_step(0, cost, 0) {
            return Err(wasmi::Error::new(e.to_string()));
        }
        Ok(())
    });

    let func = instance.get_func(&mut *store, func_name).ok_or_else(|| {
        debug!("Function '{}' not found", func_name);
        wasmi::Error::new(format!("Function '{}' not found", func_name))
    })?;

    // The first reading. The segment before the first host binding is charged from here, not from
    // the budget handed to `set_fuel`, so whatever instantiation spent stays out of the call.
    // `get_fuel` fails only with metering off, which `setup_engine` never builds; an engine that
    // did would read 0 at both ends and cost the run nothing rather than invent a number.
    let start = store.get_fuel().unwrap_or(0);
    store.data_mut().last_fuel = start;

    let outcome = func.call(&mut *store, params, results);

    // The tail, read whether or not the call trapped. A run stopped by `OutOfFuel` is charged what
    // it actually spent: `wasmi` charges a block before running it and traps without charging when
    // the block costs more than is left, so `now` can be above 0 — and the delta is never negative,
    // because the meter only moves down.
    let now = store.get_fuel().unwrap_or(0);
    let state = store.data_mut();
    let tail = state.last_fuel.saturating_sub(now);
    state.last_fuel = now;
    state.tracer.close_wasm_segment(tail);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_record_step_sampling() {
        let mut tracer = ExecutionTracer::new().with_sample_rate(100);

        let _ = tracer.record_step(1, 50, 10);
        assert!(tracer.events.is_empty());

        let _ = tracer.record_step(2, 60, 20);
        assert_eq!(tracer.events.len(), 1);
        assert_eq!(tracer.events[0].pc, 2);
        assert_eq!(tracer.events[0].cpu_cost, 110);
        assert_eq!(tracer.events[0].mem_cost, 30);
        assert_eq!(tracer.events[0].event_type, EventType::Step);

        let _ = tracer.record_step(3, 40, 0);
        assert_eq!(tracer.events.len(), 1);
    }

    #[test]
    fn test_record_call_and_return() {
        let mut tracer = ExecutionTracer::new().with_sample_rate(100);

        tracer.record_call(1, 10, 5);
        tracer.record_return(2, 20, 10);

        assert_eq!(tracer.events.len(), 2);
        assert_eq!(tracer.events[0].event_type, EventType::Call);
        assert_eq!(tracer.events[0].cpu_cost, 10);
        assert_eq!(tracer.events[0].mem_cost, 5);
        assert_eq!(tracer.events[1].event_type, EventType::Return);
        assert_eq!(tracer.events[1].cpu_cost, 20);
        assert_eq!(tracer.events[1].mem_cost, 10);
    }

    #[test]
    fn test_record_host_call_and_return() {
        let mut tracer = ExecutionTracer::new().with_sample_rate(100);
        let host = setup_mock_env();

        tracer.record_host_call(1, &host);

        let _ = host.as_budget().charge(
            soroban_env_host::xdr::ContractCostType::WasmInsnExec,
            Some(100),
        );

        tracer.record_host_return(2, &host);

        assert_eq!(tracer.events.len(), 2);
        assert_eq!(tracer.events[0].event_type, EventType::HostCall);
        assert_eq!(tracer.events[1].event_type, EventType::HostReturn);
        assert_eq!(tracer.events[1].cpu_cost, 0);
        assert_eq!(tracer.events[1].mem_cost, 0);
    }

    /// #275: the tracer's own accumulators flag a clamp instead of hiding it.
    #[test]
    fn a_saturating_step_accumulator_is_flagged() {
        let mut tracer = ExecutionTracer::new().with_sample_rate(u64::MAX);
        tracer.record_step(0, u64::MAX - 1, 0).unwrap();
        assert!(!tracer.saturation().any(), "one below the top still fits");
        tracer.record_step(0, 5, 0).unwrap();

        assert!(tracer.saturation().cpu);
        assert_eq!(tracer.events.len(), 1, "the clamped total is still emitted");
        assert_eq!(tracer.events[0].cpu_cost, u64::MAX);
    }

    #[test]
    fn a_clean_trace_flags_nothing_and_warns_about_nothing() {
        let mut tracer = ExecutionTracer::new().with_sample_rate(10);
        tracer.record_call(0, 0, 0);
        tracer.record_step(0, 40, 3).unwrap();
        tracer.charge_wasm_segment(7);
        tracer.record_return(0, 0, 0);
        tracer.close_wasm_segment(2);

        assert_eq!(tracer.saturation(), Saturation::default());
        assert_eq!(tracer.saturation().warning(), None);
    }

    /// The warning is one line, starts nowhere near a `warning:` of its own (the caller adds that),
    /// and names every affected metric so the reader knows which figures are floors.
    #[test]
    fn the_saturation_warning_is_one_line_naming_each_metric() {
        let both = Saturation {
            cpu: true,
            memory: true,
            ..Saturation::default()
        };
        let warning = both.warning().expect("two metrics saturated");
        assert!(!warning.contains('\n'), "{warning}");
        assert!(
            warning.contains("cpu, memory figures are a floor"),
            "{warning}"
        );
        assert!(warning.contains(&u64::MAX.to_string()), "{warning}");
        assert!(!warning.starts_with("warning:"), "{warning}");
    }

    /// The tail lands on the `Return` the call recorded, together with what sampling still held,
    /// so a run's whole cost survives a sample rate it never reached (#253).
    #[test]
    fn the_last_segment_and_the_held_remainder_land_on_the_closing_return() {
        let mut tracer = ExecutionTracer::new().with_sample_rate(1000);
        tracer.record_call(0, 0, 0);
        tracer.record_step(0, 30, 0).unwrap();
        tracer.record_return(0, 0, 0);
        tracer.close_wasm_segment(12);

        assert_eq!(tracer.events.len(), 2, "{:?}", tracer.events);
        assert_eq!(tracer.events[1].event_type, EventType::Return);
        assert_eq!(tracer.events[1].cpu_cost, 42);
    }

    /// A segment measured at a host binding goes onto the `HostCall` just recorded, so it is
    /// charged to the calling frame even if the host call never returns (#253).
    #[test]
    fn a_host_binding_segment_lands_on_the_host_call_it_follows() {
        let host = setup_mock_env();
        let mut tracer = ExecutionTracer::new();
        tracer.record_call(0, 0, 0);
        tracer.record_host_call(0, &host);
        tracer.charge_wasm_segment(9);

        assert_eq!(tracer.events[1].event_type, EventType::HostCall);
        assert_eq!(tracer.events[1].cpu_cost, 9);
        assert_eq!(tracer.take_wasm_segment(), 0, "nothing was left to hold");
    }

    #[test]
    fn test_instruction_ceiling() {
        let mut tracer = ExecutionTracer::new().with_instruction_ceiling(2);
        assert!(tracer.record_step(1, 10, 0).is_ok());
        assert!(tracer.record_step(2, 10, 0).is_ok());
        assert!(tracer.record_step(3, 10, 0).is_err());
    }
}

#[cfg(test)]
mod recursive_tests {
    use super::*;

    #[test]
    fn test_recursive_function_calls() {
        let mut tracer = ExecutionTracer::new().with_sample_rate(100);
        let depth = 1000;

        for i in 0..depth {
            tracer.record_call(i, 5, 2);
        }

        for i in (0..depth).rev() {
            tracer.record_return(i, 5, 2);
        }

        assert_eq!(tracer.events.len(), 2000);
        assert_eq!(tracer.events[0].event_type, EventType::Call);
        assert_eq!(tracer.events[1999].event_type, EventType::Return);
    }
}
