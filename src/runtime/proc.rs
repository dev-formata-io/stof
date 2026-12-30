//
// Copyright 2025 Formata, Inc. All rights reserved.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//

use std::{sync::Arc, time::Duration};
use arcstr::ArcStr;
use colored::Colorize;
use crate::{model::{DataRef, Field, Func, Graph, NodeRef, SId}, parser::source::{self, SrcLoc}, runtime::{instruction::{Instruction, Instructions}, table::SymbolTable, Error, Val, Variable, WakeRef, Waker}};


#[derive(Debug)]
/// Process Result.
pub enum ProcRes {
    Done,
    More,
    Trace(usize),
    Peek(usize),
    Wait(SId),
    SleepFor(Duration),
    Sleep(WakeRef),
    Exit(Option<SId>),
}


/// Default limit on how long a call (process) can run before it fails with `Error::ExecutionTimeout`.
pub const DEFAULT_MAX_EXECUTION_TIME: Duration = Duration::from_secs(120);


#[derive(Clone, Copy, Debug)]
/// A call started by CallIns: what its end puts back (see Func::epilogue). The rest of a call's state is in the
/// process's stacks, as for any call, so nothing about one call is kept for the next.
pub struct CallRecord {
    /// How deep the call stack was before this call (a catch drops the records of calls it unwound).
    pub call_depth: usize,
    pub try_depth: usize,
    pub loop_depth: usize,
    pub scope_depth: usize,
    /// Did the call push `self` (a function marked unself doesn't)?
    pub pushed_self: bool,
}


#[derive(Clone, Debug)]
/// A loop that's running: its tag, where `break` and `continue` go, and how deep the symbol table was when it started
/// (its own scope is the one after), so the loop's code needs no depths of its own (and is the same every time).
pub struct LoopEntry {
    pub tag: ArcStr,
    pub break_tag: ArcStr,
    pub continue_tag: ArcStr,
    pub scope_depth: usize,
}

#[derive(Clone, Debug)]
/// Process Env.
pub struct ProcEnv {
    pub pid: SId,
    pub start_time: Option<web_time::Instant>,
    pub max_execution_time: Option<web_time::Duration>,
    /// Instructions run since the clock was last read (for the time limit, the host's stop, and the time slice). Kept
    /// across turns: with several processes, a turn is shorter than the interval between reads.
    pub since_clock_check: u32,
    /// Heap growth allowed for this process (from the graph's `max_memory`), and how much its finished steps
    /// have grown the heap so far (see `runtime::memory`).
    pub max_memory: Option<usize>,
    pub memory_used: isize,
    /// The heap count when the step running now started (see `runtime::memory::mark`), and how much of what this process
    /// used has been charged to the sealed parts it ran in (see `charge_memory`).
    pub(crate) step_mark: usize,
    pub(crate) memory_charged: isize,
    pub self_stack: Vec<NodeRef>,
    pub max_call_stack_depth: usize,
    pub call_stack: Vec<DataRef>,
    pub new_stack: Vec<NodeRef>,
    pub max_stack_size: usize,
    pub stack: Vec<Variable>,
    pub table: Box<SymbolTable>,
    pub loop_stack: Vec<LoopEntry>,
    pub return_stack: Vec<ArcStr>,
    pub ret_valid_stack: Vec<usize>,
    /// Open try blocks: each catch's tag, and how deep the call stack was when it opened.
    pub try_stack: Vec<(ArcStr, usize)>,
    /// What each call started by CallIns has to put back when it ends (see CallRecord).
    pub call_records: Vec<CallRecord>,
    pub yield_enabled: bool,
    /// When this step hands control back to the runtime (between instructions), however busy the process is: set for
    /// each step by a runtime with a time slice (`Runtime::slice`, the JavaScript host's), so a host can stop a busy
    /// loop. None: the process runs until it's done or waits.
    pub yield_by: Option<web_time::Instant>,

    /// Confined sealed parts this process is running in: the call stack depth each was entered at, its rule, and
    /// what it reaches (see `model::seal::Confine`). Empty unless sealed parts were confined.
    pub confines: Vec<(usize, std::sync::Arc<crate::model::seal::Confine>, std::sync::Arc<crate::model::seal::Reach>)>,

