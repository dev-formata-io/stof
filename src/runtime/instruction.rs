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

use std::{any::Any, collections::VecDeque, ops::Deref, sync::Arc};
use arcstr::ArcStr;
use colored::Colorize;
use imbl::Vector;
use serde::{Deserialize, Serialize};
use crate::{model::Graph, runtime::{instructions::{call::{CallEnd, CallIns, CallStep, FuncCall}, empty::{EmptyIns, ValueIns}, fused::LoopBack, list::{NEW_LIST, PUSH_LIST}, Base, ConsumeStack, AWAIT, CALL_RETURN_TAG}, proc::{ProcEnv, ProcRes}, memory, Error, FnRef, Val, Variable}};


#[derive(Debug, Clone, Serialize, Deserialize)]
/// A list of instructions running in a process, with where it's up to: the next instruction is `ins[pc]`.
/// An instruction that expands into more instructions runs them as a new frame on top, and when a frame's last
/// instruction has run, the frame under it carries on. Frames share their list (`Arc`), so starting one never copies
/// instructions.
pub struct Frame {
    pub ins: Arc<Vec<Arc<dyn Instruction>>>,
    pub pc: usize,

    /// Jumps this frame has made within itself (from a position to a tag: where it went), so a loop going back to
    /// its top or an if skipping its body finds the place once, not on every iteration. A frame's instructions never
    /// change, so these stay right.
    #[serde(skip)]
    jumps: Vec<(usize, ArcStr, usize)>,

    /// Where each tag is in these instructions, when the list has one made (a function's body, which every call
    /// runs): a jump finds its place there, not by looking through the list.
    #[serde(skip)]
    tags: Option<Arc<TagIndex>>,
}
impl Frame {
    #[inline(always)]
    fn new(ins: Vec<Arc<dyn Instruction>>) -> Self {
        Self::shared(Arc::new(flatten(ins)))
    }

    #[inline(always)]
    fn shared(ins: Arc<Vec<Arc<dyn Instruction>>>) -> Self {
        Self { ins, pc: 0, jumps: Vec::new(), tags: None }
    }

    #[inline(always)]
    fn indexed(ins: Arc<Vec<Arc<dyn Instruction>>>, tags: Option<Arc<TagIndex>>) -> Self {
        Self { ins, pc: 0, jumps: Vec::new(), tags }
    }

    /// Jump from the current position to a tag in this frame (after it when forward, else before), remembering where
    /// it was. Returns whether the frame has it there.
    fn jump(&mut self, tag: &ArcStr, forward: bool) -> bool {
        if forward && tag == &CALL_RETURN_TAG {
            // a return: its tag is only ever first in a call's epilogue (see Func::epilogue), so the frames over that
            // one (the body, and what it was running) have no need of a search
            if self.pc == 0 && self.ins.first().is_some_and(|ins| is_tag(ins, tag)) {
                self.pc = 1;
                return true;
            }
            return false;
        }
        let from = self.pc;
        if let Some(tags) = &self.tags {
            // the same places a look through the list finds: the first at or after `from`, or the last before it
            let Some(at) = tags.get(tag) else { return false; };
            let found = if forward {
                at.get(at.partition_point(|index| *index < from)).copied()
            } else {
                let before = at.partition_point(|index| *index < from.min(self.ins.len()));
                if before > 0 { Some(at[before - 1]) } else { None }
            };
            return match found {
                Some(index) => { self.pc = index + 1; true },
                None => false,
            };
        }
        for (at, to_tag, to) in &self.jumps {
            if *at == from && to_tag == tag {
                self.pc = *to;
                return true;
            }
        }
        let found = if forward { self.tag_after(tag, from) } else { self.tag_before(tag, from) };
        match found {
            Some(index) => {
                if self.jumps.len() < 16 { self.jumps.push((from, tag.clone(), index + 1)); }
                self.pc = index + 1;
                true
            },
            None => false,
        }
    }

    #[inline(always)]
    fn done(&self) -> bool {
        self.pc >= self.ins.len()
    }

    /// Where this tag is in the frame, at or after `from` (Ex. a break's tag after the loop's body).
    fn tag_after(&self, tag: &ArcStr, from: usize) -> Option<usize> {
        let from = from.min(self.ins.len());
        self.ins[from..].iter().position(|ins| is_tag(ins, tag)).map(|index| from + index)
    }

    /// Where this tag is in the frame, before `to` (Ex. a loop's top, behind the instruction that loops back).
    fn tag_before(&self, tag: &ArcStr, to: usize) -> Option<usize> {
        self.ins[..to.min(self.ins.len())].iter().rposition(|ins| is_tag(ins, tag))
    }
}

