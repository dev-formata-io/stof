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
use arcstr::{literal, ArcStr};
use imbl::{vector, Vector};
use lazy_static::lazy_static;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use crate::runtime::instructions::ops::Op;
use crate::{model::{libraries::stof_std::StdIns, DataRef, Field, Func, Graph, NodeRef, Prototype, SId, SPath, SELF_STR_KEYWORD, SUPER_STR_KEYWORD}, runtime::{instruction::{Instruction, Instructions}, instructions::call::FuncCall, proc::{ProcEnv, Process}, Error, Type, Val, Variable, WakeRef}};

pub mod call;
pub mod block;
pub mod ops;
pub mod ifs;
pub mod switch;
pub mod whiles;
pub mod new_obj;
pub mod empty;
pub mod trycatch;
pub mod list;
pub mod tup;
pub mod set;
pub mod map;
pub mod ret;
pub mod func;
pub mod nullcheck;
pub mod assign;
pub mod destructure;
pub mod step;
pub mod forin;
pub(crate) mod path;
pub(crate) mod fused;


// static instructions for efficiency
/// The tag a call started by CallIns returns to (the first instruction of its epilogue, see Func::epilogue). One name
/// serves every function: a `return` goes to the nearest one below it, which is always its own call's.
pub const CALL_RETURN_TAG: ArcStr = literal!("#return");

lazy_static! {
    /// The end of a call (see Base::ExitCall); its own block, as the one below is at the macro's recursion limit.
    pub static ref EXIT_CALL: Arc<dyn Instruction> = Arc::new(Base::ExitCall);
    pub static ref FINISH_SELF: Arc<dyn Instruction> = Arc::new(Base::FinishSelf);
}
lazy_static! {
    /// The attributes of a constructor function (Func::functions filter), made once.
    pub(crate) static ref CONSTRUCTOR_ATTRS: Option<FxHashSet<String>> = Some(FxHashSet::from_iter(["constructor".to_string()]));
}
lazy_static! {
    pub static ref SUSPEND: Arc<dyn Instruction> = Arc::new(Base::CtrlSuspend);
    pub static ref YIELD: Arc<dyn Instruction> = Arc::new(Base::CtrlYield);
    pub static ref AWAIT: Arc<dyn Instruction> = Arc::new(Base::CtrlAwait);
    pub static ref NOOP: Arc<dyn Instruction> = Arc::new(Base::CtrlNoOp);
    pub static ref EXIT: Arc<dyn Instruction> = Arc::new(Base::CtrlExit);

    pub static ref PUSH_SELF: Arc<dyn Instruction> = Arc::new(Base::PushSelf);
    pub static ref POP_SELF: Arc<dyn Instruction> = Arc::new(Base::PopSelf);

    pub static ref PUSH_CALL: Arc<dyn Instruction> = Arc::new(Base::PushCall);
    pub static ref POP_CALL: Arc<dyn Instruction> = Arc::new(Base::PopCall);

    pub static ref PUSH_NEW: Arc<dyn Instruction> = Arc::new(Base::PushNew);
    pub static ref POP_NEW: Arc<dyn Instruction> = Arc::new(Base::PopNew);

    pub static ref POP_STACK: Arc<dyn Instruction> = Arc::new(Base::PopStack);
    pub static ref PUSH_VAL_RET: Arc<dyn Instruction> = Arc::new(Base::PushValFuncRet);
    pub static ref PUSH_VOID_RET: Arc<dyn Instruction> = Arc::new(Base::PushVoidFuncRet);
    pub static ref VALIDATE_FN_RET: Arc<dyn Instruction> = Arc::new(Base::ValidateFuncRet);

    pub static ref FN_RETURN: Arc<dyn Instruction> = Arc::new(Base::CtrlFnReturn);
    pub static ref POP_RETURN: Arc<dyn Instruction> = Arc::new(Base::PopReturn);
    pub static ref PUSH_RETURN: Arc<dyn Instruction> = Arc::new(Base::PushReturn);

    pub static ref PUSH_SYMBOL_SCOPE: Arc<dyn Instruction> = Arc::new(Base::PushSymbolScope);
    pub static ref PUSH_FUNCTION_SCOPE: Arc<dyn Instruction> = Arc::new(Base::PushFunctionScope);
    pub static ref POP_SYMBOL_SCOPE: Arc<dyn Instruction> = Arc::new(Base::PopSymbolScope);

    pub static ref BREAK_LOOP: Arc<dyn Instruction> = Arc::new(Base::CtrlBreak);
    pub static ref CONTINUE_LOOP: Arc<dyn Instruction> = Arc::new(Base::CtrlContinue);

    pub static ref DUPLICATE: Arc<dyn Instruction> = Arc::new(Base::Dup);
    pub static ref TRUTHY: Arc<dyn Instruction> = Arc::new(Base::Truthy);
    pub static ref IS_NULL: Arc<dyn Instruction> = Arc::new(Base::IsNull);
    pub static ref NOT_TRUTHY: Arc<dyn Instruction> = Arc::new(Base::NotTruthy);
    pub static ref TYPE_OF: Arc<dyn Instruction> = Arc::new(Base::TypeOf);
    pub static ref TYPE_NAME: Arc<dyn Instruction> = Arc::new(Base::TypeName);
    pub static ref INSTANCE_OF: Arc<dyn Instruction> = Arc::new(Base::InstanceOf);

    pub static ref NEW_CONSTRUCTORS: Arc<dyn Instruction> = Arc::new(Base::NewObjConstructors);

    pub static ref ADD: Arc<dyn Instruction> = Arc::new(Base::Add);
    pub static ref SUBTRACT: Arc<dyn Instruction> = Arc::new(Base::Sub);
    pub static ref MULTIPLY: Arc<dyn Instruction> = Arc::new(Base::Mul);
    pub static ref DIVIDE: Arc<dyn Instruction> = Arc::new(Base::Div);
    pub static ref MODULUS: Arc<dyn Instruction> = Arc::new(Base::Mod);
    pub static ref BIT_AND: Arc<dyn Instruction> = Arc::new(Base::AND);
    pub static ref BIT_OR: Arc<dyn Instruction> = Arc::new(Base::OR);
    pub static ref BIT_XOR: Arc<dyn Instruction> = Arc::new(Base::XOR);
    pub static ref BIT_SHIFT_LEFT: Arc<dyn Instruction> = Arc::new(Base::SHL);
    pub static ref BIT_SHIFT_RIGHT: Arc<dyn Instruction> = Arc::new(Base::SHR);

    pub static ref GREATER_THAN: Arc<dyn Instruction> = Arc::new(Base::GreaterThan);
    pub static ref GREATER_THAN_OR_EQ: Arc<dyn Instruction> = Arc::new(Base::GreaterOrEq);
    pub static ref LESS_THAN: Arc<dyn Instruction> = Arc::new(Base::LessThan);
    pub static ref LESS_THAN_OR_EQ: Arc<dyn Instruction> = Arc::new(Base::LessOrEq);
    pub static ref EQUAL: Arc<dyn Instruction> = Arc::new(Base::Eq);
    pub static ref NOT_EQUAL: Arc<dyn Instruction> = Arc::new(Base::Neq);

    // Binary ops on values evaluated left to right (the right value on top of the stack).
    pub static ref BINARY_ADD: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Add));
    pub static ref BINARY_SUBTRACT: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Sub));
    pub static ref BINARY_MULTIPLY: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Mul));
    pub static ref BINARY_DIVIDE: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Div));
    pub static ref BINARY_MODULUS: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Mod));
    pub static ref BINARY_BIT_AND: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::BAND));
    pub static ref BINARY_BIT_OR: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::BOR));
    pub static ref BINARY_BIT_XOR: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::BXOR));
    pub static ref BINARY_BIT_SHIFT_LEFT: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::BSHL));
    pub static ref BINARY_BIT_SHIFT_RIGHT: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::BSHR));
    pub static ref BINARY_GREATER_THAN: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Greater));
    pub static ref BINARY_GREATER_THAN_OR_EQ: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::GreaterOrEq));
    pub static ref BINARY_LESS_THAN: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Less));
    pub static ref BINARY_LESS_THAN_OR_EQ: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::LessOrEq));
    pub static ref BINARY_EQUAL: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Eq));
    pub static ref BINARY_NOT_EQUAL: Arc<dyn Instruction> = Arc::new(Base::Binary(Op::Neq));
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ConsumeStack {
    Dont,
    Consume,
    IfTrue,
    IfFalse,
}


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Foundational instructions.
/// Higher order instructions JIT down into a subset of these as they execute.
pub enum Base {
    // Suspend instruction.
    // Used to denote going to another process now.
    // Place these after runs of instructions to make sure we keep making progress on other processes too.
    CtrlSuspend,
    // Instruct the system to wait for this process before continuing. Looks for a Promise on the stack.
    // Load a promise onto the stack, then insert this instruction to wait for the process to complete.
    CtrlAwait,
    CtrlAwaitCast(Type), // Special cast instruction for awaits with custom rules
    CtrlAwaitError(Box<Error>), // Special error propagation for other processes (boxed: errors are large, and every instruction is as large as the largest)

