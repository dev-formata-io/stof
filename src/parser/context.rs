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

use std::{path::{Component, Path, PathBuf}, sync::Arc};
use bytes::Bytes;
use colored::Colorize;
use imbl::vector;
use lazy_static::lazy_static;
use rustc_hash::{FxHashMap, FxHashSet};
use arcstr::literal;
use crate::{parser::{info::{ParseInfo, Warning}, source::{self, SrcLoc}}, model::{DataRef, Graph, NodeRef, PROTOTYPE_EXTENDS_ATTR, PROTOTYPE_TYPE_ATTR, Profile, SId, libraries::prof::insert_profile_lib}, runtime::{Error, Runtime, Type, Val, Variable, instruction::Instruction, instructions::{Base, block::Block, call::FuncCall, list::ListIns, map::MapIns, set::SetIns, tup::TupIns}, proc::Process}};


lazy_static! {
    static ref PARSE_ID: SId = SId::from("parse");
}


/// Parse context.
pub struct ParseContext<'ctx> {
    pub graph: &'ctx mut Graph,
    pub runtime: Runtime,
    pub profile: Profile,
    pub init_funcs: Vec<DataRef>,
    
    relative_import_stack: Vec<PathBuf>,
    seen_import_paths: FxHashMap<NodeRef, FxHashSet<String>>,

    /// Files being parsed (innermost last), for warning locations.
    pub(crate) file_stack: Vec<String>,

    /// Parse warnings, printed (stderr) when the context is dropped.
    pub warnings: Vec<String>,

    /// Unknown names found in functions, checked against roots when the document is done:
    /// (function, name, is call, location).
    pending_names: Vec<(String, String, bool, Option<SrcLoc>)>,

    /// Definitions and warnings for editor tooling (only with `info::parse_with_info`).
    pub info: Option<Box<ParseInfo>>,

    /// Resolved path of the last file imported (for import definitions).
    pub(crate) last_import: Option<String>,

    /// The files of packages being parsed from their bytes (a .pkg), innermost last: (the package's directory, which
    /// isn't on any disk, and its files by path). Imports under that directory come from these files.
    pub(crate) package_files: Vec<(PathBuf, Arc<FxHashMap<PathBuf, Bytes>>)>,
}
impl<'ctx> ParseContext<'ctx> {
    /// Create a new parse context with a default config.
    pub fn new(graph: &'ctx mut Graph, profile: Profile) -> Self {
        let mut runtime = Runtime::default();
        
        // Stage the process for eval in done
        let mut process = Process::default();
        process.env.pid = PARSE_ID.clone();

        // Parse into the main root by default. The self stack never pops its last node, so without this
        // base, the first object pushed would never be popped and everything after it would nest inside it.
        process.env.self_stack.push(graph.ensure_main_root());
        runtime.done.insert(process.env.pid.clone(), process);

        // Insert the updated profile lib into the graph with this context (assume we use the context)
        insert_profile_lib(graph, &profile);

        Self {
            graph,
            runtime,
            profile,
            init_funcs: Default::default(),
            relative_import_stack: Default::default(),
            seen_import_paths: Default::default(),
            file_stack: Default::default(),
            warnings: Default::default(),
            pending_names: Default::default(),
            info: None,
            last_import: None,
            package_files: Vec::new(),
        }
    }

    /// Parse from a file path into a node or self.
    pub fn parse_from_file(&mut self, format: &str, path: &str, node: Option<NodeRef>) -> Result<(), Error> {
        let Some(format_impl) = self.graph.get_format(format) else {
            return Err(Error::Custom(format!("unknown import format '{format}' for '{path}'").into()));
        };
        let node = node.unwrap_or(self.self_ptr());
        let requested = path.trim().to_string();
        let path = self.create_import_path(format, path)?;
        if let Some(info) = &mut self.info { info.files.push(path.clone()); }
        self.last_import = Some(path.clone());

        // in a package parsed from its bytes, its own files come from the package (and only a package, '@name', from
        // somewhere else)
        let mut package_bytes = None;
        if let Some((dir, files)) = self.package_files.last().cloned() {
            let resolved = PathBuf::from(&path);
            if resolved.starts_with(&dir) {
                match files.get(&resolved) {
                    Some(bytes) => package_bytes = Some(bytes.clone()),
                    None => {
                        self.pop_relative_import_stack();
                        let name = resolved.strip_prefix(&dir).map(|name| name.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                        return Err(Error::PKGImport(format!("'{requested}' isn't in the package (no {name})")));
                    },
                }
            } else if !requested.starts_with('@') {
                self.pop_relative_import_stack();
                return Err(Error::PKGImport(format!("'{requested}' is outside the package: a package imports its own files (relative paths) and other packages ('@name')")));
            }
        }

        if !self.fresh_import_for_node(&node, &path, format) {
            self.pop_relative_import_stack();
            return Ok(()); // already parsed this path
        }

        self.push_self_node(node);
        self.file_stack.push(path.clone());
        let res = match package_bytes {
            Some(bytes) => format_impl.parser_bytes_import(format, bytes, self),
            None => format_impl.parser_import(format, &path, self),
        };
        self.last_import = Some(path.clone()); // nested imports set it too
        self.file_stack.pop();
        self.pop_self();
        self.pop_relative_import_stack();

        if let Err(mut error) = res {
            if let Error::ParseError(error) = &mut error {
                error.set_file_if_unknown(path); // keep the innermost file
            }
            return Err(error);
        }
        if requested.starts_with('@') { self.record_package_file(&requested, &path); }
        Ok(())
    }

    /// A package read from the package directory (`import '@name'`) is recorded, so a #[load] import of the same
    /// package (Std.import into '@name') uses it instead of parsing it again.
    #[allow(unused)]
    fn record_package_file(&mut self, requested: &str, path: &str) {
        #[cfg(feature = "system")]
        {
            use crate::model::{FS_LIB, stof_std::import::record_package_file};
            if !self.graph.has_libfunc(&FS_LIB, "read") { return; }
            // the package's name: without its file's extension (Ex. '@x/rates.csv' is "x/rates", as Std.import writes
            // '@x/rates' to stof/x/rates.csv)
            // (only an extension the file has: '@x/intent.v2' is the package "x/intent.v2", in stof/x/intent.v2.stof)
            let name = requested.trim_start_matches('@');
            let file_ext = Path::new(path).extension().and_then(|ext| ext.to_str()).unwrap_or_default();
            let name = match name.rsplit_once('/').map(|(_, last)| last).unwrap_or(name).rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() && ext == file_ext => &name[..name.len() - ext.len() - 1],
                _ => name,
            };
            if name.is_empty() || name.contains('@') || name.split('/').any(|part| part.is_empty() || part == "." || part == "..") { return; }
            if let Ok(bytes) = std::fs::read(path) {
                record_package_file(self.graph, name, path, &bytes);
            }
        }
    }