    /// Confinements set aside while a gate runs (a function confined code may call that runs unconfined): the call
    /// stack depth the gate was entered at, and the confinements to restore when it returns.
    pub suspended: Vec<(usize, Vec<(usize, std::sync::Arc<crate::model::seal::Confine>, std::sync::Arc<crate::model::seal::Reach>)>)>,

    /// Steps run while confined, since its time was last checked (kept across a process's slices of the runtime).
    pub confined_steps: u32,
    /// Steps a stopped part still has to unwind in, once code outside it caught the error (its memory isn't checked).
    pub(crate) unwinding: u32,

    // Setting this will put the process into a waiting mode
    pub spawn: Option<Box<Process>>,

    #[cfg(feature = "tokio")]
    pub tokio_runtime: Option<tokio::runtime::Handle>,

    /// Held while the runtime this process runs in lives (the runtime's token). Work a process leaves in the graph
    /// (Ex. a package it's importing, a #[load] function it's running) keeps a weak reference to it, so it's known
    /// to be abandoned once the runtime is gone, even when the process never finished (Ex. a call that timed out).
    pub alive: std::sync::Arc<()>,

    /// Stops the host call this process is part of (see `CallToken`), checked with the clock.
    pub stop: Option<crate::runtime::CallToken>,
}
impl ProcEnv {
    /// The environment for a process this one spawns: its variables (the parent's `using` values stay the parent's
    /// to drop), self, call stack, limits, and confinements, with its own empty stacks. Every field is listed (no
    /// `..`), so a new field has to decide whether a spawned process inherits it. The same as cloning this
    /// environment and clearing the stacks, without copying what would be cleared.
    pub fn spawned(&self, pid: SId) -> Self {
        let mut table = self.table.clone();
        table.disown_using();
        Self {
            pid,
            start_time: self.start_time.clone(),
            max_execution_time: self.max_execution_time.clone(),
            since_clock_check: 0,
            max_memory: self.max_memory,
            memory_used: self.memory_used,
            step_mark: 0,
            memory_charged: self.memory_used,
            self_stack: self.self_stack.clone(),
            max_call_stack_depth: self.max_call_stack_depth,
            call_stack: self.call_stack.clone(),
            new_stack: self.new_stack.clone(),
            max_stack_size: self.max_stack_size,
            stack: Vec::new(),
            table,
            loop_stack: Vec::new(),
            return_stack: Vec::new(),
            ret_valid_stack: Vec::new(),
            try_stack: Vec::new(),
            call_records: Vec::new(),
            yield_enabled: self.yield_enabled,
            yield_by: None,
            confines: self.confines.clone(),
            suspended: self.suspended.clone(),
            confined_steps: self.confined_steps,
            unwinding: 0,
            spawn: None,
            #[cfg(feature = "tokio")]
            tokio_runtime: self.tokio_runtime.clone(),
            alive: self.alive.clone(),
            stop: self.stop.clone(),
        }
    }
}
impl Default for ProcEnv {
    fn default() -> Self {
        Self {
            pid: Default::default(),
            start_time: None,
            max_execution_time: Some(DEFAULT_MAX_EXECUTION_TIME),
            since_clock_check: 0,
            max_memory: Some(crate::runtime::memory::DEFAULT_MAX_MEMORY),
            memory_used: 0,
            step_mark: 0,
            memory_charged: 0,
            self_stack: Default::default(),
            max_call_stack_depth: 10_000,
            call_stack: Default::default(),
            new_stack: Default::default(),
            max_stack_size: 100_000,
            stack: Default::default(),
            table: Default::default(),
            loop_stack: Default::default(),
            return_stack: Default::default(),
            ret_valid_stack: Default::default(),
            try_stack: Default::default(),
            call_records: Vec::new(),
            spawn: None,
            yield_enabled: true,
            yield_by: None,
            confines: Vec::new(),
            suspended: Vec::new(),
            confined_steps: 0,
            unwinding: 0,

            #[cfg(feature = "tokio")]
            tokio_runtime: None,
            alive: Default::default(),
            stop: None,
        }
    }
}
impl ProcEnv {
    // Get the current self ptr.
    pub fn self_ptr(&self) -> NodeRef {
        self.self_stack.last().unwrap().clone()
    }