    // Does nothing...
    CtrlNoOp,

    // Trace the last N instructions + process info
    CtrlTrace(usize),

    // Peek into the next N instructions + process info
    CtrlPeek(usize),

    // Tag a place in the instructions.
    // This is a form of GOTO, used for looping & control flow
    Tag(ArcStr),
    CtrlBackTo(ArcStr), // start next on instruction right after tag
    CtrlForwardTo(ArcStr), // start next on instruction right after tag
    CtrlForwardToIfTruthy(ArcStr, ConsumeStack), // forward to if a truthy value is on the stack
    CtrlForwardToIfNotTruthy(ArcStr, ConsumeStack), // forward to if a non-truthy value is on the stack
    CtrlJumpTable(FxHashMap<Val, ArcStr>, Option<ArcStr>, ArcStr), // values to jump tags (switch)

    // Return jump
    CtrlFnReturn,
    PushReturn,
    PopReturn,

    // Try catch control instructions.
    Try(ArcStr),
    PopTryUntilDepth(usize),

    // Sleep instructions.
    CtrlSleepFor(Duration),
    CtrlSleepRef(WakeRef),
    
    // Exit a process. Looks for a promise on the stack - if not found, terminates the current process.
    CtrlExit,

    // Self stack.
    PushSelf,
    PopSelf,

    // Call stack.
    PushCall,
    PopCall,

    // New obj stack.
    PushNew,
    PopNew,

    // Loop stack.
    PushLoop(ArcStr),
    PopLoopUntilDepth(usize),
    CtrlBreak,
    CtrlContinue,
    // Kill the while loop that just executed and start over
    CtrlLoopBackTo {
        // Tag we are going back to.
        top_tag: ArcStr,

        // While loop test instruction.
        test: Arc<dyn Instruction>,
        // End tag for the while loop.
        end_tag: ArcStr,

        // Inner instructions (shared: this instruction is cloned on every pass, and kept small).
        ins: Arc<Vector<Arc<dyn Instruction>>>,

        // Continue tag & end of while.
        continue_tag: ArcStr,
        scope_count: usize,
        loop_count: usize,
        inc: Option<Arc<dyn Instruction>>,
    },

    // Pop a variable from the stack. (drop val)
    PopStack,
    PopUntilStackCount(usize),
    PushValFuncRet,
    PushVoidFuncRet,
    ValidateFuncRet,

    // Spawn a new process.
    Spawn(Arc<(Instructions, Type)>), // shared, so every instruction stays small (serialized the same)

    // Symbol table / Graph.
    PushSymbolScope,
    PopSymbolScope,
    PopSymbolScopeUntilDepth(usize),

    DeclareVar(ArcStr, Arc<Type>), // requires val on stack (optionally typed); written as the type
    DeclareConstVar(ArcStr, Arc<Type>), // requires val on stack (optionally typed)
    
    DropVariable(ArcStr), // removes from the st/graph
    LoadVariable(ArcStr, bool, bool), // loads st/graph to stack
    SetVariable(ArcStr), // requires val on stack
    
    NewObjField(ArcStr),
    ConstNewObjField(ArcStr),
    NewObjConstructors,

    // Values.
    Dup,
    Literal(Val), // load a literal onto the stack
    Variable(Variable), // load a variable onto the stack
    Cast(Type), // Cast value on the back of the stack to a specific type
    TypeOf,
    TypeName,
    InstanceOf,
    
    Truthy,
    NotTruthy,
    IsNull,
    
    LessThan,
    GreaterThan,
    LessOrEq,
    GreaterOrEq,
    Eq,
    Neq,

    Add,
    Sub,
    Mul,
    Div,
    Mod,

    AND, // bit
    OR,
    XOR,
    SHL,
    SHR,

    // Yeild instruction.
    // Used to move into another processes instructions.
    // Placed at end for rev compat w/bstf
    CtrlYield,

    // Pop until depth instructions for try-catch - added at the end for rev-compatability
    PopReturnUntilDepth(usize),
    PopSelfUntilDepth(usize),
    PopCallUntilDepth(usize),
    PopRetValidUntilDepth(usize),

    // Function call scope: a lexical boundary (lookups don't continue into the caller's variables) - at the end for rev-compatibility
    PushFunctionScope,

    // Source location of the next statement (line, column), emitted by debug profiles for error locations.
    // A no-op when executed: errors find the last one in the executed history. At the end for rev-compatibility.
    Src(u32, u32),

    // Mark a just-declared variable as `using`: its object is dropped when the scope ends. At the end for rev-compatibility.
    MarkUsing(ArcStr),

    // `using <expr>`: the value on the stack (left there) is dropped when the current scope ends. At the end for rev-compatibility.
    UsingValue,

    // A binary op (Add, Eq, ...) on two values evaluated left to right, so the right value is on top of the stack.
    // The original op instructions (Add, Eq, ...) expect the left value on top. At the end for rev-compatibility.
    Binary(Op),

    // A value is needed here: if the stack is back to this size (Ex. a call to a function that returns nothing),
    // push null. At the end for rev-compatibility.
    EnsureValue(usize),

    // Run these instructions as a frame of their own (shared, never copied): a function's body, flattened once
    // (Func::body). Only made while running, and at the end for rev-compatibility.
    Run(Arc<Vec<Arc<dyn Instruction>>>),

    // A binary op whose right value is this literal: the same as Literal(val) then Binary(op), without putting the
    // literal on the stack. Made when an op is flattened (OpIns), and at the end for rev-compatibility.
    BinaryLit(Op, Val),

    // A binary op whose right value is this local variable: the same as LoadVariable(name) then Binary(op), without
    // putting a copy of it on the stack (a name that isn't a local variable loads as usual). Made when an op is
    // flattened (OpIns), and at the end for rev-compatibility.
    BinaryVar(Op, ArcStr),

    // A loop's test: take the value on top of the stack, and when it isn't truthy, go to this tag (the loop's end).
    // The same as Truthy then CtrlForwardToIfNotTruthy(tag, Consume) (an empty stack is the same error), in one
    // step. The process runs it (see Instructions::exec). At the end for rev-compatibility.
    CtrlLoopTest(ArcStr),

    // A local variable for a comparison right after it (Ex. i < n): the variable as it is, not a copy (a comparison
    // only reads it, and makes a new value). A name that isn't a local variable loads as LoadVariable does. Made when
    // an op is flattened (OpIns), and at the end for rev-compatibility.
    LoadShared(ArcStr),

    // A compound assignment's op (`x += y`): the same as Binary, changing the left value in place even when it's
    // shared, so `list += [3]` and `p += 'text'` add to the list or prompt itself (anything holding it sees the
    // change, as in Python). Binary, for `x + y`, copies a shared value first. At the end for rev-compatibility.
    AssignOp(Op),