    /// Import a file with an explicit format, or the format implied by its extension.
    /// - Explicit: the format must exist (Ex. import json './data').
    /// - Implied: no extension is stof; a known extension is that format; any other file is imported as
    ///   text, or as bytes when it isn't text.
    pub fn import_file(&mut self, format: Option<&str>, path: &str, node: Option<NodeRef>) -> Result<(), Error> {
        if let Some(format) = format {
            return self.parse_from_file(format, path, node);
        }
        let extension = Path::new(path.trim()).extension().and_then(|ext| ext.to_str()).map(|ext| ext.to_string());
        match extension {
            None if path.trim().starts_with('@') => {
                // a package built into this document (Ex. '@formata/ai'), when the package directory has no file for it
                let name = path.trim().trim_start_matches('@');
                if let Some(bytes) = self.graph.builtin_packages.get(name).cloned() {
                    if !self.package_on_disk(path.trim()) {
                        return self.import_builtin(name, bytes, node);
                    }
                }
                // a package: its file in the package directory, in whichever format it was written (Std.import writes
                // a package with its format's extension, Ex. stof/formata/intent.pkg)
                let format = self.package_format(path.trim());
                if format == "stof" { return self.parse_from_file("stof", path, node); }
                self.parse_from_file(&format, &format!("{}.{format}", path.trim()), node)
            },
            None => self.parse_from_file("stof", path, node),
            Some(ext) if self.graph.get_format(&ext).is_some() => match self.parse_from_file(&ext, path, node.clone()) {
                // a format that only exports (Ex. html): its file is text, or bytes
                Err(Error::FormatStringImportNotImplemented(_)) => match self.parse_from_file("text", path, node.clone()) {
                    Ok(()) => Ok(()),
                    Err(text_error) => self.parse_from_file("bytes", path, node).map_err(|_| text_error),
                },
                res => res,
            },
            Some(_) => match self.parse_from_file("text", path, node.clone()) {
                Ok(()) => Ok(()),
                Err(text_error) => self.parse_from_file("bytes", path, node).map_err(|_| text_error),
            },
        }
    }

    /// The format of a package's file in the package directory ('@name' without an extension): stof when there's a
    /// .stof file (or nothing to look at), else .pkg, else .bstf, else the first other format with a file there (by
    /// name; Std.import writes a package with its format's extension, Ex. stof/formata/intent.pkg).
    #[allow(unused)]
    /// Whether the package directory has a file for a package ('@name'), that this document may read.
    fn package_on_disk(&self, path: &str) -> bool {
        #[cfg(feature = "system")]
        {
            use crate::model::FS_LIB;
            if !self.graph.has_libfunc(&FS_LIB, "read") { return false; }
            let format = self.package_format(path);
            let file = if format == "stof" { resolve_import_path(None, "stof", path) } else { resolve_import_path(None, &format, &format!("{path}.{format}")) };
            return file.is_ok_and(|file| file.is_file());
        }
        #[allow(unreachable_code)]
        false
    }

    /// Import a built-in package (Graph::register_package) into a node, once: a document has a package once (its types
    /// are the document's), so an import after the first is skipped.
    fn import_builtin(&mut self, name: &str, bytes: bytes::Bytes, node: Option<NodeRef>) -> Result<(), Error> {
        if self.graph.packages.get(name).is_some_and(|state| state.loaded) { return Ok(()); }
        let node = node.unwrap_or(self.self_ptr());
        self.push_self_node(node);
        let res = match self.graph.get_format("bstf") {
            Some(format) => format.parser_bytes_import("bstf", bytes.clone(), self),
            None => Err(Error::Import(format!("'@{name}' is built in as bstf, and this document has no bstf format"))),
        };
        self.pop_self();
        res?;
        let sha256 = crate::model::stof_std::import::sha256_hex(&bytes);
        self.graph.packages.insert(name.into(), crate::model::stof_std::import::PackageState {
            version: None, sha256, url: format!("builtin:@{name}").into(), loaded: true, file: true, loader: None,
        });
        Ok(())
    }