    // Trace.
    pub fn trace(&self, graph: &Graph) -> String {
        let mut output = format!("\t{} {}", "PID:".dimmed().italic(), self.pid.to_string().bright_green());

        if let Some(path) = self.self_ptr().node_path(graph, true) {
            output.push_str(&format!("\n\t{} {}", "Self:".dimmed().italic(), path.join(".").bright_cyan()));
        }

        let mut callstack = String::default();
        for index in 0..self.call_stack.len() {
            let func = &self.call_stack[index];
            
            let mut func_path = String::default();
            let nodes = func.data_nodes(graph);
            if nodes.len() > 0 {
                for node in nodes {
                    if let Some(path) = node.node_path(graph, true) {
                        func_path = path.join(".");
                        break;
                    }
                }
            }

            if let Some(this) = graph.get_stof_data::<Func>(func) {
                let mut params = String::default();
                let mut first = true;
                for param in this.params.iter() {
                    if first {
                        first = false;
                        params.push_str(&format!("{}: {}", param.name.as_ref(), param.param_type.rt_type_of(graph)));
                    } else {
                        params.push_str(&format!(", {}: {}", param.name.as_ref(), param.param_type.rt_type_of(graph)));
                    }
                }
                let prefix = format!("{index}.");
                let signature = format!("{} {}.{}({params}) -> {};", prefix.dimmed(), func_path.cyan().dimmed(), func.data_name(graph).map(|n| n.as_ref().to_string()).unwrap_or_default().bright_purple(), this.return_type.rt_type_of(graph).as_str().blue());
                callstack.push_str(&format!("\n\t\t{}", signature));
            }
        }
        output.push_str(&format!("\n\t{} {callstack}", "Call-stack:".dimmed().italic()));
        
        output
    }
}


#[derive(Clone, Debug)]
/// A function call in an error stack.
pub struct ErrorFrame {
    pub func: DataRef,
    /// Function path (Ex. "root.config.helper").
    pub path: String,
    /// Statement being executed in this function (debug profiles).
    pub at: Option<SrcLoc>,
    /// Where the function is defined.
    pub def: Option<SrcLoc>,
}
impl ErrorFrame {
    /// " (main.stof:12:5)", " (defined at main.stof:10:1)", or nothing.
    pub fn place(&self) -> String {
        match (&self.at, &self.def) {
            (Some(at), _) => format!(" ({})", at.display()),
            (None, Some(def)) => format!(" (defined at {})", def.display()),
            (None, None) => String::new(),
        }
    }
}


#[derive(Clone, Debug, Default)]
/// Process.
pub struct Process {
    pub env: ProcEnv,
    pub instructions: Instructions,
    pub result: Option<Variable>,
    pub error: Option<Error>,
    pub waiting: Option<SId>,
}
impl From<Instructions> for Process {
    fn from(value: Instructions) -> Self {
        Self {
            instructions: value,
            ..Default::default()
        }
    }
}
impl From<Arc<dyn Instruction>> for Process {
    fn from(value: Arc<dyn Instruction>) -> Self {
        Self {
            instructions: Instructions::from(value),
            ..Default::default()
        }
    }
}
impl Process {
    #[inline(always)]
    /// Progress this process.
    pub(super) fn progress(&mut self, graph: &mut Graph, limit: i32) -> Result<ProcRes, Error> {
        // the graph knows what this process may reach while it runs (see model::seal::Confine)
        if !self.env.confines.is_empty() { graph.confined = self.env.confined(); }
        let res = self.instructions.exec(&mut self.env, graph, limit);
        if !graph.confined.is_empty() { graph.confined = Vec::new(); }
        res
    }