/// Where each tag is in a list of instructions (each position, in order): see Frame.
pub type TagIndex = rustc_hash::FxHashMap<ArcStr, Vec<usize>>;

/// The tags in a list of instructions, and where they are.
pub fn tag_index(ins: &[Arc<dyn Instruction>]) -> TagIndex {
    let mut tags = TagIndex::default();
    for (index, ins) in ins.iter().enumerate() {
        if let InsKind::Base(Base::Tag(tag)) = ins.kind() {
            tags.entry(tag.clone()).or_default().push(index);
        }
    }
    tags
}

#[inline(always)]
fn is_tag(ins: &Arc<dyn Instruction>, tag: &ArcStr) -> bool {
    matches!(ins.kind(), InsKind::Base(Base::Tag(tagged)) if tagged == tag)
}


#[derive(Debug, Clone, Serialize, Deserialize, Default)]
/// Instructions: a list to build (an instruction's expansion, a function's body), and how a process runs them.
///
/// While building, `instructions` is the list. A process runs `frames`, a stack of lists that each know where they're
/// up to (see Frame), so running an instruction never moves the ones around it, a loop goes back by moving its
/// frame's position, and a jump (break, continue, return, a caught error) moves forward to its tag, leaving the frames
/// that don't have it. Instructions added to a process (`push`, `append`) run after everything it has left.
pub struct Instructions {
    /// Instructions not yet in a frame: what's being built, or what a process starts with.
    pub instructions: VecDeque<Arc<dyn Instruction>>,

    /// What a process is running, innermost (running now) last.
    pub frames: Vec<Frame>,

    /// The first instruction this process ran that didn't expand into others: the test and main reporters name the
    /// function that finished from it (the function's literal).
    pub entry: Option<Arc<dyn Instruction>>,

    /// Source locations for error frames, one per call depth: the last statement marker (`Base::Src`) at each.
    pub markers: Vec<Option<(u32, u32)>>,
}
impl From<Arc<dyn Instruction>> for Instructions {
    fn from(value: Arc<dyn Instruction>) -> Self {
        Self {
            instructions: VecDeque::from([value]),
            ..Default::default()
        }
    }
}
impl From<Vector<Arc<dyn Instruction>>> for Instructions {
    fn from(value: Vector<Arc<dyn Instruction>>) -> Self {
        Self {
            instructions: value.into_iter().collect(),
            ..Default::default()
        }
    }
}
impl Instructions {
    #[inline(always)]
    /// Create a new Instructions.
    pub fn new(instructions: Vector<Arc<dyn Instruction>>) -> Self {
        Self { instructions: instructions.into_iter().collect(), ..Default::default() }
    }

    #[inline]
    /// Instructions with room for `capacity` (an expansion that knows its size grows its list once).
    pub fn with_capacity(capacity: usize) -> Self {
        Self { instructions: VecDeque::with_capacity(capacity), ..Default::default() }
    }

    #[inline]
    /// Clear these instructions.
    pub fn clear(&mut self) {
        self.instructions.clear();
        self.frames.clear();
    }

    #[inline(always)]
    /// Are there more instructions to process?
    pub fn more(&self) -> bool {
        !self.instructions.is_empty() || self.frames.iter().any(|frame| !frame.done())
    }

    #[inline(always)]
    /// Instructions added since the process last ran go under its frames: they run after everything it has left.
    fn take_pending(&mut self) {
        if !self.instructions.is_empty() {
            let pending = Frame::new(std::mem::take(&mut self.instructions).into());
            self.frames.insert(0, pending);
        }
    }

    #[inline]
    /// Run these instructions next, before anything the process has left (Ex. an error to raise where it waited).
    pub fn push_next(&mut self, instructions: Vec<Arc<dyn Instruction>>) {
        if !instructions.is_empty() {
            self.frames.push(Frame::new(instructions));
        }
    }

    /// Trace out the last N instructions that were executed (the ones before each frame's position, innermost first).
    pub fn trace_n(&self, n: usize) -> String {
        let mut ins = VecDeque::new();
        'frames: for frame in self.frames.iter().rev() {
            for exec in frame.ins[..frame.pc.min(frame.ins.len())].iter().rev() {
                if ins.len() >= n { break 'frames; }
                ins.push_front(exec.clone());
            }
        }
        Self::list(ins)
    }