    fn package_format(&self, path: &str) -> String {
        #[cfg(feature = "system")]
        {
            use crate::model::FS_LIB;
            if self.package_files.is_empty() && self.graph.has_libfunc(&FS_LIB, "read") {
                if let Ok(base) = resolve_import_path(None, "text", path) {
                    let stem = base.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
                    let dir = base.parent().map(|dir| dir.to_path_buf()).unwrap_or_default();
                    let mut found: Vec<String> = Vec::new();
                    if let Ok(entries) = std::fs::read_dir(if dir.as_os_str().is_empty() { Path::new(".") } else { dir.as_path() }) {
                        for entry in entries.flatten() {
                            let name = entry.file_name().to_string_lossy().to_string();
                            let Some(ext) = name.strip_prefix(&format!("{stem}.")) else { continue };
                            if ext.contains('.') || !entry.path().is_file() { continue; }
                            if self.graph.get_format(ext).is_some() { found.push(ext.to_string()); }
                        }
                    }
                    found.sort();
                    for preferred in ["stof", "pkg", "bstf"] {
                        if found.iter().any(|ext| ext == preferred) { return preferred.into(); }
                    }
                    if let Some(first) = found.first() { return first.clone(); }
                }
            }
        }
        "stof".into()
    }

    /// File being parsed (innermost import), if any.
    pub fn current_file(&self) -> Option<&str> {
        self.file_stack.last().map(|file| file.as_str())
    }