    // Start a call to this function: the same as Literal(fn), Dup, PushCall, PushReturn (the call stack and the
    // return tag), in one step. At the end for rev-compatibility.
    EnterCall(DataRef),

    // End a call: the same as PopCall then PopReturn, in one step. At the end for rev-compatibility.
    ExitCall,

    // Back to these depths of the try, loop, and scope stacks (Ex. at the end of a call): the same as
    // PopTryUntilDepth, PopLoopUntilDepth, then PopSymbolScopeUntilDepth, in one step (the `using` values they
    // owned are dropped after, loops' first). At the end for rev-compatibility.
    PopUntil(usize, usize, usize),

    // The end of a call started by CallIns, from its call record: PopUntil to the depths the call started at. At the
    // end for rev-compatibility.
    FinishScopes,

    // The last step of a call started by CallIns: pop `self` if the call pushed it, and the call record. At the end
    // for rev-compatibility.
    FinishSelf,

    // Start a loop (see LoopEntry): its tag, break tag, and continue tag, and a scope for it. The loop's entry keeps
    // how deep the symbol table was, so the loop's code is the same every time it runs (WhileIns makes it once).
    // At the end for rev-compatibility.
    EnterLoop(ArcStr, ArcStr, ArcStr),

    // The end of a pass through the loop with this tag: loops it started that are still open, and its body's scopes,
    // are ended (PopLoopUntilDepth and PopSymbolScopeUntilDepth to the loop's own). At the end for rev-compatibility.
    LoopNext(ArcStr),

    // The end of the loop with this tag: it and the loops it started are ended, and the symbol table is back where
    // it was when the loop started. At the end for rev-compatibility.
    LoopExit(ArcStr),

    // Back to the top of a loop for its next pass (see CtrlLoopBackTo): its top tag, and what a pass runs, for a
    // process that isn't running the loop's frame. At the end for rev-compatibility.
    CtrlLoopBack(ArcStr, Arc<Vec<Arc<dyn Instruction>>>),
}
impl Base {
    /// Instructions that drop the values of `using` variables whose scope just ended, exactly like
    /// drop(value): #[dropped] functions run first. The stack is left as it was (Ex. a return value on it).
    fn using_drops(owned: Vec<Val>, env: &ProcEnv) -> Option<Instructions> {
        let base = env.stack.len();
        let mut instructions = Instructions::default();
        for val in owned {
            instructions.push(Arc::new(Base::Literal(val)));
            instructions.push(Arc::new(StdIns::ObjDropped(1)));
            instructions.push(Arc::new(StdIns::Drop(1)));
            instructions.push(Arc::new(Base::PopUntilStackCount(base)));
        }
        Some(instructions)
    }
}

#[typetag::serde(name = "Base")]
impl Instruction for Base {
    #[inline]
    fn kind(&self) -> crate::runtime::instruction::InsKind<'_> { crate::runtime::instruction::InsKind::Base(self) }