    /// Trace out the next N instructions that are going to be executed.
    pub fn peek_n(&self, n: usize) -> String {
        let mut ins = VecDeque::new();
        'frames: for frame in self.frames.iter().rev() {
            for next in frame.ins[frame.pc.min(frame.ins.len())..].iter() {
                if ins.len() >= n { break 'frames; }
                ins.push_back(next.clone());
            }
        }
        for next in self.instructions.iter() {
            if ins.len() >= n { break; }
            ins.push_back(next.clone());
        }
        Self::list(ins)
    }

    fn list(ins: VecDeque<Arc<dyn Instruction>>) -> String {
        let mut output = String::default();
        for i in 0..ins.len() {
            let inner = format!("{i}: {:?}", &ins[i]);
            if i == 0 {
                output.push_str(&format!("\t\t{}", inner.dimmed()));
            } else {
                output.push_str(&format!("\n\t\t{}", inner.dimmed()));
            }
        }
        output
    }

    /// Go back to a tag: the next instruction is the one right after it. Looks in the running frame (before its
    /// position), then in the frames under it, leaving the ones above. Returns whether it found the tag (if not,
    /// nothing changes).
    pub fn back_to(&mut self, tag: &ArcStr) -> bool {
        for depth in (0..self.frames.len()).rev() {
            if self.frames[depth].jump(tag, false) {
                self.frames.truncate(depth + 1);
                return true;
            }
        }
        false
    }

    /// Go forward to a tag: the next instruction is the one right after it. Looks in the running frame (after its
    /// position), then in the frames under it, leaving the ones it passes. If no frame has it, nothing is left to run.
    pub fn forward_to(&mut self, tag: &ArcStr) {
        self.take_pending();
        while let Some(frame) = self.frames.last_mut() {
            if frame.jump(tag, true) { return; }
            self.frames.pop();
        }
    }

    #[inline]
    /// Execute one instruction, in order.
    /// This will pop the first instruction, leaving the next ready to be consumed later.
    pub fn exec(&mut self, env: &mut ProcEnv, graph: &mut Graph, limit: i32) -> Result<ProcRes, Error> {
        // each step is measured on the thread that runs it, and added to what the process has used so far
        let mark = memory::mark();
        let res = self.exec_step(env, graph, limit, mark);
        env.memory_used += memory::since(mark);
        res
    }