    /// Add a parse warning (deduplicated), tagged with the file being parsed.
    pub fn warn(&mut self, message: impl Into<String>) {
        let mut message = message.into();
        if let Some(info) = &mut self.info {
            info.warnings.push(Warning { message: message.clone(), loc: None, file: self.file_stack.last().cloned() });
        }
        if let Some(file) = self.file_stack.last() {
            message = format!("{message}\n\t{} {file}", "in".dimmed());
        }
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    /// Take all parse warnings so far (printed on drop otherwise).
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Is this name a library (Ex. "Num", "Str", "Std")?
    pub fn is_lib_name(&self, name: &str) -> bool {
        // libraries that only some builds or hosts have count too, so a document that guards them with
        // lib('Age') doesn't warn where they're missing (it can run in a host that has them)
        const OPTIONAL: [&str; 7] = ["Age", "Keyring", "Http", "fs", "Image", "Pdf", "Md"];
        self.graph.libfuncs.contains_key(name) || OPTIONAL.contains(&name)
    }

    /// Warn if this node shadows a library in "Lib.func()" calls.
    /// "Lib.func()" looks for a graph root named Lib before the library.
    pub fn warn_if_shadows_lib(&mut self, node: &NodeRef) {
        if node.node_parent(&self.graph).is_some() { return; }
        if let Some(name) = node.node_name(&self.graph) {
            let name = name.as_ref().to_string();
            if self.is_lib_name(&name) {
                let path = node.node_path(&self.graph, true).map(|path| path.join(".")).unwrap_or(name.clone());
                self.warn(format!("root '{path}' shadows the {name} library: {name}.func(..) calls look for functions on this root first (use {name}::func(..) to always call the library)"));
            }
        }
    }

    /// Warn for variables (params & locals) that shadow a library in "Lib.func()" calls.
    pub fn warn_if_vars_shadow_lib(&mut self, func: &str, names: &[String]) {
        for name in names {
            if self.is_lib_name(name) {
                self.warn(format!("variable '{name}' in fn {func} shadows the {name} library: {name}.func(..) in this function calls through the variable (use {name}::func(..) to always call the library)"));
            }
        }
    }

    /// Warn for variables of the author's that a for-in loop hides with its own (`index`, `last`, ...), where the loop's
    /// body uses the name: it reads (or sets) the loop's, which is easy to miss (Ex. `let last = 0;` before a loop,
    /// then `last` in it).
    pub(crate) fn warn_hidden_by_loops(&mut self, func: &str, hidden: Vec<(String, usize)>) {
        for (name, for_in) in hidden {
            let what = match name.as_str() {
                "first" => "is this the first item?",
                "last" => "is this the last item?",
                "index" => "the item's position",
                "length" => "how many items",
                _ => "what it loops over",
            };
            let place = source::locate_addr(for_in).map(|loc| format!(" ({})", loc.display())).unwrap_or_default();
            self.warn(format!("'{name}' in a for loop in fn {func}{place} is the loop's own ({what}), which hides the variable '{name}' declared before it: rename the variable to use it in the loop"));
        }
    }

    /// Check the bare names a function uses against its variables (params, locals, loop/catch variables).
    /// A bare name can only be a variable, a graph root, or (when called) a standard library function, so
    /// anything else is a mistake that silently reads null at runtime (Ex. a misspelled variable).
    pub fn check_names(&mut self, func: &str, vars: &[String], referenced: Vec<(String, bool, usize)>) {
        let mut seen = FxHashSet::default();
        let func_path = match self.self_ptr().node_path(&self.graph, true) {
            Some(path) => format!("{}.{func}", path.join(".")),
            None => func.to_string(),
        };
        for (name, call, addr) in referenced {
            if vars.iter().any(|var| var == &name) || !seen.insert(name.clone()) { continue; }
            if call {
                if self.graph.has_libfunc(&literal!("Std"), &name) { continue; }
            } else if self.is_lib_name(&name) {
                continue; // Ex. Num.abs(x)
            }
            self.pending_names.push((func_path.clone(), name, call, source::locate_addr(addr)));
        }
    }

    /// Warn for unknown names once the document is parsed (roots can be declared after the function).
    pub(crate) fn finish_name_checks(&mut self) {
        let assigned = crate::parser::statement::declare::take_assigned_names();
        let map_keys = crate::parser::statement::declare::take_map_key_names();
        for (func, name, call, loc) in std::mem::take(&mut self.pending_names) {
            if !call && (self.graph.find_root_named(name.as_str()).is_some() || assigned.contains(&name)) { continue; }
            let place = loc.as_ref().map(|loc| format!(" ({})", loc.display())).unwrap_or_default();
            let message = if call {
                format!("unknown function '{name}' in fn {func}{place}: not a variable or standard library function (use self.{name}() for a function on this object)")
            } else if map_keys.contains(&name) {
                format!("unknown name '{name}' in fn {func}{place}: in a map like {{ {name}: .. }}, keys are values, so '{name}' is a variable (always null here); for an object, use new {{ {name}: .. }}, and for a text key, {{ '{name}': .. }}")
            } else {
                format!("unknown name '{name}' in fn {func}{place}: not a parameter, variable, or root, so it is always null (use self.{name} for a field)")
            };
            if let Some(info) = &mut self.info {
                let file = loc.as_ref().and_then(|loc| loc.file.as_ref().map(|file| file.to_string()));
                info.warnings.push(Warning { message: message.replace(&place, ""), loc, file });
            }
            if !self.warnings.contains(&message) { self.warnings.push(message); }
        }
    }

    /// Create an import path.
    /// Takes a possibly relative import path and returns a full path.
    /// Pushes the new path's directory onto the relative import stack (the caller pops it).
    fn create_import_path(&mut self, format: &str, path: &str) -> Result<String, Error> {
        if self.relative_import_stack.is_empty() {
            if let Ok(working) = std::env::current_dir() {
                self.relative_import_stack.push(working);
            }
        }
        let resolved = resolve_import_path(self.relative_import_stack.last().map(|dir| dir.as_path()), format, path)?;

        let mut relative_buffer = resolved.clone();
        relative_buffer.pop();
        self.relative_import_stack.push(relative_buffer);

        resolved.into_os_string().into_string().map_err(|_| Error::ImportOsStringError)
    }

    /// Push relative import stack.
    pub fn push_relative_import_stack_file(&mut self, file_path: &str) {
        let mut relative_buffer = PathBuf::from(file_path);
        relative_buffer.pop();
        self.relative_import_stack.push(relative_buffer);
    }

    /// Pop relative import stack.
    pub fn pop_relative_import_stack(&mut self) {
        self.relative_import_stack.pop();
    }

    /// Chech to see that the import path hasn't been seen before (with the given format).
    /// If it hasnt, add it and return true.
    fn fresh_import_for_node(&mut self, node: &NodeRef, path: &str, format: &str) -> bool {
        let cmp = format!("{format}{path}"); // combine format and path
        if let Some(seen) = self.seen_import_paths.get_mut(node) {
            if seen.contains(&cmp) {
                return false;
            }
            seen.insert(cmp);
        } else {
            let mut set = FxHashSet::default();
            set.insert(cmp);
            self.seen_import_paths.insert(node.clone(), set);
        }
        true
    }

    /// Get the current parse process.
    pub fn parse_proc<'a>(&'a mut self) -> &'a mut Process {
        self.runtime.done.get_mut(&PARSE_ID).unwrap()
    }

    /// What the current object already has under `name`: "field", "fn", or None. A field and a function can't share
    /// a name in one object (the later one would silently take it), so the parser refuses the second.
    pub fn name_taken(&mut self, name: &str) -> Option<&'static str> {
        let self_ptr = self.self_ptr();
        let data = self_ptr.node(&self.graph)?.get_data(name)?.data(&self.graph)?;
        let any = data.data.as_dyn_any();
        if any.downcast_ref::<crate::model::Field>().is_some() { Some("field") }
        else if any.downcast_ref::<crate::model::Func>().is_some() { Some("fn") }
        else { None }
    }

    /// Get the current self pointer.
    pub fn self_ptr(&mut self) -> NodeRef {
        let proc = self.parse_proc();
        if proc.env.self_stack.len() > 0 {
            proc.env.self_ptr()
        } else {
            self.graph.ensure_main_root()
        }
    }

    /// Push a new root node to the self stack.
    pub fn push_root(&mut self, name: Option<String>, cid: Option<SId>) {
        let mut obj_name = crate::model::random_string(12);
        if let Some(name) = name {
            obj_name = name;
        }
        let nref;
        if let Some(id) = cid {
            if id.node_exists(&self.graph) {
                nref = self.graph.insert_root(&obj_name); // no collisions
            } else {
                nref = self.graph.insert_node_id(&obj_name, id, None, false);
                self.graph.add_field_holder(&nref, None); // a declared ID could already be held
            }
        } else {
            nref = self.graph.insert_root(&obj_name);
        }
        self.warn_if_shadows_lib(&nref);
        let proc = self.parse_proc();
        proc.env.self_stack.push(nref);
    }

    /// Post push object (cast to an extends type here).
    pub fn post_init_obj(&mut self, value: &Variable, attributes: &mut FxHashMap<String, Val>) -> Result<(), Error> {
        if let Some(extends_attr) = attributes.get(PROTOTYPE_EXTENDS_ATTR.as_str()) {
            if let Some(obj) = value.try_obj() {
                let context = self.self_ptr();
                match extends_attr {
                    Val::Str(typename) => {
                        let cast_type = Type::Obj(typename.as_str().into());
                        Val::Obj(obj).cast(&cast_type, &mut self.graph, Some(context))?;
                    },
                    Val::Obj(proto) => {
                        let cast_type = Type::Obj(proto.clone());
                        Val::Obj(obj).cast(&cast_type, &mut self.graph, Some(context))?;
                    },
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Push self stack as a variable.
    pub fn push_self(&mut self, name: &str, attributes: &mut FxHashMap<String, Val>, id: Option<SId>) -> Variable {
        let parent = self.self_ptr();

        // Insert the new node, not as a field (we're overridding attributes anyways)
        let nref;
        if let Some(cid) = id {
            if cid.node_exists(&self.graph) {
                nref = self.graph.insert_node(name, Some(parent), false); // no collisions
            } else {
                nref = self.graph.insert_node_id(name, cid, Some(parent), false);
                self.graph.add_field_holder(&nref, None); // a declared ID could already be held
            }
        } else {
            nref = self.graph.insert_node(name, Some(parent), false);
        }
        if let Some(node) = nref.node_mut(&mut self.graph) {
            node.attributes = attributes.clone(); // set node attributes as the same as field attrs
        }
        self.warn_if_shadows_lib(&nref);
        self.enter_self(name, nref, attributes)
    }

    /// Push an existing child object as self, to keep parsing into it (Ex. the same source parsed twice).
    /// Its field keeps its attributes, with the new ones added on top (new values win).
    pub fn push_existing_self(&mut self, name: &str, nref: NodeRef, field_attributes: FxHashMap<String, Val>, attributes: &mut FxHashMap<String, Val>) -> Variable {
        let mut merged = field_attributes;
        for (key, value) in attributes.drain() {
            merged.insert(key, value);
        }
        *attributes = merged;
        if !attributes.is_empty() && self.graph.guarding() && !self.graph.may_change_node(&nref) {
            return self.enter_self(name, nref, attributes); // reported when the parse ends
        }
        if let Some(node) = nref.node_mut(&mut self.graph) {
            for (key, value) in attributes.iter() {
                node.attributes.insert(key.clone(), value.clone());
            }
        }
        self.enter_self(name, nref, attributes)
    }

    /// Register a parsed object as a type (if it is one) and push it onto the self stack.
    fn enter_self(&mut self, name: &str, nref: NodeRef, attributes: &FxHashMap<String, Val>) -> Variable {
        // Is this object a type? If so, put it in the typemap for quick lookup.
        if let Some(type_attr) = attributes.get(PROTOTYPE_TYPE_ATTR.as_str()) {
            match type_attr {
                Val::Str(name) => {
                    // Overridden type name
                    self.graph.insert_type(name.as_str(), &nref);
                },
                _ => {
                    // Use the object name
                    self.graph.insert_type(name, &nref);
                }
            }
        }

        let proc = self.parse_proc();
        proc.env.self_stack.push(nref.clone());
        Variable::val(Val::Obj(nref))
    }

    /// Push self node.
    pub fn push_self_node(&mut self, node: NodeRef) {
        let proc = self.parse_proc();
        proc.env.self_stack.push(node);
    }

    /// Pop self stack.
    pub fn pop_self(&mut self) {
        let proc = self.parse_proc();
        if proc.env.self_stack.len() > 1 {
            proc.env.self_stack.pop();
        }
    }

    /// Reset the process when things go badly.
    fn reset_proc(&mut self) {
        self.runtime.clear();

        let mut process = Process::default();
        process.env.pid = PARSE_ID.clone();
        process.env.self_stack.push(self.graph.ensure_main_root());
        self.runtime.done.insert(process.env.pid.clone(), process);
    }

    /// Use this to quickly evaluate one instruction in the parse process.
    /// Must have a process in done.
    pub fn eval(&mut self, instruction: Arc<dyn Instruction>) -> Result<Val, Error> {
        // untrusted source runs nothing while it's parsed: a value must be a literal
        if self.profile.untrusted {
            if let Some(Base::Literal(val)) = instruction.as_dyn_any().downcast_ref::<Base>() {
                if !matches!(val, Val::Fn(_)) { return Ok(val.clone()); }
            }
            // (or a list, tuple, set, or map of literals: putting it together runs no code of the source's)
            if !literal_collection(&instruction) {
                return Err(Error::Custom("untrusted source: values must be literals (Ex. 'text', 42, 30s, true, null, [..], { .. }), not expressions".into()));
            }
        }
        // get the process and clear it (preserving memory allocations)
        let mut proc = self.runtime.done.remove(&PARSE_ID).unwrap();
        //proc.env.self_stack.clear(); // use this stack as the parse self stack, so dont clear!
        proc.env.call_stack.clear();
        proc.env.new_stack.clear();
        proc.env.stack.clear();
        proc.env.table.clear();
        proc.instructions.clear();
        proc.result = None;
        proc.error = None;
        proc.waiting = None;
        // each value gets the host's limits to itself, as a call does: the whole parse (Ex. a big package) isn't one
        // call, so it doesn't share one deadline or one memory budget
        proc.env.start_time = None;
        proc.env.memory_used = 0;

        // load the instruction and push to running
        proc.instructions.push(instruction);
        self.runtime.push_running_proc(proc, &mut self.graph); // makes sure there is a self stack

        // run to end and grab the result
        self.runtime.run_to_complete(&mut self.graph);

        if let Some(proc) = self.runtime.done.get_mut(&PARSE_ID) {
            if let Some(res) = proc.result.take() {
                Ok(res.get())
            } else {
                Ok(Val::Void)
            }
        } else if let Some(mut proc) = self.runtime.errored.remove(&PARSE_ID) {
            let res;
            if let Some(err) = proc.error.take() {
                res = Err(err);
            } else {
                res = Err(Error::NotImplemented);
            }

            // Move proc back to done for next time
            self.runtime.done.insert(proc.env.pid.clone(), proc);
            res
        } else {
            self.reset_proc();
            Err(Error::NotImplemented)
        }
    }
}

/// Does this instruction only put together a list, tuple, set, or map of literals (Ex. `[10, 40]`, `[]`)? Anything
/// else in it (a name, a call, an operator, a function) is an expression.
fn literal_collection(ins: &Arc<dyn Instruction>) -> bool {
    let Some(block) = ins.as_dyn_any().downcast_ref::<Block>() else { return false };
    let literal = |ins: &Arc<dyn Instruction>| match ins.as_dyn_any().downcast_ref::<Base>() {
        Some(Base::Literal(val)) => !matches!(val, Val::Fn(_)),
        Some(_) => false,
        None => literal_collection(ins),
    };
    let mut parts = block.ins.iter();
    let Some(new) = parts.next().map(|ins| ins.as_dyn_any()) else { return false };
    if matches!(new.downcast_ref(), Some(ListIns::NewList)) {
        parts.all(|part| matches!(part.as_dyn_any().downcast_ref(), Some(ListIns::AppendList(item)) if literal(item)))
    } else if matches!(new.downcast_ref(), Some(TupIns::NewTup)) {
        parts.all(|part| matches!(part.as_dyn_any().downcast_ref(), Some(TupIns::AppendTup(item)) if literal(item)))
    } else if matches!(new.downcast_ref(), Some(SetIns::NewSet)) {
        parts.all(|part| matches!(part.as_dyn_any().downcast_ref(), Some(SetIns::AppendSet(item)) if literal(item)))
    } else if matches!(new.downcast_ref(), Some(MapIns::NewMap)) {
        parts.all(|part| matches!(part.as_dyn_any().downcast_ref(), Some(MapIns::AppendMap((key, value))) if literal(key) && literal(value)))
    } else {
        false
    }
}

/// Resolve an import path (pure: no file system access, so it works the same everywhere, including wasm).
///
/// - Relative paths ("./x", "../x", "lib/x") are relative to `dir`, the directory of the importing file
///   (the working directory for the entry file), like includes and module paths in other languages.
/// - A leading "@" is a package: "@pkg/x" is "stof/pkg/x" in the working directory (the project root),
///   whichever file imports it. "@" starting a later segment is the same shorthand relative to the file
///   (Ex. "./@geo" is "./stof/geo"); an "@" inside a name (Ex. "user@host") is left alone.
/// - Rooted paths ("/x", "C:\\x") are used as given.
/// - "." and ".." segments are normalized lexically, so the same file always has the same path
///   (import dedupe compares paths).
/// - Stof imports without a ".stof" or ".json" extension get ".stof".
pub fn resolve_import_path(dir: Option<&Path>, format: &str, path: &str) -> Result<PathBuf, Error> {
    let path = path.trim();
    let package = path.starts_with('@');
    let mut expanded = String::with_capacity(path.len() + 8);
    let mut segment_start = true;
    for c in path.chars() {
        if c == '@' && segment_start {
            expanded.push_str("stof/");
        } else {
            expanded.push(c);
        }
        segment_start = c == '/' || c == '\\';
    }
    let path = expanded;

    let mut full = PathBuf::from(&path);
    if !package && !full.has_root() {
        match dir {
            Some(dir) => full = dir.join(&path),
            None if path.starts_with('.') => return Err(Error::RelativeImportWithoutContext),
            None => {}, // no directory known (Ex. wasm): used as given
        }
    }
    let mut full = normalize_path(&full);

    if format == "stof" {
        let ext = full.extension().and_then(|ext| ext.to_str()).map(|ext| ext.to_ascii_lowercase());
        if ext.as_deref() != Some("stof") && ext.as_deref() != Some("json") {
            let mut name = full.file_name().map(|name| name.to_os_string()).unwrap_or_default();
            name.push(".stof");
            full.set_file_name(name);
        }
    }
    Ok(full)
}

/// Lexically normalize a path: drop "." segments and fold "dir/.." pairs.
/// Leading ".." segments of a relative path are kept; ".." at a root stays at the root.
fn normalize_path(path: &Path) -> PathBuf {
    let mut normal: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {},
            Component::ParentDir => match normal.last() {
                Some(Component::Normal(_)) => { normal.pop(); },
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {},
                _ => normal.push(component),
            },
            _ => normal.push(component),
        }
    }
    normal.iter().collect()
}


impl<'ctx> Drop for ParseContext<'ctx> {
    fn drop(&mut self) {
        // Parse warnings (stderr; a no-op in wasm)
        let quiet = self.graph.quiet;
        for warning in self.take_warnings() {
            if !quiet { eprintln!("{} {}", "warning:".bold().yellow(), warning); }
        }

        // If we parsed docs, instruct the graph to insert library documentation
        if self.profile.docs {
            self.graph.insert_lib_docs();
        }

        // Call all init functions that were parsed
        if self.init_funcs.len() > 0 {
            for init in self.init_funcs.clone() {
                let ins: Arc<dyn Instruction> = Arc::new(FuncCall {
                    as_ref: false,
                    cnull: false,
                    stack: false,
                    func: Some(init.into()),
                    search: None,
                    args: vector![],
                    oself: None,
                    site: Default::default(),
                });
                self.runtime.push_running_proc(Process::from(ins), &mut self.graph);
            }
            self.runtime.err_callback = Some(Box::new(|graph, errored| {
                if errored.env.call_stack.len() > 0 && !graph.quiet {
                    let func_ref = errored.env.call_stack.first().unwrap();
                    if let Some(name) = func_ref.data_name(graph) {
                        let mut func_path = String::from("<unknown>");
                        for node in func_ref.data_nodes(graph) { func_path = node.node_path(graph, true).map(|path| path.join(".")).unwrap_or_default(); }
                        let err_str = errored.error_report(graph);
                        println!("{} {} {} {} {}\n{}\n", "init".purple(), func_path.italic().dimmed(), name.as_ref().italic().blue(), "...".dimmed(), "failed".bold().red(), err_str);
                    }
                }
                true
            }));
            self.runtime.run_to_complete(&mut self.graph);
        }
    }
}


#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use crate::{model::{Graph, Profile}, parser::context::resolve_import_path, runtime::Error};

    fn resolve(dir: Option<&str>, path: &str) -> PathBuf {
        resolve_import_path(dir.map(Path::new), "stof", path).expect("resolves")
    }

    #[test]
    /// Each value a parse evaluates gets the host's time limit to itself: a document whose values take longer than the
    /// limit in all, each well within it, parses. Before, the whole parse shared one deadline, so a big package timed
    /// out partway (in an editor, an error on whatever line it reached).
    fn parse_time_limit_is_per_value() {
        let doc = |n: usize, values: usize| {
            let fields: String = (0..values).map(|i| format!("v{i}: self.busy({n})\n")).collect();
            format!("fn busy(n: int) -> int {{ let i = 0; while (i < n) {{ i += 1; }} i }}\n{fields}")
        };
        // calibrate: how many steps one value can take in about 20ms here (debug builds are slow)
        let mut n = 1_000;
        loop {
            let mut graph = Graph::default();
            let started = std::time::Instant::now();
            graph.string_import("stof", &doc(n, 1), None, &Profile::default()).expect("parses");
            if started.elapsed() >= std::time::Duration::from_millis(20) || n > 10_000_000 { break; }
            n *= 2;
        }
        let mut graph = Graph::default();
        graph.max_execution_time = Some(std::time::Duration::from_millis(200)); // each value ~20-40ms, all ~10x that
        let res = graph.string_import("stof", &doc(n, 40), None, &Profile::default());
        assert!(res.is_ok(), "{res:?}");

        // one value past the limit still fails
        let mut slow = Graph::default();
        slow.max_execution_time = Some(std::time::Duration::from_millis(10));
        let res = slow.string_import("stof", &doc(n * 4, 1), None, &Profile::default());
        assert!(format!("{res:?}").contains("execution timed out"), "{res:?}");
    }

    #[test]
    fn relative_to_importing_file() {
        assert_eq!(resolve(Some("/proj/src"), "./mod"), PathBuf::from("/proj/src/mod.stof"));
        assert_eq!(resolve(Some("/proj/src"), "./a/b.stof"), PathBuf::from("/proj/src/a/b.stof"));
        assert_eq!(resolve(Some("/proj/src"), "../lib/x"), PathBuf::from("/proj/lib/x.stof"));
        assert_eq!(resolve(Some("/proj/src"), "../../x"), PathBuf::from("/x.stof"));
        assert_eq!(resolve(Some("/proj/src"), "./a/../b"), PathBuf::from("/proj/src/b.stof"));
        assert_eq!(resolve(Some("/proj/src"), "././a/./b"), PathBuf::from("/proj/src/a/b.stof"));
        assert_eq!(resolve(Some("/"), "../x"), PathBuf::from("/x.stof")); // can't go above the root
    }

    #[test]
    /// The entry file given by bare name ("stof run main.stof") has an empty directory: its relative
    /// imports stay relative to the working directory (they used to become "/x").
    fn entry_file_in_working_directory() {
        assert_eq!(resolve(Some(""), "./x"), PathBuf::from("x.stof"));
        assert_eq!(resolve(Some(""), "./sub/x"), PathBuf::from("sub/x.stof"));
        assert_eq!(resolve(Some(""), "../x"), PathBuf::from("../x.stof"));
        assert_eq!(resolve(Some("sub"), "../x"), PathBuf::from("x.stof"));
        assert_eq!(resolve(Some("sub"), "../../x"), PathBuf::from("../x.stof"));
    }

    #[test]
    fn other_paths_are_used_as_given() {
        assert_eq!(resolve(Some("/proj/src"), "/abs/x"), PathBuf::from("/abs/x.stof"));
        assert_eq!(resolve(None, "/abs/x.stof"), PathBuf::from("/abs/x.stof"));
        assert_eq!(resolve(None, "lib/x"), PathBuf::from("lib/x.stof")); // no directory known: as given
    }

    #[test]
    /// Bare relative paths are relative to the importing file, like "./" (not the working directory).
    fn bare_paths_are_relative_to_the_importing_file() {
        assert_eq!(resolve(Some("/proj/src"), "lib/x"), PathBuf::from("/proj/src/lib/x.stof"));
        assert_eq!(resolve(Some("/proj/src"), "lib/x"), resolve(Some("/proj/src"), "./lib/x"));
        assert_eq!(resolve(Some(""), "src/mod"), PathBuf::from("src/mod.stof")); // entry file in the working dir
    }

    #[test]
    fn packages_spaces_and_at_signs() {
        assert_eq!(resolve(Some("/p"), "@limitr/types"), PathBuf::from("stof/limitr/types.stof")); // project packages
        assert_eq!(resolve(Some("/p/deep/dir"), "@limitr/types"), PathBuf::from("stof/limitr/types.stof"));
        assert_eq!(resolve(Some("/p"), "./@geo"), PathBuf::from("/p/stof/geo.stof")); // any segment
        assert_eq!(resolve(Some("/p"), "./a/@geo/x"), PathBuf::from("/p/a/stof/geo/x.stof"));
        assert_eq!(resolve(Some("/p"), "./user@host"), PathBuf::from("/p/user@host.stof")); // not inside a name
        assert_eq!(resolve(Some("/p"), "./My Docs/a b"), PathBuf::from("/p/My Docs/a b.stof")); // spaces kept
        assert_eq!(resolve(Some("/p"), "  ./x  "), PathBuf::from("/p/x.stof")); // surrounding whitespace trimmed
    }

    #[test]
    fn extensions() {
        assert_eq!(resolve(Some("/p"), "./x.stof"), PathBuf::from("/p/x.stof"));
        assert_eq!(resolve(Some("/p"), "./x.json"), PathBuf::from("/p/x.json"));
        assert_eq!(resolve(Some("/p"), "./x.STOF"), PathBuf::from("/p/x.STOF"));
        assert_eq!(resolve(Some("/p"), "./config.v2"), PathBuf::from("/p/config.v2.stof"));
        assert_eq!(resolve(Some("/p"), "./v1.2/mod"), PathBuf::from("/p/v1.2/mod.stof"));
        assert_eq!(resolve_import_path(Some(Path::new("/p")), "json", "./data").unwrap(), PathBuf::from("/p/data")); // only stof adds one
    }

    #[test]
    fn relative_without_a_directory_errors() {
        assert!(matches!(resolve_import_path(None, "stof", "./x"), Err(Error::RelativeImportWithoutContext)));
    }

    #[test]
    /// Real files: nested relative imports, "..", a folder with a space, an "@" in a file name, and the same
    /// file imported twice through different spellings (imported once).
    fn relative_imports_on_disk() {
        let root = std::env::temp_dir().join(format!("stof_imports_{}", crate::model::random_string(8)));
        let write = |rel: &str, src: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, src).unwrap();
        };
        write("main.stof", r#"
            import './sub/a' as self.A;
            import './sub/../sub/a.stof' as self.A;   // same file, different spelling: skipped
            import './with space/b' as self.B;
            import './user@host' as self.U;
        "#);
        write("sub/a.stof", "import '../c' as self.C;\nimport 'deeper/d' as self.D;\nfrom_a: { x: 1 }");
        write("sub/deeper/d.stof", "from_d: 5");
        write("c.stof", "from_c: 3");
        write("with space/b.stof", "from_b: 2");
        write("user@host.stof", "from_u: 4");

        let mut graph = Graph::default();
        graph.allow_system();
        let entry = root.join("main.stof");
        graph.parse_stof_file("stof", entry.to_str().unwrap(), None, Profile::default()).expect("imports resolve");
        let _ = std::fs::remove_dir_all(&root);

        let main = graph.main_root().unwrap();
        let node = |path: &str| graph.find_node_named(path, Some(main.clone()));
        assert!(node("A.from_a").is_some());
        assert!(node("A.C").is_some());
        assert!(node("A.D").is_some()); // bare path: relative to sub/a.stof
        assert!(node("B").is_some());
        assert!(node("U").is_some());
        let a = node("A").unwrap();
        let from_a_count = a.node(&graph).unwrap().children.iter()
            .filter(|child| child.node_name(&graph).map(|name| name.as_ref() == "from_a").unwrap_or(false))
            .count();
        assert_eq!(from_a_count, 1, "a.stof was imported twice");
    }

    #[test]
    /// Explicit formats must exist; implied formats come from the file's own extension, with text (or bytes
    /// when the file isn't text) for unknown extensions.
    fn import_formats() {
        let root = std::env::temp_dir().join(format!("stof_formats_{}", crate::model::random_string(8)));
        std::fs::create_dir_all(root.join("v1.2")).unwrap();
        std::fs::write(root.join("v1.2/mod.stof"), "from_dotted_dir: 1").unwrap();
        std::fs::write(root.join("notes.log"), "hello log").unwrap();
        std::fs::write(root.join("data.bin"), [0u8, 159, 146, 150, 255]).unwrap();
        std::fs::write(root.join("main.stof"), r#"
            import './v1.2/mod' as self.Dotted;      // "." in a folder name isn't an extension: stof
            import './notes.log' as self.Log;       // unknown extension, text
            import './data.bin' as self.Bin;        // unknown extension, not text: bytes
        "#).unwrap();
        std::fs::write(root.join("bad.stof"), "import notaformat './x' as self.X;").unwrap();

        let mut graph = Graph::default();
        graph.allow_system();
        graph.parse_stof_file("stof", root.join("main.stof").to_str().unwrap(), None, Profile::default()).expect("imports");
        let mut bad_graph = Graph::default();
        bad_graph.allow_system();
        let bad = bad_graph.parse_stof_file("stof", root.join("bad.stof").to_str().unwrap(), None, Profile::default());
        let _ = std::fs::remove_dir_all(&root);

        let main = graph.main_root().unwrap();
        let field = |graph: &mut Graph, path: &str| crate::model::Field::field_from_path(graph, path, Some(main.clone()))
            .and_then(|dref| graph.get_stof_data::<crate::model::Field>(&dref).map(|field| field.value.get()));
        assert!(field(&mut graph, "Dotted.from_dotted_dir").is_some());
        assert_eq!(field(&mut graph, "Log.text"), Some(crate::runtime::Val::Str("hello log".into())));
        assert!(matches!(field(&mut graph, "Bin.bytes"), Some(crate::runtime::Val::Blob(_))));

        let error = bad.expect_err("unknown explicit format").to_string();
        assert!(error.contains("notaformat"), "{error}");
    }
}