    /// Base instructions do not replace themselves and are used by other higher-order instructions.
    /// Know what you are doing if using these.
    fn exec(&self, env: &mut ProcEnv, graph: &mut Graph) -> Result<Option<Instructions>, Error> {
        match self {
            /*****************************************************************************
             * Suspend.
             *****************************************************************************/
            Self::CtrlSuspend => {}, // Nothing here...
            Self::CtrlYield => {}, // Nothing here...
            Self::CtrlAwait => {}, // Nothing here...
            Self::CtrlExit => {}, // Nothing here...
            Self::CtrlAwaitCast(_) => {}, // Nothing here...
            Self::CtrlAwaitError(err) => { return Err(err.as_ref().clone()); },
            Self::CtrlNoOp => {}, // Does nothing

            /*****************************************************************************
             * Sleep.
             *****************************************************************************/
            Self::CtrlSleepFor(_) => {}, // Nothing here... used by instructions...
            Self::CtrlSleepRef(_) => {}, // Nothing here... used by instructions...
            
            /*****************************************************************************
             * Tags.
             *****************************************************************************/
            Self::Tag(_id) => {}, // Nothing here... just goes on through to mark a place
            Self::CtrlBackTo(_id) => {}, // Nothing here... used by instructions...
            Self::CtrlLoopTest(_) => {
                // the process jumps (see Instructions::exec) and only runs this with nothing on the stack
                if env.stack.pop().is_none() { return Err(Error::Truthy); }
            },
            Self::Run(code) => {
                // a process runs these as a frame (see Instructions::exec); anywhere else, they're its expansion
                let mut instructions = Instructions::with_capacity(code.len());
                instructions.append(code.iter());
                return Ok(Some(instructions));
            },
            Self::CtrlForwardTo(_id) => {}, // Nothing here... used by instructions...
            Self::CtrlForwardToIfTruthy(_id, _) => {}, // Nothing here... used by instructions...
            Self::CtrlForwardToIfNotTruthy(_id, _) => {}, // Nothing here... used by instructions...

            Self::CtrlJumpTable(..) => {}, // Nothing here... used by instructions...

            Self::Try(tag) => {
                env.try_stack.push((tag.clone(), env.call_stack.len()));
            },
            Self::PopTryUntilDepth(usize) => {
                while env.try_stack.len() > *usize {
                    env.try_stack.pop();
                }
            },

            Self::CtrlTrace(_) => {}, // Nothing here... used by instructions...
            Self::CtrlPeek(_) => {}, // Nothing here... used by instructions...

            Self::CtrlFnReturn => {}, // Nothing here...
            Self::PushReturn => {
                if let Some(var) = env.stack.pop() {
                    if let Some(func) = var.try_func() {
                        env.return_stack.push(func.as_ref().into());
                        return Ok(None);
                    }
                }
                return Err(Error::CallStackError);
            },
            Self::PopReturn => { env.return_stack.pop(); },
            Self::PopReturnUntilDepth(depth) => {
                while env.return_stack.len() > *depth {
                    env.return_stack.pop();
                }
            },

            /*****************************************************************************
             * Special stacks.
             *****************************************************************************/
            Self::PushSelf => {
                if let Some(var) = env.stack.pop() {
                    if let Some(obj) = var.try_obj() {
                        env.self_stack.push(obj);
                        return Ok(None);
                    }
                }
                return Err(Error::SelfStackError);
            },
            Self::PopSelf => { env.self_stack.pop(); },
            Self::PopSelfUntilDepth(depth) => {
                while env.self_stack.len() > *depth {
                    env.self_stack.pop();
                }
            },

            Self::PushCall => {
                if let Some(var) = env.stack.pop() {
                    if let Some(func) = var.try_func().map(|func| func.dref) {
                        if env.confines.is_empty() && !graph.confining() {
                            env.call_stack.push(func);
                        } else {
                            // calls in and out of confined sealed parts (see model::seal::Confine)
                            env.call_stack.push(func.clone());
                            if let Err(error) = env.enter_confined(&func, graph) {
                                env.call_stack.pop();
                                return Err(error);
                            }
                        }
                        return Ok(None);
                    }
                }
                return Err(Error::CallStackError);
            },
            Self::PopCall => {
                env.call_stack.pop();
                if !env.confines.is_empty() || !env.suspended.is_empty() { env.leave_confined(graph); }
            },
            Self::EnterCall(func) => {
                if env.confines.is_empty() && !graph.confining() {
                    env.call_stack.push(func.clone());
                } else {
                    // calls in and out of confined sealed parts (see model::seal::Confine)
                    env.call_stack.push(func.clone());
                    if let Err(error) = env.enter_confined(func, graph) {
                        env.call_stack.pop();
                        return Err(error);
                    }
                }
                env.return_stack.push(func.as_ref().into());
            },
            Self::PopUntil(try_depth, loop_depth, scope_depth) => {
                while env.try_stack.len() > *try_depth {
                    env.try_stack.pop();
                }
                let mut owned = Vec::new();
                while env.loop_stack.len() > *loop_depth {
                    env.loop_stack.pop();
                    owned.append(&mut env.table.pop());
                }
                while env.table.scopes.len() > *scope_depth {
                    owned.append(&mut env.table.pop());
                }
                if !owned.is_empty() { return Ok(Self::using_drops(owned, env)); }
            },
            Self::FinishScopes => {
                let Some(record) = env.call_records.last() else { return Err(Error::CallStackError); };
                let (try_depth, loop_depth, scope_depth) = (record.try_depth, record.loop_depth, record.scope_depth);
                return Self::PopUntil(try_depth, loop_depth, scope_depth).exec(env, graph);
            },
            Self::FinishSelf => {
                let Some(record) = env.call_records.pop() else { return Err(Error::CallStackError); };
                if record.pushed_self { env.self_stack.pop(); }
            },
            Self::ExitCall => {
                env.call_stack.pop();
                if !env.confines.is_empty() || !env.suspended.is_empty() { env.leave_confined(graph); }
                env.return_stack.pop();
            },
            Self::PopCallUntilDepth(depth) => {
                while env.call_stack.len() > *depth {
                    env.call_stack.pop();
                }
                // the records of calls unwound with them (by an error a catch caught)
                while env.call_records.last().is_some_and(|record| record.call_depth >= *depth) {
                    env.call_records.pop();
                }
                if !env.confines.is_empty() || !env.suspended.is_empty() { env.leave_confined(graph); }
            },
            
            Self::PushNew => {
                if let Some(var) = env.stack.pop() {
                    if let Some(obj) = var.try_obj() {
                        env.new_stack.push(obj);
                        return Ok(None);
                    }
                }
                return Err(Error::NewStackError);
            },
            Self::PopNew => { env.new_stack.pop(); },

            Self::PushLoop(tag) => {
                let entry = crate::runtime::proc::LoopEntry {
                    tag: tag.clone(),
                    break_tag: format!("{}_brk", tag).into(),
                    continue_tag: format!("{}_con", tag).into(),
                    scope_depth: env.table.scopes.len(),
                };
                env.loop_stack.push(entry);
                env.table.push();
            },
            Self::EnterLoop(tag, break_tag, continue_tag) => {
                let entry = crate::runtime::proc::LoopEntry {
                    tag: tag.clone(),
                    break_tag: break_tag.clone(),
                    continue_tag: continue_tag.clone(),
                    scope_depth: env.table.scopes.len(),
                };
                env.loop_stack.push(entry);
                env.table.push();
            },
            Self::LoopNext(tag) | Self::LoopExit(tag) => {
                // the innermost loop with this tag is this one (a loop's tag is its own; the same loop in a recursive
                // call is further in, and has ended before this code runs again)
                let exit = matches!(self, Self::LoopExit(_));
                if let Some(index) = env.loop_stack.iter().rposition(|entry| &entry.tag == tag) {
                    let scope_depth = env.loop_stack[index].scope_depth;
                    let (loop_depth, scope_depth) = if exit { (index, scope_depth) } else { (index + 1, scope_depth + 1) };
                    let mut owned = Vec::new();
                    while env.loop_stack.len() > loop_depth {
                        env.loop_stack.pop();
                        owned.append(&mut env.table.pop());
                    }
                    while env.table.scopes.len() > scope_depth {
                        owned.append(&mut env.table.pop());
                    }
                    if !owned.is_empty() { return Ok(Self::using_drops(owned, env)); }
                }
            },
            Self::CtrlLoopBack(_, again) => {
                // not in a frame this process is running (see exec_step): the next pass, then back here
                let mut instructions = Instructions::with_capacity(again.len() + 2);
                instructions.push(YIELD.clone());
                for ins in again.iter() { instructions.push(ins.clone()); }
                instructions.push(Arc::new(self.clone()));
                return Ok(Some(instructions));
            },
            Self::PopLoopUntilDepth(depth) => {
                let mut owned = Vec::new();
                while env.loop_stack.len() > *depth {
                    env.loop_stack.pop();
                    owned.append(&mut env.table.pop());
                }
                if !owned.is_empty() { return Ok(Self::using_drops(owned, env)); }
            },
            Self::CtrlBreak => {}, // Nothing here...
            Self::CtrlContinue => {}, // Nothing here...
            Self::CtrlLoopBackTo { top_tag: _, test, end_tag, ins, continue_tag, scope_count, loop_count, inc } => {
                let mut instructions = Instructions::default();
                instructions.push(YIELD.clone());

                // Test if the value is truthy, go to end_tag if not
                instructions.push(test.clone());
                instructions.push(Arc::new(Base::CtrlLoopTest(end_tag.clone())));
                
                // Do the thing
                instructions.push(PUSH_SYMBOL_SCOPE.clone());
                instructions.append(ins.as_ref());

                // Continue statements will go to here
                instructions.push(Arc::new(Base::Tag(continue_tag.clone())));
                instructions.push(Arc::new(Base::PopLoopUntilDepth(loop_count + 1)));
                instructions.push(Arc::new(Base::PopSymbolScopeUntilDepth(scope_count + 1))); // take loop count into consideration

                // If we have an inc expr, do that now before we start the loop again
                if let Some(inc) = &inc {
                    instructions.push(inc.clone());
                }

                // Go back to the top
                instructions.push(Arc::new(self.clone()));
                return Ok(Some(instructions));
            },

            
            /*****************************************************************************
             * Spawn a new process.
             *****************************************************************************/
            
            Self::Spawn(spawn) => {
                let (async_ins, ty) = spawn.as_ref();
                // Creates a new PID every time here, avoiding a lot of issues...
                let mut proc = Process::from(async_ins.clone());
                let pid = proc.env.pid.clone();

                proc.env = env.spawned(pid.clone()); // this environment, with the new process's own stacks

                let mut promise_type = ty.clone();
                loop {
                    match promise_type {
                        Type::Promise(inner) => {
                            promise_type = *inner;
                        },
                        _ => {
                            break;
                        }
                    }
                }

                env.spawn = Some(Box::new(proc));
                env.stack.push(Variable::val(Val::Promise(pid, Box::new(promise_type))));
                // up to the caller to add the suspend to actually spawn (don't want this ins replaced)
            },
            
            /*****************************************************************************
             * Variables.
             *****************************************************************************/
            
            Self::PushSymbolScope => env.table.push(),
            Self::PushFunctionScope => env.table.push_boundary(),
            Self::Src(..) => {},
            Self::PopSymbolScope => {
                let owned = env.table.pop();
                if !owned.is_empty() { return Ok(Self::using_drops(owned, env)); }
            },
            Self::PopSymbolScopeUntilDepth(depth) => {
                let mut owned = Vec::new();
                while env.table.scopes.len() > *depth {
                    owned.append(&mut env.table.pop());
                }
                if !owned.is_empty() { return Ok(Self::using_drops(owned, env)); }
            },
            Self::MarkUsing(name) => env.table.mark_using(name),
            Self::UsingValue => {
                if let Some(var) = env.stack.last() {
                    let val = var.get();
                    if matches!(val, Val::Obj(_) | Val::Fn(_) | Val::Data(_)) {
                        // a hidden variable (not a valid name, so code can't see it) owns the value for this scope
                        let name = format!("#using:{}", SId::default());
                        env.table.insert(&name, Variable::val(val));
                        env.table.mark_using(&name);
                    }
                }
            },
            Self::DeclareVar(name, vtype) => {
                if !env.table.can_declare(name) { return Err(Error::DeclareExisting); }
                if name.contains('.') || name == &SELF_STR_KEYWORD || name == &SUPER_STR_KEYWORD { return Err(Error::DeclareInvalidName); }
                if let Some(mut var) = env.stack.pop() {
                    var.mutable = true;
                    // a declared type, else none: `let x = self.price` doesn't take the field's type
                    var.vtype = if vtype.empty() { None } else { Some(vtype.clone()) };
                    env.table.declare_new(name.clone(), var); // none by this name in the scope (see can_declare)
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::DeclareConstVar(name, vtype) => {
                if !env.table.can_declare(name) { return Err(Error::DeclareExisting); }
                if name.contains('.') || name == &SELF_STR_KEYWORD || name == &SUPER_STR_KEYWORD { return Err(Error::DeclareInvalidName); }
                if let Some(mut var) = env.stack.pop() {
                    var.mutable = false;
                    var.vtype = if vtype.empty() { None } else { Some(vtype.clone()) };
                    env.table.declare_new(name.clone(), var); // none by this name in the scope (see can_declare)
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::DropVariable(name) => {
                if !name.contains('.') {
                    if let Some(var) = env.table.drop_var(name) {
                        var.drop_data(graph);
                        return Ok(None);
                    }
                }
                
                if name.starts_with(SELF_STR_KEYWORD.as_str()) || name.starts_with(SUPER_STR_KEYWORD.as_str()) {
                    let self_ptr = env.self_ptr();
                    if let Some(field) = Field::field_from_path(graph, &name, Some(self_ptr.clone())) {
                        // Special case for this instruction - we drop the object/data behind the field
                        let mut to_remove = None;
                        if let Some(field) = graph.get_mut_stof_data::<Field>(&field) {
                            to_remove = Some(field.value.cell());
                        }
                        if let Some(val) = to_remove {
                            val.read().drop_data(graph);
                        }
                        // a seal refused dropping the value: keep the field too (nothing changes)
                        if graph.seals.violation.is_none() { graph.remove_data(&field, None); }
                    } else if let Some(node) = SPath::node(&graph, &name, Some(self_ptr.clone())) {
                        graph.remove_node(&node, false);
                    } else if let Some(func) = Func::func_from_path(graph, &name, Some(self_ptr.clone())) {
                        graph.remove_data(&func, None);
                    }
                } else if let Some(field) = Field::field_from_path(graph, &name, None) {
                    // Special case for this instruction - we drop the object/data behind the field
                    let mut to_remove = None;
                    if let Some(field) = graph.get_mut_stof_data::<Field>(&field) {
                        to_remove = Some(field.value.cell());
                    }
                    if let Some(val) = to_remove {
                        val.read().drop_data(graph);
                    }
                    // a seal refused dropping the value: keep the field too (nothing changes)
                    if graph.seals.violation.is_none() { graph.remove_data(&field, None); }
                } else if let Some(node) = SPath::node(&graph, &name, None) {
                        graph.remove_node(&node, false);
                } else if let Some(func) = Func::func_from_path(graph, &name, None) {
                    graph.remove_data(&func, None);
                }
            },
            Self::LoadVariable(name, stack, by_ref) => {
                if *stack {
                    if let Some(var) = env.stack.pop() {
                        if let Some(obj) = var.try_obj() {
                            let loaded = load_path(env, graph, name, Some(obj), *by_ref);
                            env.stack.push(loaded);
                            return Ok(None);
                        }
                    }
                    env.stack.push(Variable::val(Val::Null));
                    return Ok(None);
                }

                // A plain variable (most loads): the same result as the variable case below, without splitting
                // and joining the path
                if !name.contains('.') && !name.starts_with('<') && name.as_str() != SELF_STR_KEYWORD.as_str() && name.as_str() != SUPER_STR_KEYWORD.as_str() {
                    if let Some(var) = env.table.load(name.as_str(), *by_ref) {
                        env.stack.push(var);
                        return Ok(None);
                    }
                }

                // A path from self or a local variable (Ex. self.count, user.name): the same lookup as below, without
                // splitting the path and joining the rest again
                if let Some((first, rest)) = name.split_once('.') {
                    if !rest.is_empty() && !first.starts_with('<') && first != SUPER_STR_KEYWORD.as_str() {
                        // Some(start): self, or a local variable (its object, if it holds one); None: neither
                        let start = if first == SELF_STR_KEYWORD.as_str() {
                            Some(Some(env.self_ptr()))
                        } else {
                            env.table.get(first).map(|var| var.try_obj())
                        };
                        if let Some(start) = start {
                            let loaded = match start {
                                Some(obj) => load_path(env, graph, rest, Some(obj), *by_ref),
                                None => Variable::val(Val::Null), // a variable that isn't an object has no fields
                            };
                            env.stack.push(loaded);
                            return Ok(None);
                        }
                    }
                }

                let mut split_path = name.split('.').collect::<Vec<_>>();
                let context;
                if split_path[0] == SELF_STR_KEYWORD.as_str() {
                    // Self case
                    context = Variable::val(Val::Obj(env.self_ptr()));
                    split_path.remove(0);
                } else if split_path[0] == SUPER_STR_KEYWORD.as_str() {
                    // Super case
                    context = Variable::val(Val::Obj(env.self_ptr()));
                } else if split_path[0].starts_with('<') && name.contains('>') {
                    // "static" syntax case Ex. <Location.MyType>.field
                    let end_index = name.find('>').unwrap();
                    let (mut first, mut last) = name.split_at(end_index);
                    first = first.trim_start_matches('<');
                    last = last.trim_start_matches('>').trim_start_matches('.');
                    
                    if last.len() > 0 {
                        split_path = last.split('.').collect::<Vec<_>>();
                    } else {
                        split_path = vec![];
                    }

                    let mut obj_type = Type::Obj(first.into());
                    obj_type.obj_to_proto(graph, Some(env.self_ptr()));
                    match obj_type {
                        Type::Obj(proto_id) => {
                            if proto_id.node_exists(&graph) && graph.confined_reaches(&proto_id) {
                                context = Variable::val(Val::Obj(proto_id));
                            } else {
                                env.stack.push(Variable::val(Val::Null));
                                return Ok(None);
                            }
                        },
                        _ => {
                            env.stack.push(Variable::val(Val::Null));
                            return Ok(None);
                        }
                    }
                } else if let Some(var) = env.table.load(split_path[0], *by_ref) {
                    // Variable case
                    context = var;
                    split_path.remove(0);
                } else if split_path[0] == "this" && env.call_stack.len() > 0 {
                    // Shortcut for referencing the current function as a context
                    context = Variable::val(Val::Fn(env.call_stack.last().unwrap().clone().into()));
                    split_path.remove(0);
                } else {
                    // Global case
                    let loaded = load_path(env, graph, name, None, *by_ref);
                    env.stack.push(loaded);
                    return Ok(None);
                }

                // If the split path is empty, add the context and return now
                if split_path.is_empty() {
                    env.stack.push(context);
                    return Ok(None);
                }

                // Else, the context needs to be an object to continue the lookup!
                let name = split_path.join(".");
                if let Some(obj) = context.try_obj() {
                    let loaded = load_path(env, graph, &name, Some(obj), *by_ref);
                    env.stack.push(loaded);
                    return Ok(None);
                }
                env.stack.push(Variable::val(Val::Null));
                return Ok(None);
            },
            Self::NewObjField(field_name) => {
                if let Some(mut var) = env.stack.pop() {
                    if env.new_stack.len() < 1 { return Err(Error::ObjNewStack); }
                    let obj = env.new_stack.last().unwrap();

                    var.mutable = true;
                    let field = Field::new(var, None);
                    graph.insert_stof_data(obj, field_name.as_str(), Box::new(field), None);
                    return Ok(None);
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::ConstNewObjField(field_name) => {
                if let Some(mut var) = env.stack.pop() {
                    if env.new_stack.len() < 1 { return Err(Error::ObjNewStack); }
                    let obj = env.new_stack.last().unwrap();

                    var.mutable = false;
                    let field = Field::new(var, None);
                    graph.insert_stof_data(obj, field_name.as_str(), Box::new(field), None);
                    return Ok(None);
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::NewObjConstructors => {
                if let Some(var) = env.stack.last() {
                    // constructors are only on prototypes: an object without one (Ex. new {}) has none to run
                    let Some(obj) = var.try_obj() else { return Ok(None); };
                    if Prototype::prototype_node(graph, &obj).is_none() { return Ok(None); }

                    let mut instructions = Instructions::default();
                    {
                        let mut constructors = Vec::new();
                        for obj in Prototype::prototype_nodes(&graph, &obj, true).into_iter().rev() {
                            let funcs = Func::functions(&graph, &obj, &CONSTRUCTOR_ATTRS, false);
                            for func in funcs {
                                constructors.push(func);
                            }
                        }
                        for func in constructors {
                            instructions.push(Arc::new(FuncCall {
                                func: Some(func.into()),
                                search: None,
                                stack: false,
                                as_ref: false,
                                cnull: false,
                                args: vector![], // no args for a constructor,
                                oself: Some(DUPLICATE.clone()), // self is the newly constructed obj,
                                site: Default::default(),
                            }));
                        }
                    }
                    // the object stays on the stack
                    if instructions.instructions.is_empty() { return Ok(None); }
                    return Ok(Some(instructions));
                }
            },
            Self::SetVariable(name) => {
                if let Some(mut var) = env.stack.pop() {
                    if !name.contains('.') && env.table.set(name, &var, graph, Some(env.self_ptr()))? {
                        return Ok(None);
                    }

                    if name == &SELF_STR_KEYWORD {
                        return Err(Error::AssignSelf);
                    }
                    if name == &SUPER_STR_KEYWORD {
                        return Err(Error::AssignSuper);
                    }

                    if name.starts_with("self.") || name.starts_with("super.") {
                        let self_ptr = env.self_ptr();
                        if let Some(field_ref) = Field::field_from_path(graph, &name, Some(self_ptr.clone())) {
                            set_found_field(graph, &field_ref, &var, Some(self_ptr))?;
                            return Ok(None);
                        } else {
                            let mut path = SPath::from(name);
                            let field_name = path.path.pop().unwrap();
                            if path.path.len() < 1 { return Err(Error::AssignSelf); }
                            if let Some(node) = graph.ensure_named_nodes(path, Some(self_ptr.clone()), true, None) {
                                var.mutable = true;
                                let field = Field::new(var, None);
                                graph.insert_stof_data(&node, field_name, Box::new(field), None);
                                return Ok(None);
                            } else {
                                return Err(Error::AssignSelf);
                            }
                        }
                    } else if name.contains('.') {
                        let mut path = SPath::from(name);
                        if path.path.len() < 2 { return Err(Error::AssignSelf); }

                        // Look for an object variable as context
                        let mut context = None;
                        if path.path[0].as_ref().starts_with('<') && name.contains('>') {
                            // "static" syntax case Ex. <Location.MyType>.field
                            let end_index = name.find('>').unwrap();
                            let (mut first, mut last) = name.split_at(end_index);
                            first = first.trim_start_matches('<');
                            last = last.trim_start_matches('>').trim_start_matches('.');
                            
                            if last.len() > 0 {
                                path.path = last.split('.').map(|id| id.into()).collect::<Vec<_>>();
                            } else {
                                path.path = vec![];
                            }

                            let mut obj_type = Type::Obj(first.into());
                            obj_type.obj_to_proto(graph, Some(env.self_ptr()));
                            match obj_type {
                                Type::Obj(proto_id) => {
                                    if proto_id.node_exists(&graph) {
                                        context = Some(proto_id);
                                    } else {
                                        return Err(Error::AssignSelf);
                                    }
                                },
                                _ => {
                                    return Err(Error::AssignSelf);
                                }
                            }
                        } else if let Some(var) = env.table.get(path.path[0].as_ref()) {
                            if let Some(var_obj) = var.try_obj() {
                                context = Some(var_obj);
                                path.path.remove(0);
                            }
                        }

                        assign_path(graph, path, context, var)?;
                        return Ok(None);
                    } else {
                        if let Some(nref) = var.try_obj() {
                            // If a root with this name already exists, then error instead of drop or collide
                            // This is because it's not a desireable behavior to merge, collide, or drop large sections of data without explicitly saying so
                            if let Some(_) = graph.find_root_named(name) {
                                return Err(Error::AssignExistingRoot);
                            }

                            if graph.guarding() && !graph.may_move_node(&nref) { return Ok(None); }
                            if !graph.confined.is_empty() && !graph.may_add_root() { return Ok(None); }
                            if let Some(node) = nref.node_mut(graph) {
                                node.name = name.into();
                            }
                            graph.roots.insert(nref);
                            crate::model::shape::shape_changed(); // a new root name
                            return Ok(None);
                        }
                        return Err(Error::AssignRootNonObj);
                    }
                } else {
                    return Err(Error::StackError);
                }
            },

            /*****************************************************************************
             * Values.
             *****************************************************************************/
            Self::Dup => {
                if let Some(val) = env.stack.pop() {
                    env.stack.push(val.stack_var(false));
                    env.stack.push(val);
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::Literal(val) => {
                env.stack.push(Variable::val(val.clone()));
            },
            Self::Variable(var) => {
                env.stack.push(var.clone());
            },
            Self::PopStack => { env.stack.pop(); },
            Self::PopUntilStackCount(size) => {
                while env.stack.len() > *size {
                    env.stack.pop();
                }
            },
            Self::PushValFuncRet => {
                env.ret_valid_stack.push(env.stack.len() + 1);
            },
            Self::PushVoidFuncRet => {
                env.ret_valid_stack.push(env.stack.len());
            },
            Self::ValidateFuncRet => {
                if let Some(size) = env.ret_valid_stack.pop() {
                    if env.stack.len() != size {
                        return Err(Error::FuncInvalidReturn);
                    }
                }
            },
            Self::PopRetValidUntilDepth(depth) => {
                while env.ret_valid_stack.len() > *depth {
                    env.ret_valid_stack.pop();
                }
            },
            Self::Cast(target) => {
                if let Some(mut var) = env.stack.pop() {
                    var.cast(target, graph, Some(env.self_ptr()))?;
                    env.stack.push(var);
                } else if target.empty() {
                    // nothing to do in this case
                } else {
                    return Err(Error::CastStackError);
                }
            },
            Self::TypeOf => {
                if let Some(var) = env.stack.pop() {
                    let vt = var.gen_type();
                    env.stack.push(Variable::val(Val::Str(vt.rt_type_of(&graph))));
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::TypeName => {
                if let Some(var) = env.stack.pop() {
                    // a function's specific type is its signature (Ex. 'fn(int) -> int'); a function value's spec type
                    // stays `fn`, so a typed variable isn't held to one signature
                    let signature = var.read().fn_signature(&graph);
                    let vt = signature.unwrap_or_else(|| var.spec_type(&graph));
                    env.stack.push(Variable::val(Val::Str(vt.rt_type_of(&graph))));
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::InstanceOf => {
                if let Some(lhs) = env.stack.pop() {
                    if let Some(rhs) = env.stack.pop() {
                        if let Ok(instanceof) = lhs.instance_of(&rhs, &graph) {
                            env.stack.push(Variable::val(instanceof.into()));
                        } else {
                            return Err(Error::StackError);
                        }
                    } else {
                        return Err(Error::StackError);
                    }
                } else {
                    return Err(Error::StackError);
                }
            },
            Self::Truthy => {
                if let Some(var) = env.stack.pop() {
                    env.stack.push(Variable::val(var.truthy().into()));
                } else {
                    return Err(Error::Truthy);
                }
            },
            Self::NotTruthy => {
                if let Some(var) = env.stack.pop() {
                    env.stack.push(Variable::val((!var.truthy()).into()));
                } else {
                    return Err(Error::Truthy);
                }
            },
            Self::IsNull => {
                if let Some(var) = env.stack.pop() {
                    env.stack.push(Variable::val(var.null().into()));
                } else {
                    return Err(Error::IsNull);
                }
            },
            Self::GreaterThan => {
                let lhs = env.stack.pop();
                let rhs = env.stack.pop();
                if let Some(lhs) = lhs {
                    if let Some(rhs) = rhs {
                        env.stack.push(lhs.gt(&rhs, graph)?);
                    } else {
                        return Err(Error::GreaterThan);
                    }
                } else {
                    return Err(Error::GreaterThan);
                }
            },
            Self::GreaterOrEq => {
                let lhs = env.stack.pop();
                let rhs = env.stack.pop();
                if let Some(lhs) = lhs {
                    if let Some(rhs) = rhs {
                        env.stack.push(lhs.gte(&rhs, graph)?);
                    } else {
                        return Err(Error::GreaterOrEq);
                    }
                } else {
                    return Err(Error::GreaterOrEq);
                }
            },
            Self::LessThan => {
                let lhs = env.stack.pop();
                let rhs = env.stack.pop();
                if let Some(lhs) = lhs {
                    if let Some(rhs) = rhs {
                        env.stack.push(lhs.lt(&rhs, graph)?);
                    } else {
                        return Err(Error::LessThan);
                    }
                } else {
                    return Err(Error::LessThan);
                }
            },
            Self::LessOrEq => {
                let lhs = env.stack.pop();
                let rhs = env.stack.pop();
                if let Some(lhs) = lhs {
                    if let Some(rhs) = rhs {
                        env.stack.push(lhs.lte(&rhs, graph)?);
                    } else {
                        return Err(Error::LessOrEq);
                    }
                } else {
                    return Err(Error::LessOrEq);
                }
            },
            Self::Eq => {
                let lhs = env.stack.pop();
                let rhs = env.stack.pop();
                if let Some(lhs) = lhs {
                    if let Some(rhs) = rhs {
                        env.stack.push(lhs.equal(&rhs)?);
                    } else {
                        return Err(Error::Eq);
                    }
                } else {
                    return Err(Error::Eq);
                }
            },
            Self::Neq => {
                let lhs = env.stack.pop();
                let rhs = env.stack.pop();
                if let Some(lhs) = lhs {
                    if let Some(rhs) = rhs {
                        env.stack.push(lhs.not_equal(&rhs)?);
                    } else {
                        return Err(Error::Eq);
                    }
                } else {
                    return Err(Error::Eq);
                }
            },
            Self::Add => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.add(rhs, graph)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::Add);
                    }
                } else {
                    return Err(Error::Add);
                }
            },
            Self::Sub => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.sub(rhs, graph)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::Sub);
                    }
                } else {
                    return Err(Error::Sub);
                }
            },
            Self::Mul => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.mul(rhs, graph)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::Mul);
                    }
                } else {
                    return Err(Error::Mul);
                }
            },
            Self::Div => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.div(rhs, graph)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::Div);
                    }
                } else {
                    return Err(Error::Div);
                }
            },
            Self::Mod => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.rem(rhs, graph)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::Mod);
                    }
                } else {
                    return Err(Error::Mod);
                }
            },
            Self::AND => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.bit_and(rhs)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::AND);
                    }
                } else {
                    return Err(Error::AND);
                }
            },
            Self::OR => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.bit_or(rhs)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::OR);
                    }
                } else {
                    return Err(Error::OR);
                }
            },
            Self::XOR => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.bit_xor(rhs)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::XOR);
                    }
                } else {
                    return Err(Error::XOR);
                }
            },
            Self::SHL => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.bit_shl(rhs)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::SHL);
                    }
                } else {
                    return Err(Error::SHL);
                }
            },
            Self::EnsureValue(size) => {
                if env.stack.len() == *size {
                    env.stack.push(Variable::val(Val::Null));
                }
            },
            Self::Binary(op) => {
                // the same as the original op instructions (Add, Eq, ...), with the right value on top of the stack
                let rhs = env.stack.pop();
                let lhs = env.stack.pop();
                let (Some(lhs), Some(rhs)) = (lhs, rhs) else { return Err(op.stack_error()); };
                let mut lhs = if op.changes_left() { lhs.unshared() } else { lhs }; // never change a value held elsewhere
                match op {
                    Op::Add => { lhs.add(rhs, graph)?; env.stack.push(lhs); },
                    Op::Sub => { lhs.sub(rhs, graph)?; env.stack.push(lhs); },
                    Op::Mul => { lhs.mul(rhs, graph)?; env.stack.push(lhs); },
                    Op::Div => { lhs.div(rhs, graph)?; env.stack.push(lhs); },
                    Op::Mod => { lhs.rem(rhs, graph)?; env.stack.push(lhs); },
                    Op::BAND => { lhs.bit_and(rhs)?; env.stack.push(lhs); },
                    Op::BOR => { lhs.bit_or(rhs)?; env.stack.push(lhs); },
                    Op::BXOR => { lhs.bit_xor(rhs)?; env.stack.push(lhs); },
                    Op::BSHL => { lhs.bit_shl(rhs)?; env.stack.push(lhs); },
                    Op::BSHR => { lhs.bit_shr(rhs)?; env.stack.push(lhs); },
                    Op::Greater => env.stack.push(lhs.gt(&rhs, graph)?),
                    Op::GreaterOrEq => env.stack.push(lhs.gte(&rhs, graph)?),
                    Op::Less => env.stack.push(lhs.lt(&rhs, graph)?),
                    Op::LessOrEq => env.stack.push(lhs.lte(&rhs, graph)?),
                    Op::Eq => env.stack.push(lhs.equal(&rhs)?),
                    Op::Neq => env.stack.push(lhs.not_equal(&rhs)?),
                    Op::And | Op::Or => return Err(Error::Custom("&& and || aren't stack operations".into())),
                }
            },
            Self::LoadShared(name) => {
                match env.table.get(name.as_str()) {
                    Some(var) => { let var = var.clone(); env.stack.push(var); },
                    None => {
                        let mut instructions = Instructions::with_capacity(1);
                        instructions.push(Arc::new(Base::LoadVariable(name.clone(), false, false)));
                        return Ok(Some(instructions));
                    },
                }
            },
            Self::AssignOp(op) => {
                let rhs = env.stack.pop();
                let lhs = env.stack.pop();
                let (Some(lhs), Some(rhs)) = (lhs, rhs) else { return Err(op.stack_error()); };
                let rhs = rhs.get();
                // a reference to an item: the op is on the item (a collection in place), and assigning the result
                // puts a new plain value in the item's place
                let lhs = lhs.resolved();
                env.stack.push(binary_in_place(op, lhs, rhs, graph)?);
            },
            Self::BinaryLit(op, rhs) => {
                let Some(lhs) = env.stack.pop() else { return Err(op.stack_error()); };
                env.stack.push(binary_val(op, lhs, rhs.clone(), graph)?);
            },
            Self::BinaryVar(op, name) => {
                // the value now (a copy, as a load makes): it's read after the left value, as before
                let rhs = env.table.get(name.as_str()).map(|var| var.get());
                let Some(rhs) = rhs else {
                    // not a local variable (Ex. a field or function by that name): load it the usual way
                    let mut instructions = Instructions::with_capacity(2);
                    instructions.push(Arc::new(Base::LoadVariable(name.clone(), false, false)));
                    instructions.push(Arc::new(Base::Binary(op.clone())));
                    return Ok(Some(instructions));
                };
                let Some(lhs) = env.stack.pop() else { return Err(op.stack_error()); };
                env.stack.push(binary_val(op, lhs, rhs, graph)?);
            },
            Self::SHR => {
                let lhs = env.stack.pop().map(Variable::unshared); // an op makes a new value: never change one held elsewhere
                let rhs = env.stack.pop();
                if let Some(mut lhs) = lhs {
                    if let Some(rhs) = rhs {
                        lhs.bit_shr(rhs)?;
                        env.stack.push(lhs);
                    } else {
                        return Err(Error::SHR);
                    }
                } else {
                    return Err(Error::SHR);
                }
            },
        };
        Ok(None)
    }
}