    #[inline]
    fn exec_step(&mut self, env: &mut ProcEnv, graph: &mut Graph, mut limit: i32, memory_mark: usize) -> Result<ProcRes, Error> {
        if env.start_time.is_none() {
            env.start_time = Some(web_time::Instant::now());
        }
        self.take_pending();
        if self.markers.is_empty() { self.markers.push(None); }
        let keep_count = limit > 0;
        let mut confined_late = false; // a confined part ran past its own time (an error code outside it can catch)
        'exec_loop: loop {
            if keep_count {
                if limit <= 0 {
                    if self.more() {
                        return Ok(ProcRes::More);
                    } else {
                        return Ok(ProcRes::Done);
                    }
                }
                limit -= 1;
            }

            // enforce max execution time (reading the clock every instruction was a measurable cost: check every 256,
            // counted on the process, so turns shorter than that, with several processes running, are still checked)
            env.since_clock_check += 1;
            if env.since_clock_check >= 256 {
                env.since_clock_check = 0;
                if env.stop.as_ref().is_some_and(|stop| stop.stopped()) {
                    return Ok(ProcRes::Exit(None)); // the host stopped this call (the runtime ends the rest)
                }
                if env.yield_by.is_some_and(|by| web_time::Instant::now() >= by) {
                    // the runtime's time slice is up: back to it (the host gets a turn), as when a limit runs out
                    return Ok(if self.more() { ProcRes::More } else { ProcRes::Done });
                }
                if let Some(max) = &env.max_execution_time {
                    if let Some(start) = &env.start_time {
                        if &start.elapsed() > max {
                            return Err(Error::ExecutionTimeout);
                        }
                    }
                }
            }

            // enforce the memory budget (a thread-local read; no growth is seen without the counting allocator)
            if let Some(max) = env.max_memory {
                if env.memory_used + memory::since(memory_mark) > max as isize {
                    return Err(Error::MemoryLimit(max));
                }
            }

            // enforce max stack sizes
            if env.stack.len() > env.max_stack_size {
                return Err(Error::StackOverflow);
            }
            if env.call_stack.len() > env.max_call_stack_depth {
                return Err(Error::CallStackOverflow);
            }

            if !graph.confined.is_empty() {
                // confined code runs only while it's called: a process its code spawned ends (with no value, so
                // anything awaiting it carries on) once the part has been left
                if graph.confined.iter().any(|reach| reach.has_ended()) {
                    self.clear();
                    for val in env.table.take_all_using() {
                        match val {
                            Val::Obj(nref) => { graph.remove_node(&nref, true); },
                            Val::Fn(FnRef { dref, .. }) | Val::Data(dref) => { graph.remove_data(&dref, None); },
                            _ => {}
                        }
                    }
                    env.stack.clear();
                    env.stack.push(Variable::val(Val::Null));
                    return Ok(ProcRes::Done);
                }
                // a confined part's own time limit (sealed with `time`), from when it was entered, on a clock that
                // counts only its own steps (a gate's steps can't hide it): it fails the next instruction, and only
                // code outside the part can catch it (see below)
                env.confined_steps += 1;
                if env.confined_steps >= 64 {
                    env.confined_steps = 0;
                    if graph.confined.iter().any(|reach| reach.out_of_time()) { confined_late = true; }
                }
            }

            // the next instruction: the running frame's, or (when it's done) the one under it
            let next = loop {
                let Some(frame) = self.frames.last_mut() else { break None; };
                if let Some(ins) = frame.ins.get(frame.pc) {
                    frame.pc += 1;
                    break Some(ins.clone());
                }
                self.frames.pop();
            };
            if let Some(ins) = next {
                // the process's first instruction, unless it expands (then it's the first of those)
                let entry_now = self.entry.is_none();
                if entry_now {
                    // a call's start names the function as its literal would (the reporters read a function literal)
                    self.entry = Some(match ins.kind() {
                        InsKind::Base(Base::EnterCall(func)) => Arc::new(Base::Literal(Val::Fn(func.clone().into()))),
                        InsKind::Call(call) => Arc::new(Base::Literal(Val::Fn(call.func.clone().into()))),
                        _ => ins.clone(),
                    });
                }

                // a call's start (see CallIns): it runs below like any instruction (its errors are caught the same
                // way), then its epilogue and body run as frames, both shared by every call
                let kind = ins.kind();
                let call = match kind { InsKind::Call(call) => Some(call), _ => None };

                // a loop going back to its top (see fused::LoopBack): straight there when this frame's list is the
                // one it knows (the instruction just taken is it), else the way CtrlLoopBack goes
                if let InsKind::LoopBack(back) = kind {
                    let at_top = self.frames.last_mut().is_some_and(|frame| {
                        let here = frame.pc > 0 && frame.ins.get(frame.pc - 1).is_some_and(|this| Arc::ptr_eq(this, &ins));
                        let top = here && back.tag().is_some_and(|tag| frame.ins.get(back.top).is_some_and(|top| is_tag(top, tag)));
                        if top { frame.pc = back.top + 1; }
                        top
                    });
                    if at_top || back.tag().is_some_and(|tag| self.back_to(tag)) {
                        if env.yield_enabled { return Ok(ProcRes::More); }
                        continue 'exec_loop;
                    }
                }
                if call.is_some() { self.markers.push(None); } // an error frame for the call, as EnterCall has

                let mut res = if let InsKind::Base(base) = kind {
                    match base {
                        Base::Run(code) => {
                            // a shared list (Ex. a function's body) runs as a frame of its own, without copying it
                            if entry_now { self.entry = None; }
                            self.frames.push(Frame::shared(code.clone()));
                            continue 'exec_loop;
                        },
                        // call depths and statement locations, for error frames (they run as usual below)
                        Base::PushCall | Base::EnterCall(_) => self.markers.push(None),
                        Base::PopCall | Base::ExitCall => { if self.markers.len() > 1 { self.markers.pop(); } },
                        Base::PopCallUntilDepth(depth) => self.markers.truncate(depth + 1),
                        Base::Src(line, col) => {
                            // a statement's location, kept for error frames: nothing else to run
                            if let Some(last) = self.markers.last_mut() { *last = Some((*line, *col)); }
                            if !confined_late { continue 'exec_loop; }
                        },
                        // only marks a place (see Frame::jump)
                        Base::Tag(_) => if !confined_late { continue 'exec_loop; },
                        Base::CtrlTrace(n) => {
                            return Ok(ProcRes::Trace(*n));
                        },
                        Base::CtrlPeek(n) => {
                            return Ok(ProcRes::Peek(*n));
                        },
                        Base::CtrlExit => {
                            if let Some(promise) = env.stack.pop() {
                                if let Some((pid, _)) = promise.try_promise() {
                                    return Ok(ProcRes::Exit(Some(pid)));
                                } else {
                                    env.stack.push(promise);
                                }
                            }
                            return Ok(ProcRes::Exit(None));
                        },
                        Base::CtrlAwait => {
                            if let Some(promise) = env.stack.pop() {
                                if let Some((pid, cast_type)) = promise.try_promise() {
                                    if !cast_type.empty() {
                                        // Special instruction to cast the awaited value when we return to this process
                                        self.push_next(vec![Arc::new(Base::CtrlAwaitCast(cast_type))]);
                                    }
                                    return Ok(ProcRes::Wait(pid.clone()));
                                } else if promise.read().list() || promise.read().set() {
                                    let mut gtg = true;
                                    let mut awaits = Vec::new();

                                    match promise.read().deref() {
                                        Val::List(vals) => {
                                            for val in vals.iter() {
                                                if let Some(_) = val.read().try_promise() {
                                                    awaits.push(Arc::new(Base::Literal(val.read().clone())));
                                                } else {
                                                    gtg = false;
                                                }
                                            }
                                        },
                                        Val::Set(set) => {
                                            for val in set {
                                                if let Some(_) = val.read().try_promise() {
                                                    awaits.push(Arc::new(Base::Literal(val.read().clone())));
                                                } else {
                                                    gtg = false;
                                                }
                                            }
                                        },
                                        _ => {}
                                    }

                                    if gtg {
                                        // the new list sits on top of the stack while each promise is awaited: a process
                                        // that finishes without a value adds null, so every item is there
                                        let with_list = env.stack.len() + 1;
                                        let mut next: Vec<Arc<dyn Instruction>> = Vec::with_capacity(1 + awaits.len() * 4);
                                        next.push(NEW_LIST.clone());
                                        for promise in awaits {
                                            next.push(promise);
                                            next.push(AWAIT.clone());
                                            next.push(Arc::new(Base::EnsureValue(with_list)));
                                            next.push(PUSH_LIST.clone());
                                        }
                                        self.push_next(next);
                                    } else {
                                        env.stack.push(promise); // not a collection of promises
                                    }
                                } else {
                                    env.stack.push(promise); // put it back because not a promise
                                }
                            }
                            // Awaits on anything else are a passthrough operation...
                        },
                        Base::CtrlAwaitCast(cast_type) => {
                            if let Some(mut var) = env.stack.pop() {
                                var.cast(cast_type, graph, Some(env.self_ptr()))?;
                                env.stack.push(var);
                            } else if cast_type.empty() {
                                // nothing to do in this case
                            } else {
                                return Err(Error::CastStackError);
                            }
                            continue 'exec_loop;
                        },
                        Base::Cast(target) => {
                            // a value already of the type (most casts: an argument, a return): nothing changes (an
                            // object's cast can do more than check, so it runs as usual below)
                            if let Some(var) = env.stack.last() {
                                if var.is_type_of(target, graph) { continue 'exec_loop; }
                            }
                        },
                        Base::CtrlSuspend => {
                            // Go to the next processes instructions
                            // Used to spawn new processes as well
                            return Ok(ProcRes::More);
                        },
                        Base::CtrlYield => {
                            // Like suspend, but used for process switching
                            // If multiple processes running or sleeping, go to the next
                            if env.yield_enabled {
                                if self.more() {
                                    return Ok(ProcRes::More);
                                } else {
                                    return Ok(ProcRes::Done);
                                }
                            }
                            continue 'exec_loop;
                        },
                        Base::CtrlSleepFor(dur) => {
                            // Instruct this process to sleep for an amount of time
                            return Ok(ProcRes::SleepFor(dur.clone()));
                        },
                        Base::CtrlSleepRef(wref) => {
                            // Instruct this process to sleep until the wake reference has been set
                            return Ok(ProcRes::Sleep(wref.clone()));
                        },
                        Base::CtrlBackTo(tag) => {
                            self.back_to(tag);
                            continue 'exec_loop;
                        },
                        Base::CtrlForwardTo(tag) => {
                            self.forward_to(tag);
                            continue 'exec_loop;
                        },
                        Base::CtrlFnReturn => {
                            // Go forwards to the current callstack function ID return tag
                            if let Some(last) = env.return_stack.last() {
                                self.forward_to(last);
                                continue 'exec_loop;
                            }
                        },
                        Base::CtrlBreak => {
                            if let Some(entry) = env.loop_stack.last() {
                                let break_tag = entry.break_tag.clone();
                                self.forward_to(&break_tag);
                                continue 'exec_loop;
                            }
                        },
                        Base::CtrlContinue => {
                            if let Some(entry) = env.loop_stack.last() {
                                let continue_tag = entry.continue_tag.clone();
                                self.forward_to(&continue_tag);
                                continue 'exec_loop;
                            }
                        },
                        Base::CtrlLoopBackTo { top_tag, .. } | Base::CtrlLoopBack(top_tag, _) => {
                            // the loop's frame has its test and body after its top tag: go back there, and let other
                            // processes run between iterations (if this process yields)
                            if self.back_to(top_tag) {
                                if env.yield_enabled { return Ok(ProcRes::More); }
                                continue 'exec_loop;
                            }
                            // not in a frame this process is running: the loop goes on from its own expansion below
                        },
                        Base::CtrlJumpTable(table, default, end) => {
                            // Compares the value on the top of the stack and jumps forwards to the associated tag
                            if let Some(var) = env.stack.pop() {
                                if let Some(tag) = table.get(&var.get()) {
                                    self.forward_to(tag);
                                    continue 'exec_loop;
                                } else if let Some(tag) = default {
                                    self.forward_to(tag);
                                    continue 'exec_loop;
                                } else {
                                    self.forward_to(end);
                                    continue 'exec_loop;
                                }
                            } else {
                                return Err(Error::StackError);
                            }
                        },
                        Base::CtrlLoopTest(tag) => {
                            // with nothing on the stack, it runs below (an error code can catch)
                            if let Some(val) = env.stack.pop() {
                                if !val.truthy() { self.forward_to(tag); }
                                continue 'exec_loop;
                            }
                        },
                        Base::CtrlForwardToIfTruthy(tag, consume) => {
                            if let Some(val) = env.stack.pop() {
                                if val.truthy() {
                                    match consume {
                                        ConsumeStack::Dont |
                                        ConsumeStack::IfTrue => {
                                            env.stack.push(val);
                                        },
                                        _ => {}
                                    }
                                    self.forward_to(tag);
                                    continue 'exec_loop;
                                } else {
                                    match consume {
                                        ConsumeStack::Dont |
                                        ConsumeStack::IfFalse => {
                                            env.stack.push(val);
                                        },
                                        _ => {}
                                    }
                                }
                            }
                        },
                        Base::CtrlForwardToIfNotTruthy(tag, consume) => {
                            if let Some(val) = env.stack.pop() {
                                if !val.truthy() {
                                    match consume {
                                        ConsumeStack::Dont |
                                        ConsumeStack::IfTrue => {
                                            env.stack.push(val);
                                        },
                                        _ => {}
                                    }
                                    self.forward_to(tag);
                                    continue 'exec_loop;
                                } else {
                                    match consume {
                                        ConsumeStack::Dont |
                                        ConsumeStack::IfFalse => {
                                            env.stack.push(val);
                                        },
                                        _ => {}
                                    }
                                }
                            }
                        },
                        _ => {}
                    }
                    if confined_late {
                        confined_late = false;
                        Err(Error::Sealed("this sealed part ran past its time limit".into()))
                    } else {
                        ins.exec(env, graph)
                    }
                } else if confined_late {
                    confined_late = false;
                    Err(Error::Sealed("this sealed part ran past its time limit".into()))
                } else if let Some(call) = call {
                    call.enter(env, graph).map(|_| None)
                } else if matches!(kind, InsKind::Other | InsKind::CallEnd(_)) {
                    // any other instruction runs as it is (as below, without going through a call's step)
                    ins.exec(env, graph)
                } else {
                    // a call that runs as a shared list (Ex. a kept call): run as a frame, with no list made for it
                    // (when a seal refused something meanwhile, it goes on below as the list, to fail as any
                    // instruction does)
                    let step = match kind {
                        InsKind::FuncCall(func_call) => func_call.step(env, graph),
                        InsKind::Value(value) => value.step(env, graph),
                        InsKind::Empty(empty) => empty.step(env, graph),
                        _ => ins.exec(env, graph).map(CallStep::Expand),
                    };
                    match step {
                        Ok(CallStep::Shared(code)) if graph.seals.violation.is_none() => {
                            if entry_now { self.entry = None; }
                            self.frames.push(Frame::shared(code));
                            continue 'exec_loop;
                        },
                        Ok(CallStep::Then(code, after)) if graph.seals.violation.is_none() => {
                            if entry_now { self.entry = None; }
                            self.frames.push(Frame::shared(after));
                            self.frames.push(Frame::shared(code));
                            continue 'exec_loop;
                        },
                        step => step.map(|step| match step {
                            CallStep::Expand(replacements) => replacements,
                            CallStep::Shared(code) => Some(Instructions::from(Arc::new(Base::Run(code)) as Arc<dyn Instruction>)),
                            CallStep::Then(code, after) => {
                                let mut instructions = Instructions::from(Arc::new(Base::Run(code)) as Arc<dyn Instruction>);
                                instructions.push(Arc::new(Base::Run(after)));
                                Some(instructions)
                            },
                        }),
                    }
                };
                // a change refused by a seal fails the instruction that made it (catchable; nothing changed); one
                // that failed for another reason has its own error, and the refusal is cleared either way, so it
                // never surfaces in another instruction (or another process)
                if let Some(why) = graph.take_seal_violation() {
                    if res.is_ok() { res = Err(Error::Sealed(why)); }
                }
                match res {
                    Ok(_) if call.is_some() => {
                        let call = call.unwrap();
                        if let Some(epilogue) = &call.epilogue { self.frames.push(Frame::shared(epilogue.clone())); }
                        if let Some(body) = &call.body { self.frames.push(Frame::indexed(body.clone(), call.body_tags.clone())); }
                        // other processes can run before the body starts (if this one yields), as at a call's start
                        if env.yield_enabled { return Ok(ProcRes::More); }
                    },
                    Ok(replacements) => {
                        if replacements.is_none() {
                            // a call that ended here (as its ExitCall would): its error frame ends with it
                            if let InsKind::CallEnd(_) = kind { if self.markers.len() > 1 { self.markers.pop(); } }
                        } else if let Some(dynamic) = replacements {
                            if !dynamic.instructions.is_empty() {
                                // this instruction is replaced by its expansion, which runs next
                                if entry_now { self.entry = None; }
                                // a shared list alone (Ex. a kept call) runs as its own frame, without copying it
                                if dynamic.instructions.len() == 1 {
                                    if let InsKind::Base(Base::Run(code)) = dynamic.instructions[0].kind() {
                                        self.frames.push(Frame::shared(code.clone()));
                                        continue 'exec_loop;
                                    }
                                }
                                self.frames.push(Frame::new(dynamic.instructions.into()));
                            }
                        }
                    },
                    Err(error) => {
                        // a confined part out of time can't catch that (or anything else) itself: only a try opened
                        // outside it (below the call depth it was entered at) catches
                        let floor = if graph.confined.is_empty() { None } else {
                            env.confines.iter().filter(|(_, _, reach)| reach.out_of_time()).map(|(depth, _, _)| *depth).min()
                        };
                        let mut caught = None;
                        while let Some((tag, depth)) = env.try_stack.pop() {
                            if floor.is_some_and(|floor| depth >= floor) { continue; }
                            caught = Some(tag);
                            break;
                        }
                        if let Some(try_tag) = caught {
                            if floor.is_some() {
                                // caught outside a part that's out of time: the catch's first steps unwind out of it,
                                // and they still count as the part's (it's on the call stack until they run), so the
                                // part's clock check must not land on them (a second time-limit error there has no try
                                // left to catch it). Only here: a part that catches its own errors keeps its clock.
                                env.confined_steps = 0;
                                confined_late = false;
                            }
                            self.forward_to(&try_tag);
                            // the readable message under the catch value: `catch (e, message)` takes both, and
                            // `catch (e)` (or code compiled before messages) takes the value on top
                            env.stack.push(Variable::val(Val::Str(error.message().into())));
                            env.stack.push(Variable::val(error.catch_value()));
                            continue 'exec_loop;
                        } else {
                            // uncaught: this process's scopes will never be popped, so drop its `using`
                            // values here (no #[dropped] functions - the process can't run any more)
                            for val in env.table.take_all_using() {
                                match val {
                                    Val::Obj(nref) => { graph.remove_node(&nref, true); },
                                    Val::Fn(FnRef { dref, .. }) | Val::Data(dref) => { graph.remove_data(&dref, None); },
                                    _ => {}
                                }
                            }
                            graph.take_seal_violation(); // a seal that kept one of them isn't this error
                            return Err(error);
                        }
                    },
                }
            } else {
                break;
            }
        }
        if self.more() {
            Ok(ProcRes::More)
        } else {
            Ok(ProcRes::Done)
        }
    }

    #[inline(always)]
    /// Append instructions.
    pub fn append<'a>(&mut self, instructions: impl IntoIterator<Item = &'a Arc<dyn Instruction>>) {
        self.instructions.extend(instructions.into_iter().cloned());
    }

    #[inline(always)]
    /// Push an instruction.
    pub fn push(&mut self, instruction: Arc<dyn Instruction>) {
        self.instructions.push_back(instruction);
    }

    #[inline(always)]
    /// Pop an instruction.
    pub fn pop(&mut self) {
        self.instructions.pop_back();
    }
}


#[typetag::serde]
/// Instruction trait for an operation within the runtime.
pub trait Instruction: InsDynAny + std::fmt::Debug + InsClone + Send + Sync {
    /// Execute this instruction given the process it's running on and the graph.
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error>;