    /// Trace.
    pub fn trace(&self, graph: &Graph, n: usize) -> String {
        let mut output = self.env.trace(graph);
        
        if let Some(waiting) = &self.waiting {
            output.push_str(&format!("\n\t{} {}", "Waiting:".dimmed().italic(), waiting.to_string().bright_green()));
        }

        if let Some(error) = &self.error {
            output.push_str(&format!("\n\t{} {}", "Error:".dimmed().italic(), error.to_string().red()));
        }

        if let Some(result) = &self.result {
            output.push_str(&format!("\n\t{} {}", "Result:".dimmed().italic(), result.read().print(graph).dimmed()));
        }

        output.push_str(&format!("\n\t{}{}", "Executed Instructions:\n".dimmed().italic(), self.instructions.trace_n(n)));

        output
    }

    /// Stack of the function calls at the point of an error, innermost first.
    /// Statement locations come from Base::Src markers (debug profiles); otherwise frames have the location
    /// of the function definition. Only computed on error (the markers are kept as the process runs).
    pub fn error_frames(&self, graph: &Graph) -> Vec<ErrorFrame> {
        // the last marker at each call depth, kept by the runtime as calls start and end
        let markers: &[Option<(u32, u32)>] = if self.instructions.markers.is_empty() { &[None] } else { &self.instructions.markers };

        let calls = &self.env.call_stack;
        // align innermost frames with the innermost markers (in case early history was trimmed)
        let offset = markers.len() as isize - 1 - calls.len() as isize;
        let mut frames = Vec::new();
        for (index, func_ref) in calls.iter().enumerate().rev() {
            let mut path = String::new();
            for node in func_ref.data_nodes(graph) {
                if let Some(node_path) = node.node_path(graph, true) {
                    path = node_path.join(".");
                    break;
                }
            }
            let name = func_ref.data_name(graph).map(|name| name.as_ref().to_string()).unwrap_or_else(|| "<fn>".into());
            if path.is_empty() { path = name; } else { path = format!("{path}.{name}"); }

            let def = graph.get_stof_data::<Func>(func_ref).and_then(|func| func.src.clone());
            let marker_index = index as isize + 1 + offset;
            let at = if marker_index >= 1 && (marker_index as usize) < markers.len() {
                markers[marker_index as usize].map(|(line, col)| SrcLoc { file: def.as_ref().and_then(|def| def.file.clone()), line, col })
            } else {
                None
            };
            frames.push(ErrorFrame { func: func_ref.clone(), path, at, def });
        }
        frames
    }

    /// Readable error report: message, location with the source line (when the file can be read), and stack.
    /// ```text
    /// error: cannot call 'round' on null (the value is null or missing - check the name or path)
    ///   --> main.stof:6:5
    ///    |
    ///  6 |     const r = self.config.rat.round();
    ///    |     ^
    ///   at root.helper (main.stof:6:5)
    ///   at root.main (main.stof:12:5)
    /// ```
    pub fn error_report(&self, graph: &Graph) -> String {
        let Some(error) = &self.error else { return String::new(); };
        let message = match error {
            Error::Thrown(val) => match val {
                Val::Str(message) => message.to_string(),
                val => crate::runtime::error::thrown_message(val).unwrap_or_else(|| format!("error thrown: {}", val.print(graph))),
            },
            error => error.message(),
        };
        let mut out = format!("{} {}", "error:".bold().red(), message.bold());
        if let Some(hint) = self.diagnose(graph) {
            out.push_str(&format!("\n  {} {}", "note:".yellow(), hint));
        }

        let frames = self.error_frames(graph);
        if let Some(loc) = frames.first().and_then(|frame| frame.at.as_ref()) {
            out.push_str(&format!("\n  {} {}", "-->".blue(), loc.display()));
            if let Some(file) = &loc.file {
                if let Ok(text) = std::fs::read_to_string(file.as_str()) {
                    if let Some(line_text) = text.lines().nth(loc.line as usize - 1) {
                        out.push_str(&format!("\n{}", source::code_frame(loc.line as usize, loc.col as usize, line_text).blue()));
                    }
                }
            }
        }
        for frame in &frames {
            out.push_str(&format!("\n  {} {}{}", "at".dimmed(), frame.path.cyan(), frame.place().dimmed()));
        }
        // where an awaited process failed (and the one it awaited, ...)
        let mut cause = self.error.as_ref().map(|error| error.inner());
        while let Some(Error::AwaitError(inner, frames)) = cause {
            if !frames.is_empty() {
                out.push_str(&format!("\n  {}", "in the awaited call:".dimmed()));
                for frame in frames {
                    out.push_str(&format!("\n    {} {}", "at".dimmed(), frame.cyan()));
                }
            }
            cause = Some(inner.inner());
        }

        // Internal details for runtime debugging: STOF_TRACE=1
        if std::env::var("STOF_TRACE").map(|v| v == "1").unwrap_or(false) {
            out.push_str(&format!("\n{}", self.trace(graph, 20)));
        }
        out
    }