/// A unique jump tag for control flow (if/else, loops, try, switch, && / ||).
/// Tags only need to be unique within a run, so a counter is enough: random nanoids here cost an RNG call and
/// formatting on every evaluation of these expressions. "#" can't appear in an identifier, so these never collide
/// with user loop labels.
pub(crate) fn unique_tag() -> arcstr::ArcStr {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // written into a stack buffer, so making the tag is one allocation (not a String and then the ArcStr)
    use std::io::Write;
    let mut buf = [0u8; 24];
    let mut cursor = std::io::Cursor::new(&mut buf[..]);
    let _ = write!(cursor, "#{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let len = cursor.position() as usize;
    arcstr::ArcStr::from(std::str::from_utf8(&buf[..len]).unwrap_or("#"))
}


/// Assign a value to the field at `path`, starting at `context` (or a graph root without one).
/// Sets an existing field (if it can be set), otherwise creates it (and any missing objects on the path).
pub(crate) fn assign_path(graph: &mut Graph, mut path: SPath, context: Option<crate::model::NodeRef>, mut var: Variable) -> Result<(), Error> {
    if let Some(field_ref) = Field::field_from_path(graph, &path.join("."), context.clone()) {
        return set_found_field(graph, &field_ref, &var, context);
    }

    let Some(field_name) = path.path.pop() else { return Err(Error::AssignSelf) };
    // a new field takes its value as an existing one does: assigning gives a new value (a copy of a list), where a
    // reference stays a reference
    if !var.by_ref() { var = var.with_val(var.get()); }
    if path.path.len() > 0 {
        if let Some(node) = graph.ensure_named_nodes(path, context, true, None) {
            var.mutable = true;
            let field = Field::new(var, None);
            graph.insert_stof_data(&node, field_name, Box::new(field), None);
            Ok(())
        } else {
            Err(Error::AssignSelf)
        }
    } else if let Some(node) = context {
        var.mutable = true;
        let field = Field::new(var, None);
        graph.insert_stof_data(&node, field_name, Box::new(field), None);
        Ok(())
    } else {
        Err(Error::AssignSelf)
    }
}


/// A binary op on the left value (taken from the stack) and a right value, exactly as Binary does with both on the
/// stack: arithmetic changes the left value and leaves it, a comparison leaves a new value.
pub(crate) fn binary_val(op: &Op, lhs: Variable, rhs: Val, graph: &mut Graph) -> Result<Variable, Error> {
    let lhs = if op.changes_left() { lhs.unshared() } else { lhs }; // never change a value held elsewhere
    binary_in_place(op, lhs, rhs, graph)
}

/// A binary op that changes the left value as it is (shared or not) when it's arithmetic.
pub(crate) fn binary_in_place(op: &Op, mut lhs: Variable, rhs: Val, graph: &mut Graph) -> Result<Variable, Error> {
    // two numbers (most ops): what the general paths below do for numbers (Val::add, Val::lt, ...), without them
    if let Val::Num(rnum) = &rhs {
        match op {
            Op::Add | Op::Sub | Op::Mul => {
                if let Some(num) = lhs.own_num_mut() {
                    *num = match op {
                        Op::Add => num.add(rnum),
                        Op::Sub => num.sub(rnum),
                        _ => num.mul(rnum),
                    };
                    return Ok(lhs);
                }
            },
            Op::Less | Op::Greater => {
                let res = match &*lhs.read() {
                    Val::Num(num) => Some(if matches!(op, Op::Less) { num.lt(rnum) } else { num.gt(rnum) }),
                    _ => None,
                };
                if let Some(res) = res { return Ok(Variable::val(Val::Bool(res))); }
            },
            _ => {},
        }
    }
    match op {
        Op::Add => { lhs.add_val(rhs, graph)?; Ok(lhs) },
        Op::Sub => { lhs.sub_val(rhs, graph)?; Ok(lhs) },
        Op::Mul => { lhs.mul_val(rhs, graph)?; Ok(lhs) },
        Op::Div => { lhs.div_val(rhs, graph)?; Ok(lhs) },
        Op::Mod => { lhs.rem_val(rhs, graph)?; Ok(lhs) },
        Op::BAND => { lhs.bit_and_val(rhs)?; Ok(lhs) },
        Op::BOR => { lhs.bit_or_val(rhs)?; Ok(lhs) },
        Op::BXOR => { lhs.bit_xor_val(rhs)?; Ok(lhs) },
        Op::BSHL => { lhs.bit_shl_val(rhs)?; Ok(lhs) },
        Op::BSHR => { lhs.bit_shr_val(rhs)?; Ok(lhs) },
        Op::Greater => lhs.gt_val(&rhs, graph),
        Op::GreaterOrEq => lhs.gte_val(&rhs, graph),
        Op::Less => lhs.lt_val(&rhs, graph),
        Op::LessOrEq => lhs.lte_val(&rhs, graph),
        Op::Eq => lhs.equal_val(&rhs),
        Op::Neq => lhs.not_equal_val(&rhs),
        Op::And | Op::Or => Err(Error::Custom("&& and || aren't stack operations".into())),
    }
}

/// What a path finds from an object (or from the document's roots, with no start): a field's value (null for a
/// private field outside its object), an object, or a function; null when it finds nothing.
fn load_path(env: &ProcEnv, graph: &mut Graph, name: &str, start: Option<NodeRef>, by_ref: bool) -> Variable {
    match find_path(graph, name, start) {
        Some(found) => load_found(env, graph, &found, by_ref),
        None => Variable::val(Val::Null),
    }
}

#[derive(Debug, Clone, PartialEq)]
/// What a path names (see `find_path`).
pub(crate) enum PathFound {
    Field(DataRef),
    Node(NodeRef),
    Func(DataRef),
}

/// What a path from `start` names: a field first, then an object, then a function (what a load finds).
pub(crate) fn find_path(graph: &mut Graph, name: &str, start: Option<NodeRef>) -> Option<PathFound> {
    if let Some(field_ref) = Field::field_from_path(graph, name, start.clone()) {
        Some(PathFound::Field(field_ref))
    } else if let Some(node) = SPath::node(&graph, name, start.clone()) {
        Some(PathFound::Node(node))
    } else if let Some(func) = Func::func_from_path(graph, name, start) {
        Some(PathFound::Func(func))
    } else {
        None
    }
}

/// The value a load gives for what a path found (see `find_path`): a private field only from its own object.
pub(crate) fn load_found(env: &ProcEnv, graph: &mut Graph, found: &PathFound, by_ref: bool) -> Variable {
    match found {
        PathFound::Field(field_ref) => {
            if let Some(field) = graph.get_stof_data::<Field>(field_ref) {
                if field.is_private() {
                    let self_ptr = env.self_ptr();
                    let field_nodes = field_ref.data_nodes(&graph);
                    if !field_nodes.contains(&self_ptr) {
                        return Variable::val(Val::Null);
                    }
                }
                if by_ref { return graph.field_ref(field_ref).unwrap_or_else(|| Variable::val(Val::Null)); }
                return graph.field_var(field_ref, &field.value, by_ref);
            }
            Variable::val(Val::Null)
        },
        PathFound::Node(node) => Variable::val(Val::Obj(node.clone())),
        PathFound::Func(func) => Variable::val(Val::Fn(func.clone().into())),
    }
}

/// Set a field a path found to a value (`self.x = v`, `obj.x = v`): what a field can be set to, unless it's
/// read-only or a seal refuses the change. `context` is what the value is cast from (see Variable::set).
pub(crate) fn set_found_field(graph: &mut Graph, field_ref: &DataRef, var: &Variable, context: Option<NodeRef>) -> Result<(), Error> {
    let mut fvar = None;
    if let Some(field) = graph.get_stof_data::<Field>(field_ref) {
        if !field.can_set() { return Err(Error::FieldReadOnlySet); }
        fvar = Some(field.value.clone());
    }
    if let Some(mut fvar) = fvar {
        // a seal may refuse this change: check first (a list or map value is set in place)
        if graph.guarding() && !graph.may_change(field_ref) { return Ok(()); }
        fvar.set(var, graph, context)?;

        if let Some(field) = graph.field_mut_quiet(field_ref) {
            field.value = fvar;
        }
    }
    graph.invalidate_field_value(field_ref);
    Ok(())
}