    /// What this instruction always expands into, whatever the process and graph (Ex. a block's statements, or
    /// `a + b` as a, b, add), so a frame can hold those in its place instead of expanding it each time it runs (see
    /// `flatten`). None (the default) for an instruction that runs, or expands depending on what it finds.
    fn expand_static(&self) -> Option<Vec<Arc<dyn Instruction>>> {
        None
    }

    /// What the process loop needs to know about this instruction before it runs it, in one call (Ex. whether it's
    /// a `Base` control instruction): instead of asking for each type in turn. Leave the default (`Other`) for an
    /// instruction of your own.
    fn kind(&self) -> InsKind<'_> {
        InsKind::Other
    }
}

/// An instruction as the process loop sees it (see `Instruction::kind`).
pub enum InsKind<'a> {
    Base(&'a Base),
    Call(&'a CallIns),
    /// A call as written (see FuncCall::step): a call it can run as a shared list runs it as a frame, made nowhere.
    FuncCall(&'a FuncCall),
    /// The end of a call (see CallEnd): when it finishes the call itself, the call's error frame ends with it.
    CallEnd(&'a CallEnd),
    /// An expression's value that may be a call (see ValueIns::step).
    Value(&'a ValueIns),
    /// A statement whose value is dropped, often a call (see EmptyIns::step).
    Empty(&'a EmptyIns),
    /// A loop's way back that knows where its top is (see fused::LoopBack).
    LoopBack(&'a LoopBack),
    Other,
}


/// These instructions, with each one that always expands the same way (`Instruction::expand_static`) replaced by
/// what it expands into, all the way down: the same instructions run in the same order, without expanding as they
/// run. A frame is made from these (a function's body once, and an expansion when it starts).
pub fn flatten(list: impl IntoIterator<Item = Arc<dyn Instruction>>) -> Vec<Arc<dyn Instruction>> {
    let mut list = list.into_iter().collect::<Vec<_>>();
    // nothing to replace (Ex. most expansions, made of instructions that run): the same list, as it is
    let Some((first, inner)) = list.iter().enumerate().find_map(|(index, ins)| ins.expand_static().map(|inner| (index, inner))) else {
        return list;
    };
    let rest = list.split_off(first + 1);
    list.pop(); // the one replaced by `inner`
    let mut out = list;
    out.reserve(inner.len() + rest.len());
    // a stack of lists being walked, not recursion: an expression can nest deeply
    let mut walking: Vec<std::vec::IntoIter<Arc<dyn Instruction>>> = vec![rest.into_iter(), inner.into_iter()];
    while let Some(top) = walking.last_mut() {
        match top.next() {
            Some(ins) => match ins.expand_static() {
                Some(inner) => walking.push(inner.into_iter()),
                None => out.push(ins),
            },
            None => { walking.pop(); },
        }
    }
    out
}


/// Blanket manual upcast to dyn Any for instructions.
pub trait InsDynAny {
    fn as_dyn_any(&self) -> &dyn Any;
    fn as_mut_dyn_any(&mut self) -> &mut dyn Any;
}
impl<T: Instruction + Any> InsDynAny for T {
    fn as_dyn_any(&self) -> &dyn Any {
        self
    }
    fn as_mut_dyn_any(&mut self) -> &mut dyn Any {
        self
    }
}


/// Blanket Clone implementation for any struct that implements Clone + Instruction
pub trait InsClone {
    fn clone_ins(&self) -> Box<dyn Instruction>;
}
impl<T: Instruction + Clone + 'static> InsClone for T {
    fn clone_ins(&self) -> Box<dyn Instruction> {
        Box::new(self.clone())
    }
}
impl Clone for Box<dyn Instruction> {
    fn clone(&self) -> Box<dyn Instruction> {
        self.clone_ins()
    }
}
