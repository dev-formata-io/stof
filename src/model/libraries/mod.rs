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

pub mod time;
use std::{fmt::{Debug, Display}, ops::Deref, sync::Arc};
use arcstr::{literal, ArcStr};
use crate::{model::{Graph, Params}, runtime::{instruction::{Instruction, Instructions}, instructions::Base, proc::ProcEnv, Error, Type}};

#[cfg(feature = "system")]
pub mod filesys;

/// FS library name.
pub const FS_LIB: ArcStr = literal!("fs");

#[cfg(any(feature = "http", feature = "js"))]
pub mod http;

#[cfg(feature = "age_encrypt")]
pub mod age;

#[cfg(feature = "age_encrypt")]
pub mod keyring;

#[cfg(feature = "bpe")]
pub mod bpe;

pub mod stof_std;
pub mod key;
pub mod num;
pub mod string;
pub mod ver;
pub mod function;
pub mod list;
pub mod set;
pub mod map;
pub mod tup;
pub mod blob;
pub mod data;
pub mod obj;
pub mod prompt;
pub mod prof;


#[derive(Clone)]
/// Library function.
pub struct LibFunc {
    /// What library does this function belong to?
    /// This is how this func will be referenced from within Stof.
    /// Ex. Num.abs(v), where the library is "Num".
    pub library: ArcStr,

    /// Name of this function within the library.
    pub name: String,

    /// Should this function be executed in its own process?
    pub is_async: bool,

    /// Docs for this lib func.
    pub docs: String,

    /// Parameters for this function.
    /// Arguments will be placed in this order, according to name.
    pub params: Params,

    /// Allow unbounded arguments? Ex. pln(a, b, c, d, ...)
    pub unbounded_args: bool,

    /// Return type of this func.
    /// If None, no cast will be performed at the end of instructions.
    pub return_type: Option<Type>,

    /// When adding arguments before this call, should they go to the symbol table
    /// under the parameter name? If false, they will be left on the stack and the
    /// func below will be required to pop values according to the arg_count.
    pub args_to_symbol_table: bool,

    /// fn(arg_count, env, graph) -> Instructions
    /// What instructions will this library function execute?
    pub func: Arc<dyn Fn(bool, usize, &mut ProcEnv, &mut Graph)->Result<Instructions, Error> + Send + Sync + 'static>
}
/// A library's function under another name, with its own docs (Ex. `get`, the name indexing calls, for a value indexed
/// by position, whose `at` loops call).
pub(crate) fn renamed(func: LibFunc, name: &str, docs: &str) -> LibFunc {
    LibFunc { name: name.into(), docs: docs.into(), ..func }
}

/// A library function as the graph keeps it (see Graph::insert_libfunc): the function, with the instructions every call
/// to it uses made once (each argument's cast to its parameter's type, each parameter's declaration, and the cast to
/// the return type), so a call shares them instead of copying the function or making them again.
pub struct LibCall {
    pub libfunc: LibFunc,
    /// For each parameter, the cast an argument gets (None when the parameter is untyped).
    pub arg_casts: Vec<Option<Arc<dyn Instruction>>>,
    /// For each parameter, its declaration (when the function takes its arguments as variables).
    pub declares: Vec<Arc<dyn Instruction>>,
    pub return_cast: Option<Arc<dyn Instruction>>,
    /// Stof's own library function (inserted with the standard library, see `builtin`): its function makes the same
    /// instructions for the same call (they depend only on `as_ref` and the argument count), so a call site can
    /// keep what it made. A function inserted any other way (a host's own) is made for every call.
    pub(crate) same_made: bool,
}

thread_local! {
    static BUILTIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Insert Stof's own library functions (see LibCall::same_made).
pub(crate) fn builtin<R>(insert: impl FnOnce() -> R) -> R {
    // back to what it was when this ends, even by a panic
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) { BUILTIN.with(|flag| flag.set(self.0)); }
    }
    let _restore = Restore(BUILTIN.with(|flag| flag.replace(true)));
    insert()
}

impl LibCall {
    pub fn new(func: LibFunc) -> Self {
        let arg_casts = func.params.iter()
            .map(|param| (!param.param_type.empty()).then(|| Arc::new(Base::Cast(param.param_type.clone())) as Arc<dyn Instruction>))
            .collect();
        let declares = func.params.iter()
            .map(|param| Arc::new(Base::DeclareVar(ArcStr::from(param.name.as_ref()), param.param_type.clone().into())) as Arc<dyn Instruction>)
            .collect();
        let return_cast = func.return_type.as_ref().map(|rtype| Arc::new(Base::Cast(rtype.clone())) as Arc<dyn Instruction>);
        Self { libfunc: func, arg_casts, declares, return_cast, same_made: BUILTIN.with(|flag| flag.get()) }
    }
}
impl Deref for LibCall {
    type Target = LibFunc;
    fn deref(&self) -> &LibFunc {
        &self.libfunc
    }
}
impl Debug for LibCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Debug::fmt(&self.libfunc, f)
    }
}

impl Display for LibFunc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut rtype = String::from("Void");
        if let Some(ty) = &self.return_type { rtype = ty.type_of().to_string(); }
        write!(f, "{}.{}({:?}) -> {};", self.library, self.name, self.params, &rtype)
    }
}
impl Debug for LibFunc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut rtype = String::from("Void");
        if let Some(ty) = &self.return_type { rtype = ty.type_of().to_string(); }
        write!(f, "{}.{}({:?}) -> {};", self.library, self.name, self.params, &rtype)
    }
}


#[cfg(test)]
mod tests {
    use std::ops::Deref;
    use crate::{model::Graph, runtime::{proc::ProcEnv, Val, Variable}};

    #[test]
    /// A call site keeps what one of Stof's own library functions made and uses it again (see LibCall::same_made), so
    /// each one has to make the same instructions for the same call (by reference or not, and its argument count),
    /// whatever the process and the document are like. A new library function that reads either when it makes its
    /// instructions fails here.
    fn builtin_functions_make_the_same_instructions_for_the_same_call() {
        let mut plain = Graph::default();
        let mut other = Graph::default();
        other.insert_root("extra");
        let mut quiet = ProcEnv::default();
        let mut busy = ProcEnv::default();
        busy.table.push();
        busy.table.push();
        busy.stack.push(Variable::val(Val::Null));
        busy.stack.push(Variable::val(Val::Bool(true)));

        let mut checked = 0;
        for (lib, funcs) in plain.libfuncs.clone() {
            for (name, call) in funcs {
                if !call.same_made { continue; }
                checked += 1;
                for as_ref in [false, true] {
                    for count in 0..=call.params.len() + 1 {
                        let first = format!("{:?}", call.func.deref()(as_ref, count, &mut quiet, &mut plain).map(|made| made.instructions));
                        let again = format!("{:?}", call.func.deref()(as_ref, count, &mut busy, &mut other).map(|made| made.instructions));
                        assert_eq!(first, again, "{lib}.{name} (by ref: {as_ref}, {count} arguments) made other instructions");
                    }
                }
            }
        }
        assert!(checked > 300, "only {checked} built-in library functions are marked same_made");
    }
}