    /// Extra help for common mistakes: for a function path that doesn't resolve (Ex. a misspelled field in
    /// "self.config.rat.round()"), say which part of the path is missing.
    pub fn diagnose(&self, graph: &Graph) -> Option<String> {
        let Some(Error::FuncDne(path)) = self.error.as_ref().map(|error| error.inner()) else { return None; };
        if path.contains("::") { return None; }
        let segments: Vec<&str> = path.split('.').collect();
        if segments.len() < 3 { return None; }
        let mut node = match segments[0] {
            "self" => self.env.self_stack.last().cloned()?,
            "super" => self.env.self_stack.last()?.node_parent(graph)?,
            root => graph.find_root_named(root)?,
        };
        let mut prefix = segments[0].to_string();
        for segment in &segments[1..segments.len() - 1] {
            let mut next = None;
            if let Some(field) = Field::direct_field(graph, &node, segment) {
                if let Some(field) = graph.get_stof_data::<Field>(&field) {
                    let val = field.value.read();
                    match val.try_obj() {
                        Some(obj) => next = Some(obj),
                        None => {
                            let what = if val.empty() { "null".to_string() } else { format!("a {} (not an object)", val.spec_type(graph).type_of()) };
                            return Some(format!("'{prefix}.{segment}' is {what}"));
                        },
                    }
                }
            }
            if next.is_none() {
                if let Some(nref) = node.node(graph) {
                    for child in &nref.children {
                        if child.node_name(graph).map(|name| name.as_ref() == *segment).unwrap_or(false) {
                            next = Some(child.clone());
                            break;
                        }
                    }
                }
            }
            match next {
                Some(child) => node = child,
                None => return Some(format!("'{prefix}' has no field '{segment}'")),
            }
            prefix.push('.');
            prefix.push_str(segment);
        }
        Some(format!("'{prefix}' has no function '{}'", segments[segments.len() - 1]))
    }

    /// Plain text call stack for errors returned to a host (JS, Python, Rust): "  at root.main (main.stof:12:5)" lines.
    pub fn error_stack(&self, graph: &Graph) -> String {
        let mut out = String::new();
        if let Some(hint) = self.diagnose(graph) {
            out.push_str(&format!("  note: {hint}"));
        }
        for frame in self.error_frames(graph) {
            if !out.is_empty() { out.push('\n'); }
            out.push_str(&format!("  at {}{}", frame.path, frame.place()));
        }
        out
    }

    /// Peek.
    pub fn peek(&self, graph: &Graph, n: usize) -> String {
        let mut output = self.env.trace(graph);
        
        if let Some(waiting) = &self.waiting {
            output.push_str(&format!("\n\t{} {}", "Waiting:".dimmed().italic(), waiting.to_string().bright_green()));
        }

        if let Some(error) = &self.error {
            output.push_str(&format!("\n\t{} {}", "Error:".dimmed().italic(), error.to_string().red()));
        }

        if let Some(result) = &self.result {
            output.push_str(&format!("\n\t{} {}", "Result:".dimmed().italic(), result.read().print(graph).dimmed()));
        }

        output.push_str(&format!("\n\t{}{}", "Next Instructions:\n".dimmed().italic(), self.instructions.peek_n(n)));

        output
    }

    #[inline]
    /// Create a waker for this process with a wake reference.
    pub(super) fn waker_ref(&self, wref: WakeRef) -> Waker {
        Waker { pid: self.env.pid.clone(), at: None, with: wref }
    }

    #[inline]
    /// Create a waker for this process with a wake time.
    pub(super) fn waker_time(&self, at: Duration) -> Waker {
        Waker { pid: self.env.pid.clone(), at: Some(at), with: Default::default() }
    }
}
