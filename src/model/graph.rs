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

use crate::runtime::Item;
use std::{any::Any, sync::Arc, time::Duration};
use arcstr::{ArcStr, literal};
use bytes::Bytes;
use colored::Colorize;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use crate::{model::{FIELD_NODE_ATTR, INVALID_NODE_ATTRS, BstfFormat, BytesFormat, HtmlFormat, XmlFormat, Data, DataRef, Field, FieldHolders, Format, INVALID_NODE_NEW, JsonFormat, LibCall, LibFunc, MdDocsFormat, MdFormat, Node, NodeRef, Profile, Prototype, PROTOTYPE_TYPE_ATTR, SId, SPath, StofData, StofFormat, TextFormat, TomlFormat, UrlEncodedFormat, YamlFormat, blob::insert_blob_lib, libraries::{data::insert_data_lib, function::insert_fn_lib}, libs::insert_lib_documentation, list::insert_list_lib, map::insert_map_lib, md::insert_md_lib, num::insert_number_lib, obj::insert_obj_lib, prompt::insert_prompt_lib, set::insert_set_lib, stof_std::stof_std_lib, string::insert_string_lib, time::insert_time_lib, tup::insert_tup_lib, ver::insert_semver_lib}, parser::context::ParseContext, runtime::{Error, FnRef, Runtime, Type, Val, Variable, proc::DEFAULT_MAX_EXECUTION_TIME, table::SymbolTable}};

#[cfg(feature = "system")]
use crate::model::{filesys::fs_library};

#[cfg(feature = "pkg")]
use crate::model::StofPackageFormat;

#[cfg(any(feature = "js", feature = "http"))]
use crate::model::http::insert_http_lib;

#[cfg(feature = "pdf")]
use crate::model::{pdf::insert_pdf_library, formats::pdf::PdfFormat};

#[cfg(feature = "image")]
use crate::model::{image::insert_image_library, formats::image::load_image_formats};

#[cfg(feature = "docx")]
use crate::model::docx::DocxFormat;

#[cfg(feature = "age_encrypt")]
use crate::model::age::insert_age_encrypt_library;

/// Root node name.
pub const ROOT_NODE_NAME: ArcStr = literal!("root");


#[derive(Debug, Clone, Serialize, Deserialize)]
/// Graph.
/// This is the data store for stof.
pub struct Graph {
    pub id: SId,

    /// Which document this is (a copy is another): see `model::shape`.
    #[serde(skip)]
    pub(crate) instance: crate::model::shape::GraphInstance,
    pub roots: FxHashSet<NodeRef>,

    #[serde(deserialize_with = "deserialize_nodes")]
    #[serde(serialize_with = "serialize_nodes")]
    pub nodes: FxHashMap<NodeRef, Node>,

    #[serde(deserialize_with = "deserialize_data")]
    #[serde(serialize_with = "serialize_data")]
    pub data: FxHashMap<DataRef, Data>,

    pub typemap: FxHashMap<String, FxHashSet<NodeRef>>,

    /// Keep removed nodes and data in the deadpools (off by default).
    /// Nothing empties them on its own: a graph that enables them must flush them (`flush`, `gc_table`),
    /// or every object ever dropped stays in memory.
    #[serde(skip)]
    pub deadpools_enabled: bool,
    #[serde(skip)]
    pub node_deadpool: FxHashMap<NodeRef, Node>,
    #[serde(skip)]
    pub data_deadpool: FxHashMap<DataRef, Data>,

    #[serde(skip)]
    pub formats: FxHashMap<String, Arc<dyn Format>>,

    #[serde(skip)]
    pub libdocs: FxHashMap<ArcStr, String>,
    #[serde(skip)]
    pub libfuncs: FxHashMap<ArcStr, FxHashMap<String, Arc<LibCall>>>,

    /// How long a call (process) can run before it fails with an execution timeout (None for no limit).
    /// Set by the host; defaults to 2 minutes. Applied to each process when it starts.
    #[serde(skip, default = "default_max_execution_time")]
    pub max_execution_time: Option<Duration>,

    /// How much a call may grow the heap, in bytes, before it fails with a memory limit error (None for no limit).
    /// Set by the host; defaults to 256 MiB. See `runtime::memory`.
    #[serde(skip, default = "default_max_memory")]
    pub max_memory: Option<usize>,

    /// Hosts the Http library can reach (None for any host). Set by the host with `allow_http_hosts`.
    #[serde(skip)]
    pub http_hosts: Option<Arc<FxHashSet<String>>>,

    /// May the Http library reach this machine and private networks (localhost, 10.x, 169.254.x where cloud
    /// metadata lives, ...) when any host is allowed? Off by default; a host list allows what it lists either way.
    /// Set by the host with `allow_private_network`.
    #[serde(skip)]
    pub http_private: bool,

    /// Keys the host gave for HTTP requests, by name, with the hosts each may go to (see `http_secret`). Document code
    /// only sees a placeholder (`Http::secret(name)`); the key is put into a request's headers when it's sent.
    #[serde(skip)]
    pub http_secrets: Option<Arc<FxHashMap<String, HttpSecret>>>,

    #[cfg(feature = "http")]
    /// Streamed response bodies open in this graph (`Http::stream`), each closed once the call that opened it is over.
    #[serde(skip)]
    pub http_streams: crate::model::http::stream::HttpStreams,

    /// The parts of this graph the host sealed (see `model::seal`). Never stored in documents, so a document can't
    /// arrive sealed (or unsealed): the host seals after loading.
    #[serde(skip)]
    pub seals: Arc<crate::model::Seals>,

    /// What the code running now may reach, when it's in a confined sealed part (see `model::seal::Confine`).
    /// Set by the runtime while a confined process runs; empty otherwise (host calls are never confined).
    #[serde(skip)]
    pub confined: Vec<Arc<crate::model::seal::Reach>>,

    /// The #[load] functions running now (Std.load), so one isn't started again while it runs (Ex. a #[load] function
    /// that calls load on its own object). Never stored in documents.
    #[serde(skip)]
    pub loading: rustc_hash::FxHashMap<DataRef, std::sync::Weak<()>>,

    /// Where Std.import keeps and finds the bytes it fetches, by their sha256 (None: no cache). Set by the host (Ex.
    /// the CLI's cache directory). Bytes from the cache are checked against the pinned hash like fetched ones.
    #[serde(skip)]
    pub import_cache: Option<Arc<dyn crate::model::stof_std::import::ImportCache>>,

    /// Std.import only writes packages ('@name' destinations) to the package directory, without parsing them (the CLI
    /// installing a pkg.stof's dependencies, so no package code runs). Off by default.
    #[serde(skip)]
    pub import_vendor_only: bool,

    /// The package ('@name') each name resolves to in this document now, loading or loaded (see Std.import's version
    /// rules). Never stored in documents: a document's records (its root's `imports` attribute) are read when a name
    /// isn't here.
    #[serde(skip)]
    pub packages: rustc_hash::FxHashMap<arcstr::ArcStr, crate::model::stof_std::import::PackageState>,

    /// Packages this document has without a file (Ex. "formata/ai", with the "ai" feature): `import '@name'` uses one
    /// when the package directory (stof/) has no file for it. Never stored in documents.
    #[serde(skip)]
    pub builtin_packages: rustc_hash::FxHashMap<arcstr::ArcStr, bytes::Bytes>,

    /// The field holding the document's intent executor (the object declared with #[intents]), found when an intent
    /// first runs, and again when the field is gone or a new #[intents] field is parsed (see Std.intent).
    #[serde(skip)]
    pub intent_executor: Option<DataRef>,

    /// Whether an intent already ran with no executor (warned once). Never stored in documents.
    #[serde(skip)]
    pub intent_unexecuted: bool,

    /// Attributes the html format writes only when allowed (`style`, `action`, `formaction`). Set by the host with
    /// `allow_html_attributes`.
    #[serde(skip)]
    pub html_attributes: Option<Arc<FxHashSet<String>>>,

    /// Elements the html format may write (None for the defaults). Set by the host with `allow_html_tags`.
    #[serde(skip)]
    pub html_tags: Option<Arc<FxHashSet<String>>>,

    /// Keep each function's source text when parsing (off by default), so the readable `stof` export can write
    /// functions as Stof instead of data blocks. Set by the host with `keep_source`.
    #[serde(skip)]
    pub keep_source: bool,

    /// Print nothing to the console (off by default): no parse warnings, test progress, init failures, or
    /// pln/err/dbg output. Reports are still returned (Ex. `test` returns its report). Set by the host with `quiet`.
    #[serde(skip)]
    pub quiet: bool,
}

fn default_max_execution_time() -> Option<Duration> {
    Some(DEFAULT_MAX_EXECUTION_TIME)
}
fn default_max_memory() -> Option<usize> {
    Some(crate::runtime::memory::DEFAULT_MAX_MEMORY)
}
impl Default for Graph {
    fn default() -> Self {
        let mut graph = Self {
            id: Default::default(),
            instance: Default::default(),
            roots: Default::default(),
            nodes: Default::default(),
            data: Default::default(),
            typemap: Default::default(),
            deadpools_enabled: false,
            node_deadpool: Default::default(),
            data_deadpool: Default::default(),
            formats: Default::default(),
            libdocs: Default::default(),
            libfuncs: Default::default(),
            max_execution_time: default_max_execution_time(),
            max_memory: default_max_memory(),
            http_hosts: None,
            http_private: false,
            http_secrets: None,
            #[cfg(feature = "http")]
            http_streams: Default::default(),
            seals: Default::default(),
            confined: Vec::new(),
            loading: Default::default(),
            import_cache: None,
            import_vendor_only: false,
            packages: Default::default(),
            builtin_packages: Default::default(),
            intent_executor: None,
            intent_unexecuted: false,
            html_tags: None,
            html_attributes: None,
            keep_source: false,
            quiet: false,
        };
        graph.load_std_formats();
        graph.insert_std_lib();
        #[cfg(feature = "ai")]
        graph.register_package("formata/ai", bytes::Bytes::from_static(crate::model::builtin::AI_BSTF));
        graph
    }
}
impl Graph {
    /// A copy of this document that's its own: its objects and data are copied (a change to one document never shows
    /// in the other), with the same IDs, and it keeps the host's settings: limits, seals and confinements, the hosts,
    /// keys, and HTML it may use, its libraries and packages. Nothing in flight is copied (open streams, imports
    /// loading). A plain `clone()` shares field values between the two, so use this to copy a document.
    pub fn duplicate(&self) -> Result<Self, Error> {
        let bytes = bincode::serialize(self).map_err(|error| Error::BSTFExport(error.to_string()))?;
        let content: Graph = crate::model::cautious::bincode_deserialize(&bytes).map_err(|error| Error::BSTFImport(error.to_string()))?;
        let mut copy = self.clone();
        copy.id = content.id;
        copy.roots = content.roots;
        copy.nodes = content.nodes;
        copy.data = content.data;
        copy.typemap = content.typemap;
        copy.node_deadpool = Default::default();
        copy.data_deadpool = Default::default();
        copy.loading = Default::default();
        copy.confined = Vec::new();
        copy.separate_accounts();
        #[cfg(feature = "http")]
        { copy.http_streams = Default::default(); }
        Ok(copy)
    }

    /// Give this document a package without a file: `import '@name'` (Ex. name "formata/ai" for '@formata/ai') parses
    /// these bytes (bstf: a document compiled with `blobify('bstf', ..)`) when the package directory (stof/) has no
    /// file for it. A document has a package once: an import after the first is skipped. Registering a name again
    /// replaces its bytes.
    pub fn register_package(&mut self, name: &str, bstf: bytes::Bytes) {
        self.builtin_packages.insert(name.trim_start_matches('@').into(), bstf);
    }

    #[cfg(feature = "ai")]
    /// The AI package (@formata/ai, official/ai): `Ai`, `McpServer`, and the adapters, as the root object `AiPackage`
    /// (once: nothing happens when the document already has it, Ex. from `import '@formata/ai'`). The same as parsing
    /// `import '@formata/ai' as AiPackage;`.
    pub fn load_ai(&mut self) -> Result<(), Error> {
        if self.packages.get("formata/ai").is_some_and(|state| state.loaded) { return Ok(()); }
        self.parse_stof_src("import '@formata/ai' as AiPackage;", None, Profile::prod())
    }

    /// Create a new graph with an ID.
    pub fn new(id: impl Into<SId>) -> Self {
        Self {
            id: id.into(),
            ..Default::default()
        }
    }

    #[inline]
    /// Find a node with a named path, optionally starting from an existing node.
    pub fn find_node_named(&self, path: impl Into<SPath>, start: Option<NodeRef>) -> Option<NodeRef> {
        SPath::node(self, path, start)
    }

    /// An object for host (embedder) APIs from a path, like get, set, and call (Ex. "config.production", relative
    /// to the main root when its first name is there, otherwise from a graph root).
    pub fn host_node(&self, path: &str) -> Option<NodeRef> {
        let main = self.main_root();
        if let Some(main) = &main {
            if let Some(node) = self.find_node_named(path, Some(main.clone())) {
                return Some(node);
            }
        }
        self.find_node_named(path, None)
    }

    #[inline(always)]
    /// Main root.
    /// A root node named "root".
    pub fn main_root(&self) -> Option<NodeRef> {
        self.find_root_named(ROOT_NODE_NAME)
    }

    /// Path for host (embedder) APIs: get, set, and call from JS, Python, or Rust.
    /// Inside Stof, a path without self/super starts at a graph root. From the host, a path is relative to
    /// the start object (the main root by default) when its first segment names a field, function, or child
    /// there, so `doc.get('config.port')` and `doc.call('hello')` work. Otherwise the path is unchanged
    /// (roots, types, libraries), except a single name, which is always relative (Ex. setting a new field).
    ///
    /// `host_object`: the object at a host path (Ex. 'plugins.weather' for `doc.parse(src, 'stof', 'plugins.weather')`).
    pub fn host_object(&self, path: &str) -> Option<NodeRef> {
        let search = self.host_path(path, None);
        self.find_node_named(&search, self.main_root())
    }

    /// Path for host (embedder) APIs (see above).
    pub fn host_path(&self, path: &str, start: Option<&NodeRef>) -> String {
        let first = path.split('.').next().unwrap_or_default().trim_end_matches('?');
        if first.is_empty() || first.starts_with('<') || path.contains("::") || first == "self" || first == "super" {
            return path.to_string();
        }
        let base = match start {
            Some(start) => Some(start.clone()),
            None => self.main_root(),
        };
        if let Some(base) = base {
            if let Some(node) = base.node(self) {
                let local = node.data.contains_key(first) ||
                    node.children.iter().any(|child| child.node(self).map(|c| c.name.as_ref() == first).unwrap_or(false));
                if local || !path.contains('.') {
                    return format!("self.{path}");
                }
            }
        }
        path.to_string()
    }

    /// Remove a field, function, or object from the document by host path (Ex. "config.staging"), like
    /// `drop(path)` in Stof. A field that holds an object drops the object too, unless shallow (then only the
    /// field is removed and the object stays). Returns whether anything was removed.
    pub fn remove(&mut self, path: &str, shallow: bool) -> bool {
        let path = self.host_path(path, None);
        let context = self.main_root();
        self.drop_path(&path, context, shallow)
    }

    /// Remove a field, function, or object by path (what Stof's drop does with a path).
    /// Context is the object a self or super path starts from.
    /// A field that holds an object drops the object too, unless shallow (then only the field is removed).
    pub fn drop_path(&mut self, path: &str, context: Option<NodeRef>, shallow: bool) -> bool {
        if let Some(field_ref) = Field::field_from_path(self, path, context.clone()) {
            if !shallow {
                let value = self.get_stof_data::<Field>(&field_ref).map(|field| field.value.cell());
                if let Some(value) = value {
                    let refused = self.seals.violation.is_some();
                    value.read().drop_data(self);
                    // a seal refused dropping the value: keep the field too (nothing changes)
                    if !refused && self.seals.violation.is_some() { return false; }
                }
            }
            self.remove_data(&field_ref, None)
        } else if let Some(node) = SPath::node(self, path, context.clone()) {
            self.remove_node(&node, true)
        } else if let Some(func_ref) = crate::model::Func::func_from_path(self, path, context) {
            self.remove_data(&func_ref, None)
        } else {
            false
        }
    }

    /// Find a root node with a given name.
    pub fn find_root_named(&self, name: impl Into<SId>) -> Option<NodeRef> {
        let name = name.into();
        for root in &self.roots {
            if let Some(node) = self.nodes.get(root) {
                if node.name == name {
                    return Some(root.clone());
                }
            }
        }
        None
    }

    /// Keep each function's source text when parsing from now on (off by default). The readable `stof` export
    /// writes functions as their source, and as `data@v1` blocks when they have none. It costs the memory of the text.
    pub fn keep_source(&mut self, keep: bool) {
        self.keep_source = keep;
    }

    /// Print nothing to the console from now on (Ex. a host that collects output itself, or a test that runs
    /// programs it expects to fail): no parse warnings, test progress, init failures, or pln/err/dbg output.
    pub fn quiet(&mut self, quiet: bool) {
        self.quiet = quiet;
    }

    #[inline]
    /// Ensure main root.
    /// Make sure the main root exists in this graph.
    /// Will create a root node named "root" if not found.
    pub fn ensure_main_root(&mut self) -> NodeRef {
        if let Some(nref) = self.main_root() {
            nref
        } else {
            self.insert_root(ROOT_NODE_NAME)
        }
    }

    /// Enable/disable the deadpools of this Stof graph (disabled by default).
    /// When enabled, a removed node or data component is kept in a deadpool map for optional
    /// handling later on (Ex. `flush_join` to sync another graph). The deadpools are never
    /// emptied automatically: call `flush`, `gc_table(.., true)`, or the clear functions,
    /// or every removed object stays in memory for the life of the graph.
    pub fn set_deadpools_enabled(&mut self, enabled: bool) {
        self.deadpools_enabled = enabled;
    }

    #[inline(always)]
    /// Insert node deadpool.
    pub fn insert_node_deadpool(&mut self, node: Node) {
        if self.deadpools_enabled {
            self.node_deadpool.insert(node.id.clone(), node);
        }
    }

    #[inline(always)]
    /// Insert data deadpool.
    pub fn insert_data_deadpool(&mut self, data: Data) {
        if self.deadpools_enabled {
            self.data_deadpool.insert(data.id.clone(), data);
        }
    }

    
    /*****************************************************************************
     * Types.
     *****************************************************************************/
    
    /// Insert a type by typename.
    /// The node gets a `#[type]` attribute when it has none (as the parser and `Obj.create_type` give it), so
    /// dropping an object without one never needs to search the types (see `remove_node_tree`).
    pub fn insert_type(&mut self, name: &str, node: &NodeRef) {
        if !self.may_insert_type(name, node) { return; }
        crate::model::shape::shape_changed(); // what a type name finds
        if let Some(types) = self.typemap.get_mut(name) {
            types.insert(node.clone());
        } else {
            let mut types = FxHashSet::default();
            types.insert(node.clone());
            self.typemap.insert(name.to_string(), types);
        }
        if node.node(self).is_some_and(|obj| !obj.attributes.contains_key(PROTOTYPE_TYPE_ATTR.as_str())) {
            if let Some(obj) = node.node_mut(self) {
                obj.insert_attribute(PROTOTYPE_TYPE_ATTR.to_string(), Val::Str(name.into()));
            }
        }
    }

    /// Remove an object from types.
    pub fn remove_type(&mut self, node: &NodeRef) {
        let mut to_remove = Vec::new();
        for (id, types) in &mut self.typemap {
            if types.remove(node) {
                crate::model::shape::shape_changed(); // what a type name finds
                if types.is_empty() { to_remove.push(id.clone()); }
            }
        }
        for id in to_remove {
            self.typemap.remove(&id);
        }
    }

    /// Find a type by name, resolving to the closest to the context if collisions (the main root when
    /// there is no context). Deterministic: ties are broken by path name.
    pub fn find_type(&self, name: &str, context: Option<NodeRef>) -> Option<NodeRef> {
        let types = self.typemap.get(name)?;
        self.nearest_type(types.iter().cloned(), context)
    }

    /// Find a type by qualified name (Ex. "Geometry" + "Point" for <Geometry.Point>).
    /// Only types named `name` whose parent path ends with the qualifier match, so this never searches
    /// arbitrary objects: <Geometry.Point>, <Types.Geometry.Point> and <root.Lang.Objects.Types.Geometry.Point>
    /// all name the same type. The nearest match to the context wins (see find_type).
    pub fn find_qualified_type(&self, qualifier: &str, name: &str, context: Option<NodeRef>) -> Option<NodeRef> {
        let types = self.typemap.get(name)?;
        let qualifier = qualifier.split('.').filter(|segment| !segment.is_empty()).collect::<Vec<_>>();
        if qualifier.is_empty() { return self.find_type(name, context); }
        let matches = types.iter().filter(|ty| {
            let Some(parent_path) = ty.node_parent(self).and_then(|parent| parent.node_path(self, true)) else { return false };
            let names = parent_path.path.iter().map(|name| name.as_ref()).collect::<Vec<_>>();
            names.len() >= qualifier.len() && names[names.len() - qualifier.len()..] == qualifier[..]
        }).cloned();
        self.nearest_type(matches, context)
    }

    /// The candidate type nearest to the context (the main root when there's no context).
    /// Ties (and anything without a distance) are broken by path name, then id, so the choice is deterministic.
    fn nearest_type(&self, candidates: impl Iterator<Item = NodeRef>, context: Option<NodeRef>) -> Option<NodeRef> {
        // Fast path: one candidate (the common case) needs no distance or path work (or list)
        let mut existing = candidates.filter(|ty| ty.node_exists(self));
        let first = existing.next()?;
        let Some(second) = existing.next() else { return Some(first); };
        let candidates = [first, second].into_iter().chain(existing);

        let origin = context.or_else(|| self.main_root());
        let mut best: Option<(i32, String, String, NodeRef)> = None;
        for ty in candidates {
            let dist = origin.as_ref().map(|origin| origin.distance_to(self, &ty)).filter(|dist| *dist >= 0).unwrap_or(i32::MAX);
            let named = ty.node_path(self, true).map(|path| path.join(".")).unwrap_or_default();
            let key = (dist, named, ty.as_ref().to_string(), ty);
            if best.as_ref().map(|best| (key.0, &key.1, &key.2) < (best.0, &best.1, &best.2)).unwrap_or(true) {
                best = Some(key);
            }
        }
        best.map(|(_, _, _, ty)| ty)
    }


    /*****************************************************************************
     * Library Functions.
     *****************************************************************************/
    
    /// Insert standard library functions.
    pub fn insert_std_lib(&mut self) {
        crate::model::libraries::builtin(|| self.insert_std_libs());
    }

    /// The standard library functions (see insert_std_lib).
    fn insert_std_libs(&mut self) {
        // Std libs
        #[cfg(feature = "stof_std")]
        {
            use crate::model::prof::insert_profile_lib;

            stof_std_lib(self);
            insert_number_lib(self);
            insert_string_lib(self);
            insert_semver_lib(self);
            insert_blob_lib(self);
            insert_fn_lib(self);
            insert_obj_lib(self);
            insert_data_lib(self);
            insert_list_lib(self);
            insert_set_lib(self);
            insert_map_lib(self);
            insert_tup_lib(self);
            insert_prompt_lib(self);
            insert_md_lib(self);
            insert_time_lib(self);
            crate::model::key::insert_key_lib(self);
            insert_profile_lib(self, &Profile::default());
        }
        
        // No system or network access here: documents only see themselves until a host opts in
        // with allow_system() (file system, environment, file imports) or allow_http() (network).

        // Data libs
        #[cfg(feature = "pdf")]
        insert_pdf_library(self);
        #[cfg(feature = "image")]
        insert_image_library(self);

        // Age lib
        #[cfg(feature = "age_encrypt")]
        insert_age_encrypt_library(self);
        #[cfg(feature = "age_encrypt")]
        crate::model::libraries::keyring::insert_keyring_lib(self);

        // Bpe lib
        #[cfg(feature = "bpe")]
        crate::model::bpe::insert_bpe_library(self);
    }

    #[cfg(feature = "system")]
    /// Give documents access to the file system and environment variables: the `fs` library, the `env`
    /// functions, and file imports/exports (`import './x.stof'`, `pkg` imports). Off by default, so a
    /// document can only read and change itself.
    pub fn allow_system(&mut self) {
        fs_library(self);
        crate::model::stof_std::insert_env_functions(self);
    }

    #[cfg(any(feature = "js", feature = "http"))]
    /// Give documents network access to any public host: the `Http` library. Off by default. This machine and
    /// private networks (localhost, 10.x, 192.168.x, 169.254.x where cloud metadata services live, `*.internal`, ...)
    /// stay off limits, checked after DNS and on every redirect, unless the host also calls `allow_private_network`
    /// or lists them in `allow_http_hosts`.
    pub fn allow_http(&mut self) {
        insert_http_lib(self);
    }

    /// Let documents allowed any host (`allow_http`) reach this machine and private networks too. Off by default.
    /// Prefer listing the hosts a document needs (`allow_http_hosts(["localhost:8080"])`).
    pub fn allow_private_network(&mut self) {
        self.http_private = true;
    }

    #[cfg(any(feature = "js", feature = "http"))]
    /// Give documents network access to these hosts only: the `Http` library, failing any request (or redirect)
    /// to another host. An entry is a host name (any port, Ex. "api.example.com") or a host and port
    /// ("localhost:8080"). Calling it again adds hosts.
    pub fn allow_http_hosts(&mut self, hosts: impl IntoIterator<Item = impl AsRef<str>>) {
        insert_http_lib(self);
        let mut allowed = self.http_hosts.as_deref().cloned().unwrap_or_default();
        for host in hosts {
            allowed.insert(host.as_ref().trim().to_lowercase());
        }
        self.http_hosts = Some(Arc::new(allowed));
    }

    /// Stop allowing these hosts (listed with `allow_http_hosts`): requests to them fail from now on. Removing
    /// every listed host leaves none allowed (not any host). Returns false when any host is allowed (`allow_http`
    /// without a list), which has no list to remove from.
    pub fn disallow_http_hosts(&mut self, hosts: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
        let Some(current) = &self.http_hosts else { return false };
        let mut allowed = current.as_ref().clone();
        for host in hosts {
            allowed.remove(&host.as_ref().trim().to_lowercase());
        }
        self.http_hosts = Some(Arc::new(allowed));
        true
    }

    /// Give documents a key for HTTP requests (Ex. an API key), usable but not readable: `Http::secret(name)` in
    /// Stof gives a placeholder, which the request puts the key in place of when it's sent, in header values and
    /// `bearer` only, and only to these hosts (a host name, any port, or a host and port). A request that carries a
    /// key to any other host fails, and it follows redirects only on the same host. Calling it again with the same
    /// name replaces the key and its hosts.
    pub fn http_secret(&mut self, name: &str, key: &str, hosts: impl IntoIterator<Item = impl AsRef<str>>) {
        let mut secrets = self.http_secrets.as_deref().cloned().unwrap_or_default();
        let hosts = hosts.into_iter().map(|host| host.as_ref().trim().to_lowercase()).collect();
        secrets.insert(name.to_string(), HttpSecret { key: key.to_string(), hosts, document: false });
        self.http_secrets = Some(Arc::new(secrets));
    }

    /// A document's own key for HTTP requests (`Http::secret(name, key, hosts)`, `Keyring::open`): kept unless the
    /// host gave a key with that name (the host's key wins). A confined sealed part can't give keys.
    pub(crate) fn http_document_secret(&mut self, name: &str, key: &str, hosts: &[String]) -> Result<(), Error> {
        if !self.confined.is_empty() {
            return Err(Error::HttpArgs("a confined sealed part can't give keys".into()));
        }
        if self.http_secrets.as_ref().and_then(|secrets| secrets.get(name)).is_some_and(|secret| !secret.document) {
            return Ok(()); // the host's key wins
        }
        self.http_secret(name, key, hosts);
        if let Some(secret) = self.http_secrets.as_mut().and_then(|secrets| Arc::make_mut(secrets).get_mut(name)) {
            secret.document = true;
        }
        Ok(())
    }

    #[cfg(feature = "age_encrypt")]
    /// Open a keyring (see `model::keyring`) with any one of these unlock keys, and give the document its keys as
    /// `http_secret` does (the host's keys: code uses them with `Http::secret(name)` and never sees them, and they
    /// replace keys with the same names). Returns the names of the keys it gave.
    pub fn http_keyring(&mut self, keyring: &str, unlock: &[impl AsRef<str>]) -> Result<Vec<String>, Error> {
        let keys = crate::model::keyring::open_keyring(keyring, unlock)?;
        let mut names = Vec::with_capacity(keys.len());
        for (name, entry) in keys {
            self.http_secret(&name, &entry.key, &entry.hosts);
            names.push(name);
        }
        Ok(names)
    }

    /// Remove a key given with `http_secret`: requests that use its placeholder fail from now on. Returns whether
    /// there was one.
    pub fn remove_http_secret(&mut self, name: &str) -> bool {
        let Some(current) = &self.http_secrets else { return false };
        let mut secrets = current.as_ref().clone();
        let removed = secrets.remove(name).is_some();
        self.http_secrets = Some(Arc::new(secrets));
        removed
    }

    /// Insert library documentation.
    pub fn insert_lib_docs(&mut self) {
        insert_lib_documentation(self);
    }

    #[inline]
    /// Insert library docs.
    pub fn insert_libdoc(&mut self, lib: ArcStr, docs: String) {
        self.libdocs.insert(lib, docs);
    }
    
    /// Insert a library function to this graph.
    /// Will replace one with the same name and lib if it already exists.
    pub fn insert_libfunc(&mut self, libfunc: LibFunc) {
        let libfunc = Arc::new(LibCall::new(libfunc));
        if let Some(lib) = self.libfuncs.get_mut(&libfunc.library) {
            lib.insert(libfunc.name.clone(), libfunc);
        } else {
            let lib = libfunc.library.clone();
            let mut funcs = FxHashMap::default();
            funcs.insert(libfunc.name.clone(), libfunc);
            self.libfuncs.insert(lib, funcs);
        }
    }

    #[inline]
    /// Is there a library function with this name?
    pub fn has_libfunc(&self, library: &str, name: &str) -> bool {
        self.libfuncs.get(library).is_some_and(|lib| lib.contains_key(name))
    }

    #[inline]
    /// A library function, borrowed (see libfunc).
    pub(crate) fn libfunc_ref(&self, library: &ArcStr, name: &str) -> Option<&Arc<LibCall>> {
        self.libfuncs.get(library)?.get(name)
    }

    /// Get a library function (shared, not copied).
    pub fn libfunc(&self, library: &ArcStr, name: &str) -> Option<Arc<LibCall>> {
        if let Some(lib) = self.libfuncs.get(library) {
            if let Some(func) = lib.get(name) {
                return Some(func.clone());
            }
        }
        None
    }

    #[inline]
    /// Remove a library function.
    pub fn remove_libfunc(&mut self, library: &ArcStr, name: &str) -> Option<Arc<LibCall>> {
        if let Some(lib) = self.libfuncs.get_mut(library) {
            lib.remove(name)
        } else {
            None
        }
    }

    #[inline]
    /// Remove a library.
    pub fn remove_lib(&mut self, library: &ArcStr) -> Option<FxHashMap<String, Arc<LibCall>>> {
        self.libfuncs.remove(library)
    }


    /*****************************************************************************
     * Nodes.
     *****************************************************************************/
    
    /// Insert a root node directly.
    pub fn insert_root(&mut self, name: impl Into<SId>) -> NodeRef {
        crate::model::shape::shape_changed();
        // reported (the call fails): it's made for the call to finish, then removed (see take_seal_violation)
        let refused = !self.confined.is_empty() && !self.may_add_root();
        let mut node = Node::new(name.into(), SId::default(), false);
        node.invalidate(INVALID_NODE_NEW);

        let nref = node.id.clone();
        self.nodes.insert(node.id.clone(), node);
        self.roots.insert(nref.clone());
        if refused { Arc::make_mut(&mut self.seals).refused.push(nref.clone()); }
        nref
    }

    #[inline(always)]
    /// Insert a child node directly.
    pub fn insert_child(&mut self, name: impl Into<SId>, parent: impl Into<NodeRef>, field: bool) -> NodeRef {
        self.insert_node(name, Some(parent.into()), field)
    }
    
    /// Insert a node.
    /// If a parent is not provided, the behavior is the same as insert root.
    pub fn insert_node(&mut self, name: impl Into<SId>, parent: Option<NodeRef>, field: bool) -> NodeRef {
        let node;
        if field && parent.is_some() {
            if let Some(nref) = &parent {
                if !nref.node_exists(&self) {
                    node = Node::new(name.into(), SId::default(), false);
                } else {
                    node = Node::new(name.into(), SId::default(), true);
                }
            } else {
                unreachable!();
            }
        } else {
            node = Node::new(name.into(), SId::default(), false);
        }
        self.insert_stof_node(node, parent)
    }

    /// Insert a node with an ID.
    pub fn insert_node_id(&mut self, name: impl Into<SId>, id: impl Into<SId>, parent: Option<NodeRef>, field: bool) -> NodeRef {
        let node;
        if field && parent.is_some() {
            if let Some(nref) = &parent {
                if !nref.node_exists(&self) {
                    node = Node::new(name.into(), id.into(), false);
                } else {
                    node = Node::new(name.into(), id.into(), true);
                }
            } else {
                unreachable!();
            }
        } else {
            node = Node::new(name.into(), id.into(), false);
        }
        self.insert_stof_node(node, parent)
    }

    /// Insert stof node.
    /// Don't call this with nodes that already exist in the graph (have a valid ID already).
    pub fn insert_stof_node(&mut self, mut node: Node, parent: Option<NodeRef>) -> NodeRef {
        // under an object sealed with its fields (or a new root, from confined code): reported (the call fails), and
        // made for the call to finish, then removed (see take_seal_violation)
        let refused = match &parent {
            Some(parent) => self.guarding() && !self.may_add_child(parent),
            None => !self.confined.is_empty() && !self.may_add_root(),
        };
        if let Some(parent) = &parent {
            if parent.node_exists(&self) {
                node.parent = Some(parent.clone());
                node.invalidate_parent();
            } else {
                if node.parent.is_some() { node.invalidate_parent(); }
                node.parent = None;
            }
        } else {
            if node.parent.is_some() { node.invalidate_parent(); }
            node.parent = None;
        }

        let nref = node.id.clone();
        // an object named by its own new id (Ex. `new {}`) can't change what any name found before: its parent keeps
        // its stamp (see model::shape)
        let anonymous = node.name == node.id;
        node.invalidate(INVALID_NODE_NEW);
        self.nodes.insert(nref.clone(), node);

        if let Some(parent) = parent {
            let parent = if anonymous { self.nodes.get_mut(&parent) } else { parent.node_mut(self) };
            if let Some(parent) = parent {
                parent.add_child(nref.clone());
            } else {
                self.roots.insert(nref.clone());
                crate::model::shape::shape_changed(); // a new root
            }
        } else {
            self.roots.insert(nref.clone());
            crate::model::shape::shape_changed(); // a new root
        }
        if refused { Arc::make_mut(&mut self.seals).refused.push(nref.clone()); }
        nref
    }

    /// Remove an object a refused change made (see take_seal_violation), past the seal that refused it: it was never
    /// allowed to be there.
    pub(crate) fn discard_refused_node(&mut self, nref: &NodeRef) {
        let mut removed = Vec::new();
        if !self.remove_node_tree(nref, &mut removed) { return; }
        if self.guarding() {
            let ids = removed.iter().map(|node| node.id.clone()).collect::<Vec<_>>();
            self.forget_seals(&ids);
        }
        for node in removed {
            self.insert_node_deadpool(node);
        }
    }

    /// Create nodes from a named path.
    /// Param fields - if creating a new object to match the path, should it be a field (only applies to nodes that don't exist yet)?
    pub fn ensure_named_nodes(&mut self, path: impl Into<SPath>, start: Option<NodeRef>, fields: bool, custom_insert: Option<fn(&mut Self, &SId, Option<NodeRef>)->NodeRef>) -> Option<NodeRef> {
        let path: SPath = path.into();
        if path.path.is_empty() { return None; }
        if !path.names {
            return None;
        }

        // confined code: a path to an object it may reach (Ex. one it writes) goes through objects it can't
        // (Ex. root), as reading it does; what's missing is made under the last object found, if it may reach it
        if !self.confined.is_empty() {
            let mut current = start.clone();
            let mut found = 0;
            for segment in &path.path {
                match SPath::find_node(&self, (segment.clone(), true), current.clone()) {
                    Some(node) => { current = Some(node); found += 1; },
                    None => break,
                }
            }
            if found > 0 && current.as_ref().is_some_and(|node| self.confined_reaches(node)) {
                for segment in &path.path[found..] {
                    current = Some(match &custom_insert {
                        Some(custom) => custom(self, segment, current),
                        None => self.insert_node(segment, current, fields),
                    });
                }
                return current;
            }
        }

        let mut current = start;
        for segment in path.path {
            if let Some(node) = SPath::node(&self, (segment.clone(), true), current.clone()) {
                current = Some(node);
            } else {
                if let Some(custom) = &custom_insert {
                    current = Some(custom(self, &segment, current));
                } else {
                    current = Some(self.insert_node(&segment, current, fields));
                }
            }
        }
        current
    }

    /// Remove a node from the graph.
    /// May or may not remove data completely, depending on where the data is referenced.
    /// With gc, fields anywhere in the graph that hold the node (or one of its children) are removed too.
    /// Note: if you pass gc and also are managing a symbol table, you have to do gc on that table as well.
    pub fn remove_node(&mut self, nref: &NodeRef, gc: bool) -> bool {
        if self.guarding() && !self.may_remove_node(nref) { return false; }
        let mut removed = Vec::new();
        if !self.remove_node_tree(nref, &mut removed) {
            return false;
        }
        if self.guarding() {
            let ids = removed.iter().map(|node| node.id.clone()).collect::<Vec<_>>();
            self.forget_seals(&ids);
            self.forget_held();
        }
        if gc {
            // Fields holding a removed node: listed on the nodes (most objects), else found by searching the graph.
            let mut listed = Vec::new();
            let mut search = false;
            for node in &removed {
                match &node.holders {
                    FieldHolders::None => {},
                    FieldHolders::One(holder) => listed.push(holder.clone()),
                    FieldHolders::Many => search = true,
                }
            }
            let ids = removed.iter().map(|node| node.id.clone()).collect::<Vec<_>>();
            let holders = if search {
                self.fields_holding(&ids)
            } else {
                // a listed field may have been removed with the tree, or changed value since
                let holding = listed.into_iter().filter(|dref| self.data.get(dref).is_some_and(|data| {
                    Self::held_obj(data).is_some_and(|obj| ids.contains(&obj))
                })).collect::<Vec<_>>();
                #[cfg(test)]
                for dref in self.fields_holding(&ids) {
                    assert!(holding.contains(&dref), "a field holding a dropped object wasn't tracked: {}", dref.as_ref());
                }
                holding
            };
            for dref in holders {
                // Have to take the long way here as this data might have other valid nodes that reference it
                self.remove_data(&dref, None);
            }
        }
        for node in removed {
            self.insert_node_deadpool(node);
        }
        true
    }

    /// Every field in the graph that holds one of these nodes (walks all of the graph's data).
    fn fields_holding(&self, nodes: &[NodeRef]) -> Vec<DataRef> {
        let mut holders = Vec::new();
        for (dref, data) in &self.data {
            let holds = if let Some(field) = data.data.as_dyn_any().downcast_ref::<Field>() {
                // fields are most of the graph: read each value once
                matches!(&*field.value.read(), Val::Obj(nref) if nodes.contains(nref))
            } else {
                nodes.iter().any(|node| data.data.hard_node_ref(node))
            };
            if holds {
                holders.push(dref.clone());
            }
        }
        holders
    }

    /// Remove a node and its children (no gc), collecting the removed nodes (for the deadpool, after gc).
    fn remove_node_tree(&mut self, nref: &NodeRef, removed: &mut Vec<Node>) -> bool {
        if let Some(node) = self.nodes.remove(nref) {
            // Remove all data on this node
            for (_, dref) in &node.data {
                let mut remove_all = false;
                if let Some(data) = dref.data_mut(self) {
                    if data.node_removed(&node.id) {
                        remove_all = data.ref_count() < 1;
                    }
                }
                if remove_all {
                    if let Some(data) = self.data.remove(&dref) {
                        self.insert_data_deadpool(data);
                    }
                }
            }

            // Remove from parent if any (one named by its id keeps the parent's stamp: see insert_stof_node; a
            // lookup that found it read it, and finds it gone)
            if let Some(parent) = &node.parent {
                let parent = if node.name == node.id { self.nodes.get_mut(parent) } else { parent.node_mut(self) };
                if let Some(parent) = parent {
                    parent.remove_child(&node.id);
                }
            }

            // Make sure its not in the roots..
            if self.roots.remove(&node.id) { crate::model::shape::shape_changed(); }

            // Remove all children
            for child in &node.children {
                self.remove_node_tree(child, removed);
            }

            // only a type (an object with a `#[type]` attribute, see insert_type) is in the typemap: most dropped
            // objects aren't, and don't search every type
            if node.attributes.contains_key(PROTOTYPE_TYPE_ATTR.as_str()) { self.remove_type(&node.id); }
            removed.push(node);
            return true;
        }
        false
    }

    /// Give new IDs to the nodes and data in this graph whose IDs are already used in another graph, updating every
    /// reference to them (parents, children, data on nodes, object/function/data values in fields, prototypes,
    /// types, and roots). Other IDs are kept.
    /// Used before importing into a document that already has some of these IDs (Ex. a BSTF export of the same
    /// document), so the import adds new objects instead of overwriting existing ones.
    pub fn reassign_ids_used_in(&mut self, other: &Self) {
        self.reassign_ids(other, FxHashMap::default());
    }

    /// Get this graph (just loaded, Ex. from BSTF) ready to merge into another, each source object (one of this
    /// graph's) into its destination. An object field continues into the object the destination already has by that
    /// name, as parsing source does, so nothing only the destination has is lost: this graph's object takes that
    /// object's ID, and `absorb_external_node` merges objects with the same ID.
    /// With `copy`, other IDs the destination graph already uses are replaced with new ones (see
    /// `reassign_ids_used_in`); without, an object with the same ID is the same object, whatever it's named.
    pub(crate) fn merge_ids(&mut self, other: &Self, sources: &[(NodeRef, NodeRef)], copy: bool) {
        let mut merged: FxHashMap<NodeRef, NodeRef> = FxHashMap::default();
        let mut taken: FxHashSet<NodeRef> = FxHashSet::default();
        let mut pending = Vec::new();
        for (source, dest) in sources {
            merged.insert(source.clone(), dest.clone());
            taken.insert(dest.clone());
            pending.push((source.clone(), dest.clone()));
        }
        while let Some((source, dest)) = pending.pop() {
            let named: FxHashMap<String, NodeRef> = dest.node(other).map(|node| node.named_children(other).into_iter().collect()).unwrap_or_default();
            for (name, child) in source.node(self).map(|node| node.named_children(self)).unwrap_or_default() {
                if merged.contains_key(&child) { continue; }
                let existing = if !copy && other.nodes.contains_key(&child) {
                    Some(child.clone())
                } else {
                    named.get(&name).filter(|existing| copy || !self.nodes.contains_key(*existing)).cloned()
                };
                let Some(existing) = existing else { continue };
                if !taken.insert(existing.clone()) { continue; }
                if existing != child {
                    // merged by the name of its field: the destination's object keeps its own name
                    if let (Some(node), Some(existing)) = (self.nodes.get_mut(&child), existing.node(other)) { node.name = existing.name.clone(); }
                }
                merged.insert(child.clone(), existing.clone());
                pending.push((child, existing));
            }
        }
        if copy {
            self.reassign_ids(other, merged);
        } else {
            merged.retain(|from, to| from != to);
            self.replace_ids(merged, FxHashMap::default());
        }
    }

    /// Give new IDs to what's already used in another graph (see `reassign_ids_used_in`), except objects given one.
    fn reassign_ids(&mut self, other: &Self, mut node_ids: FxHashMap<NodeRef, NodeRef>) {
        for id in self.nodes.keys() {
            if other.nodes.contains_key(id) && !node_ids.contains_key(id) { node_ids.insert(id.clone(), SId::default()); }
        }
        let data_ids = self.data.keys().filter(|id| other.data.contains_key(*id)).map(|id| (id.clone(), SId::default())).collect();
        self.replace_ids(node_ids, data_ids);
    }

    /// Replace the IDs of nodes and data, and every reference to them.
    fn replace_ids(&mut self, node_ids: FxHashMap<NodeRef, NodeRef>, data_ids: FxHashMap<DataRef, DataRef>) {
        crate::model::shape::shape_changed();
        if node_ids.is_empty() && data_ids.is_empty() {
            return;
        }
        let node_id = |id: &NodeRef| node_ids.get(id).cloned().unwrap_or_else(|| id.clone());
        let data_id = |id: &DataRef| data_ids.get(id).cloned().unwrap_or_else(|| id.clone());

        let mut nodes = FxHashMap::default();
        for (_, mut node) in std::mem::take(&mut self.nodes) {
            node.id = node_id(&node.id);
            node.parent = node.parent.as_ref().map(|parent| node_id(parent));
            node.children = node.children.iter().map(|child| node_id(child)).collect();
            for dref in node.data.values_mut() {
                *dref = data_id(dref);
            }
            node.holders = FieldHolders::Many;
            nodes.insert(node.id.clone(), node);
        }
        self.nodes = nodes;

        let mut all_data = FxHashMap::default();
        for (_, mut data) in std::mem::take(&mut self.data) {
            data.id = data_id(&data.id);
            data.nodes = data.nodes.iter().map(|nref| node_id(nref)).collect();
            if let Some(field) = data.data.as_mut_dyn_any().downcast_mut::<Field>() {
                Self::reassign_val_ids(&mut field.value.write(), &node_id, &data_id);
                if let Some(vtype) = &mut field.value.vtype {
                    if let Type::Obj(proto) = vtype.as_ref() {
                        *vtype = Arc::new(Type::Obj(node_id(proto)));
                    }
                }
            } else if let Some(proto) = data.data.as_mut_dyn_any().downcast_mut::<Prototype>() {
                proto.node = node_id(&proto.node);
            }
            all_data.insert(data.id.clone(), data);
        }
        self.data = all_data;

        self.roots = self.roots.iter().map(|root| node_id(root)).collect();
        for nodes in self.typemap.values_mut() {
            *nodes = nodes.iter().map(|nref| node_id(nref)).collect();
        }
    }

    /// Update the object, function, and data references in a value (and inside its collections).
    fn reassign_val_ids(val: &mut Val, node_id: &impl Fn(&NodeRef) -> NodeRef, data_id: &impl Fn(&DataRef) -> DataRef) {
        let inner = |item: &mut Item| Self::reassign_val_ids(&mut item.write(), node_id, data_id);
        match val {
            Val::Obj(nref) => *nref = node_id(nref),
            Val::Fn(FnRef { dref, .. }) | Val::Data(dref) => *dref = data_id(dref),
            Val::List(vals) | Val::Tup(vals) => vals.iter_mut().for_each(inner),
            Val::Set(vals) => {
                // ordered by value: rebuild with the updated items
                *vals = vals.iter().cloned().map(|mut item| { inner(&mut item); item }).collect();
            },
            Val::Map(map) => {
                *map = map.iter().map(|(key, value)| {
                    let (mut key, mut value) = (key.clone(), value.clone());
                    inner(&mut key);
                    inner(&mut value);
                    (key, value)
                }).collect();
            },
            _ => {},
        }
    }

    /// All child nodes for a given node.
    pub fn all_child_nodes(&self, nref: &NodeRef, include_self: bool) -> FxHashSet<NodeRef> {
        let mut set = FxHashSet::default();
        if include_self { set.insert(nref.clone()); }
        if let Some(node) = nref.node(self) {
            for child in &node.children {
                set.insert(child.clone());
                for id in self.all_child_nodes(child, false) {
                    set.insert(id);
                }
            }
        }
        set
    }

    /// Move a node to another node.
    /// Since this is a DAG, destination cannot be a descendant of the source (branch loss) - this function checks for this.
    /// Moving a node to the parent it already has changes nothing (and returns true).
    pub fn move_node(&mut self, source: &NodeRef, dest: &NodeRef) -> bool {
        if source == dest || !source.node_exists(&self) || !dest.node_exists(&self) || dest.child_of(&self, source) {
            return false;
        }
        if self.guarding() && (!self.may_move_node(source) || !self.may_add_child(dest)) { return false; }
        if source.node_parent(&self).as_ref() == Some(dest) {
            // Already there: the steps below would add it to dest, then remove it from its old parent (dest),
            // leaving a node whose parent no longer lists it (unreachable, and never dropped).
            return true;
        }

        // Add source as a child of dest
        if let Some(dest) = dest.node_mut(self) {
            dest.add_child(source.clone());
        }

        // Change parent on the source to the new destination
        let mut old_parent = None;
        if let Some(node) = source.node_mut(self) {
            old_parent = node.parent.clone();
            node.parent = Some(dest.clone());
            node.invalidate_parent();
        }

        // Remove the source from the old parent if any
        if let Some(old) = old_parent {
            if let Some(old) = old.node_mut(self) {
                old.remove_child(source);
            }
        } else {
            // Remove from the roots of the graph if no parent
            if self.roots.remove(source) { crate::model::shape::shape_changed(); }
        }

        true
    }

    /// Absorb the data and optionally, the children of an external node within another graph.
    pub fn absorb_external_node(&mut self, other: &Self, node: &Node, on: &NodeRef, children_too: bool) {
        for (_, dref) in &node.data {
            if let Some(data) = dref.data(other) {
                let mut data_clone = data.clone();
                data_clone.invalidate_nodes();

                // Make sure to only bring over the nodes that exist on this graph
                let mut new_nodes = FxHashSet::default();
                for nref in &data.nodes {
                    if nref.node_exists(&self) {
                        new_nodes.insert(nref.clone());
                    }
                }
                // Data this graph has too stays on the objects it's on here
                if let Some(existing) = dref.data(self) {
                    new_nodes.extend(existing.nodes.iter().cloned());
                }
                data_clone.nodes = new_nodes;

                // Renamed there: it's under its new name only
                let renamed = dref.data_name(self).filter(|name| *name != data_clone.name);
                if self.insert_data(on, data_clone).is_some() {
                    if let (Some(old), Some(node)) = (renamed, on.node_mut(self)) {
                        if node.data.get(old.as_ref()) == Some(dref) { node.data.shift_remove(old.as_ref()); }
                    }
                }
            }
        }
        if children_too {
            for nref in &node.children {
                if let Some(child) = nref.node(other) {
                    self.insert_external_node(other, child, Some(on.clone()), None, None);
                }
            }
        }
    }
    
    /// Insert an external node (cloned), contained within another graph.
    pub fn insert_external_node(&mut self, other: &Self, node: &Node, parent: Option<NodeRef>, rename: Option<SId>, field: Option<bool>) -> bool {
        if let Some(parent) = &parent {
            if !parent.node_exists(&self) {
                return false; // specified a parent that doesn't exist (instead of creating a root)
            }
        }
        
        // The same object (or one merged with it, see `merge_ids`) is already here: merge into it
        if node.id.node_exists(&self) {
            return self.merge_external_node(other, node, parent, rename, field);
        }

        // Clone the node, rename, insert, and insert all children
        // All nodes will be inserted before data gets inserted, for contains checks
        let mut cloned = node.clone();
        cloned.holders = FieldHolders::Many; // fields in the other graph tracked it
        if let Some(new_name) = rename {
            cloned.name = new_name;
        }
        if let Some(field) = field {
            if field {
                cloned.make_field();
            } else {
                cloned.not_field();
            }
        }
        let inserted = self.insert_stof_node(cloned, parent);
        for nref in &node.children {
            if let Some(child) = nref.node(other) {
                self.insert_external_node(other, child, Some(inserted.clone()), None, field);
            }
        }

        // Add all data from node to the inserted node
        for (_, dref) in &node.data {
            if let Some(data) = dref.data(other) {
                let mut data_clone = data.clone();
                data_clone.invalidate_nodes();

                // Make sure to only bring over the nodes that exist on this graph
                let mut new_nodes = FxHashSet::default();
                for nref in &data.nodes {
                    if nref.node_exists(&self) {
                        new_nodes.insert(nref.clone());
                    }
                }
                data_clone.nodes = new_nodes;
                
                self.insert_data(&inserted, data_clone);
            } else if let Some(ins) = inserted.node_mut(self) {
                ins.remove_data(dref);
            }
        }

        true
    }

    /// Merge an external node into the node this graph has with the same ID: what the external node has is added, or
    /// replaces what has the same name, and what only this graph's node has stays.
    fn merge_external_node(&mut self, other: &Self, node: &Node, parent: Option<NodeRef>, rename: Option<SId>, field: Option<bool>) -> bool {
        crate::model::shape::shape_changed();
        let id = node.id.clone();
        if let Some(parent) = parent {
            if id.node_parent(self).as_ref() != Some(&parent) && !self.move_node(&id, &parent) { return false; }
            let name = rename.unwrap_or_else(|| node.name.clone());
            if id.node_name(self).is_some_and(|current| current != name) { id.rename_node(self, name); }
        }

        let mut attributes = node.attributes.clone();
        match field {
            Some(true) => { attributes.insert(FIELD_NODE_ATTR.to_string(), Val::Null); },
            Some(false) => { attributes.remove(FIELD_NODE_ATTR.as_str()); },
            None => {},
        }
        if let Some(existing) = id.node(self) {
            attributes.retain(|name, value| existing.attributes.get(name) != Some(value));
        }
        if !attributes.is_empty() && self.may_change_node(&id) {
            if let Some(existing) = id.node_mut(self) {
                for (name, value) in attributes { existing.insert_attribute(name, value); }
            }
        }

        self.absorb_external_node(other, node, &id, true);
        true
    }


    /*****************************************************************************
     * Data.
     *****************************************************************************/
    
    /// Insert data into the graph and onto a node.
    /// Data in the graph must be associated with a node.
    /// Will overwrite data with the same ID if already in the graph.
    pub fn insert_data(&mut self, node: &NodeRef, mut data: Data) -> Option<DataRef> {
        if self.guarding() {
            let name = data.name.to_string();
            if !self.may_insert(node, &name, &data) { return None; }
        }
        let mut res = None;
        let mut replaced = None;
        if let Some(node) = node.node_mut(self) {
            let dref = data.id.clone();
            if let Some(old) = node.add_data(data.name.to_string(), dref.clone()) {
                if old != dref {
                    replaced = Some(old);
                }
            }

            data.node_added(node.id.clone());
            let held = Self::held_obj(&data);
            self.data.insert(dref.clone(), data);
            if let Some(obj) = held { self.add_field_holder(&obj, Some(&dref)); }
            res = Some(dref);
        }
        if let Some(old) = replaced {
            let mut remove_all = false;
            if let Some(data) = old.data_mut(self) {
                if data.node_removed(&node) {
                    remove_all = data.ref_count() < 1;
                }
            }
            if remove_all {
                if let Some(data) = self.data.remove(&old) {
                    self.insert_data_deadpool(data);
                }
            }
        }
        res
    }

    /// Attach an existing data ref to a node in this graph.
    pub fn attach_data(&mut self, node: &NodeRef, data: &DataRef) -> bool {
        if !node.node_exists(&self) { return false; }
        // sealed data (or a function from untrusted source not sealed yet) stays where it is: on another object, that
        // object's own scans (Ex. other.funcs()) would list code from somewhere else
        if self.guarding() && (self.seals.held.contains_key(data) || self.sealed_anywhere(data)) {
            let name = data.data_name(self).map(|name| name.to_string()).unwrap_or_default();
            return self.refuse(format!("'{name}' is sealed and can't be attached to another object"));
        }
        if self.guarding() && self.seals.nodes.contains_key(node) {
            let Some(existing) = data.data(self).cloned() else { return false };
            let name = existing.name.to_string();
            let mut probe = existing;
            probe.id = DataRef::from("__attach__"); // only the name and kind matter here
            if !self.may_insert(node, &name, &probe) { return false; }
        }

        let name;
        if let Some(data) = data.data_mut(self) {
            name = data.name.clone();
            data.node_added(node.clone());
        } else {
            return false;
        }

        let mut replaced = None;
        if let Some(node) = node.node_mut(self) {
            if let Some(old) = node.add_data(name.to_string(), data.clone()) {
                if &old != data {
                    replaced = Some(old);
                }
            }
        }
        if let Some(old) = replaced {
            let mut remove_all = false;
            if let Some(data) = old.data_mut(self) {
                if data.node_removed(&node) {
                    remove_all = data.ref_count() < 1;
                }
            }
            if remove_all {
                if let Some(data) = self.data.remove(&old) {
                    self.insert_data_deadpool(data);
                }
            }
        }
        true
    }

    /// Remove data from this graph.
    /// If given a node to remove from, the data will only be removed from that node.
    /// Otherwise, it will be removed from the entire graph.
    /// If a node is given and it is the only one referencing the data, the data will be removed completely.
    pub fn remove_data(&mut self, data: &DataRef, node: Option<NodeRef>) -> bool {
        if self.guarding() && !self.may_remove(data, node.as_ref()) { return false; }
        let mut remove_all = true;
        let mut res = false;

        if let Some(node) = node {
            remove_all = false;
            if let Some(node) = node.node_mut(self) {
                remove_all = node.remove_data(data);
            }
            if remove_all {
                res = true;
                remove_all = false;
                if let Some(data) = data.data_mut(self) {
                    if data.node_removed(&node) {
                        remove_all = data.ref_count() < 1;
                    }
                }
            }
        }

        if remove_all {
            // remove from all nodes that reference this data
            let mut nodes = Default::default();
            if let Some(data) = data.data(&self) {
                nodes = data.nodes.clone();
            }
            for node in nodes {
                if let Some(node) = node.node_mut(self) {
                    node.remove_data(data);
                }
            }

            if let Some(data) = self.data.remove(data) {
                res = true;
                self.insert_data_deadpool(data);
            } else {
                res = false;
            }
        }
        res
    }

    /// Rename data.
    /// Make sure anytime you change the name of data, it's through this function.
    /// Will change the name of the data, but also all of the names in each node (for fast search by name).
    pub fn rename_data(&mut self, data: &DataRef, name: impl Into<SId>) -> bool {
        let new_name: SId = name.into();
        if self.guarding() {
            if !self.may_change(data) { return false; }
            // renaming onto a sealed name would replace it
            let nodes = data.data(self).map(|d| d.nodes.clone()).unwrap_or_default();
            for nref in nodes {
                if let Some(existing) = nref.node(self).and_then(|n| n.data.get(new_name.as_ref())).cloned() {
                    if &existing != data && self.sealed_data(&nref, &existing) {
                        return self.refuse(format!("'{new_name}' is sealed and can't be replaced"));
                    }
                }
            }
        }
        let mut old_name = SId::from(ROOT_NODE_NAME);
        let mut nodes = FxHashSet::default();
        if let Some(data) = data.data_mut(self) {
            old_name = data.name.clone();
            if !data.set_name(new_name.clone()) {
                return false;
            }
            nodes = data.nodes.clone();
        }
        for nref in nodes {
            let mut replaced = None;
            if let Some(node) = nref.node_mut(self) {
                if let Some(index) = node.data.get_index_of(old_name.as_ref()) {
                    if let Some(replaced_val) = node.data.shift_remove(new_name.as_ref()) {
                        if &replaced_val != data {
                            replaced = Some(replaced_val);
                        }
                    }
                    let _ = node.data.replace_index(index, new_name.to_string());
                }
            }
            if let Some(old) = replaced {
                let mut remove_all = false;
                if let Some(data) = old.data_mut(self) {
                    if data.node_removed(&nref) {
                        remove_all = data.ref_count() < 1;
                    }
                }
                if remove_all {
                    if let Some(data) = self.data.remove(&old) {
                        self.insert_data_deadpool(data);
                    }
                }
            }
        }
        true
    }

    /// Set an attribute (`Some(value)`) or remove it (`None`) on an object (`Ok(node)`) or a field or function
    /// (`Err(data)`). Returns whether anything changed: false for a target that doesn't exist, or for removing an
    /// attribute it doesn't have. Attributes are behavior (they decide what runs, what's readonly or private, how a
    /// value is exported), so on a sealed object they never change, even when its fields may: `Error::Sealed`.
    pub fn set_attribute(&mut self, target: Result<NodeRef, DataRef>, name: &str, value: Option<Val>) -> Result<bool, Error> {
        match target {
            Ok(node) => {
                if !node.node_exists(self) { return Ok(false); }
                if self.guarding() && !self.may_change_node(&node) {
                    return Err(Error::Sealed(self.take_seal_violation().unwrap_or_default()));
                }
                let Some(node) = node.node_mut(self) else { return Ok(false) };
                let changed = match value {
                    Some(value) => { node.attributes.insert(name.to_string(), value); true },
                    None => node.attributes.remove(name).is_some(),
                };
                if changed { node.invalidate(INVALID_NODE_ATTRS); }
                Ok(changed)
            },
            Err(dref) => {
                if !dref.data_exists(self) { return Ok(false); }
                if self.guarding() {
                    let sealed = dref.data(self).is_some_and(|data| data.nodes.iter().any(|node| self.seals.nodes.contains_key(node)));
                    if sealed {
                        let what = dref.data_name(self).map(|name| name.to_string()).unwrap_or_default();
                        return Err(Error::Sealed(format!("'{what}' is sealed and its attributes can't change")));
                    }
                }
                let Some(data) = dref.data_mut(self) else { return Ok(false) };
                let apply = |attributes: &mut FxHashMap<String, Val>| match value {
                    Some(value) => { attributes.insert(name.to_string(), value); true },
                    None => attributes.remove(name).is_some(),
                };
                let changed = if let Some(field) = data.get_mut::<Field>() {
                    apply(&mut field.attributes)
                } else if let Some(func) = data.get_mut::<crate::model::Func>() {
                    apply(&mut func.attributes)
                } else {
                    return Ok(false); // other data has no attributes
                };
                if changed { data.invalidate_value(); }
                Ok(changed)
            },
        }
    }

    /// Insert Stof data.
    /// Will create a Data wrapper (optionally provide ID/ref).
    /// Name needs to be unique for the node. For an anonymous option, create an ID and use it for both the name and ID.
    pub fn insert_stof_data(&mut self, node: &NodeRef, name: impl Into<SId>, stof_data: Box<dyn StofData>, id: Option<DataRef>) -> Option<DataRef> {
        let mut rf = DataRef::default();
        if let Some(aid) = id {
            rf = aid;
        }
        let data = Data::new(rf, name.into(), stof_data);
        self.insert_data(node, data)
    }

    #[inline]
    /// Set Stof data.
    pub fn set_stof_data(&mut self, data: &DataRef, stof_data: Box<dyn StofData>) -> bool {
        if self.guarding() && !self.may_change(data) { return false; }
        if let Some(existing) = data.data_mut(self) {
            existing.set(stof_data);
            if let Some(obj) = Self::held_obj(existing) { self.add_field_holder(&obj, Some(data)); }
            true
        } else {
            false
        }
    }

    /// The object a field holds, if this data is a field whose value is an object.
    fn held_obj(data: &Data) -> Option<NodeRef> {
        data.data.as_dyn_any().downcast_ref::<Field>().and_then(|field| field.value.try_obj())
    }

    /// Record that a field holds this object (None when the holder isn't known, Ex. a variable that may be a field).
    /// Dropping the object then removes the field directly instead of searching the whole graph.
    pub fn add_field_holder(&mut self, obj: &NodeRef, holder: Option<&DataRef>) {
        // bookkeeping for drops, which never changes what a name finds (so the object keeps its stamp)
        if let Some(node) = self.nodes.get_mut(obj) {
            node.holders.add(holder);
        }
    }

    #[inline]
    /// Get Stof data.
    pub fn get_stof_data<T: Any>(&self, data: &DataRef) -> Option<&T> {
        if let Some(data) = data.data(self) {
            data.get::<T>()
        } else {
            None
        }
    }

    #[inline]
    /// A field to give a new value, for an assignment (which counts the change itself, see `Variable::set` and
    /// `model::shape`): the same checks as `get_mut_stof_data`, without counting a change to what names find.
    pub(crate) fn field_mut_quiet(&mut self, data: &DataRef) -> Option<&mut crate::model::Field> {
        if self.guarding() && !self.may_change(data) { return None; }
        data.data_mut_quiet(self).and_then(|data| data.get_mut::<crate::model::Field>())
    }

    #[inline]
    /// Mark a field's value changed (dirty), which never changes what a name finds.
    pub(crate) fn invalidate_field_value(&mut self, data: &DataRef) {
        if let Some(data) = data.data_mut_quiet(self) { data.invalidate_value(); }
    }

    #[inline]
    /// Get mutable Stof data.
    pub fn get_mut_stof_data<T: Any>(&mut self, data: &DataRef) -> Option<&mut T> {
        if self.guarding() && !self.may_change(data) { return None; }
        if let Some(data) = data.data_mut(self) {
            data.get_mut::<T>()
        } else {
            None
        }
    }


    /*****************************************************************************
     * Dump this graph (debugging).
     *****************************************************************************/
    
    /// Dump this graph for debugging.
    pub fn dump(&self, data: bool) {
        println!("Dump Graph: {}", &self.id.as_ref().red());
        for root_ref in &self.roots {
            if let Some(root) = root_ref.node(self) {
                println!("{}", root.dump(self, 0, data));
            }
        }
        println!("End Dump");
    }


    /*****************************************************************************
     * Flush & Validate.
     *****************************************************************************/
    
    /// Flush node deadpool.
    /// These are nodes that have been removed from this graph.
    /// This empties the deadpool and returns all removed nodes as a completely detached vector.
    pub fn flush_node_deadpool(&mut self) -> Vec<Node> {
        let mut nodes = Vec::with_capacity(self.node_deadpool.len());
        for (_, node) in self.node_deadpool.drain() { nodes.push(node); }
        self.node_deadpool.shrink_to_fit();
        self.nodes.shrink_to_fit();
        nodes
    }

    /// Clear the node deadpool and release its memory.
    pub fn clear_node_deadpool(&mut self) {
        self.node_deadpool = FxHashMap::default();
        self.nodes.shrink_to_fit();
    }

    /// Flush data deadpool.
    /// These are the individual data elements that have been removed from this graph.
    /// This empties the deadpool and returns all removed data as a completely detached vector.
    pub fn flush_data_deadpool(&mut self) -> Vec<Data> {
        let mut datas = Vec::with_capacity(self.data_deadpool.len());
        for (_, data) in self.data_deadpool.drain() { datas.push(data); }
        self.data_deadpool.shrink_to_fit();
        self.data.shrink_to_fit();
        datas
    }

    /// Clear data deadpool and release its memory.
    pub fn clear_data_deadpool(&mut self) {
        self.data_deadpool = FxHashMap::default();
        self.data.shrink_to_fit();
    }

    /// Collects dirty nodes for validation as a group.
    /// Optionally provide a set of symbols to filter "how" that node is dirty.
    pub fn dirty_nodes(&self, symbols: Option<FxHashSet<ArcStr>>) -> FxHashSet<NodeRef> {
        let mut dirty = FxHashSet::default();
        for (_, node) in &self.nodes {
            if node.any_dirty() {
                if let Some(sym) = &symbols {
                    for sy in sym {
                        if node.dirty(sy) {
                            dirty.insert(node.id.clone());
                            break;
                        }
                    }
                } else {
                    dirty.insert(node.id.clone());
                }
            }
        }
        dirty
    }

    /// Collects dirty data for validation as a group.
    /// Optionally provide a set of symbols to filter "how" that data is dirty.
    pub fn dirty_data(&self, symbols: Option<FxHashSet<ArcStr>>) -> FxHashSet<NodeRef> {
        let mut dirty = FxHashSet::default();
        for (_, data) in &self.data {
            if data.any_dirty() {
                if let Some(sym) = &symbols {
                    for sy in sym {
                        if data.dirty(sy) {
                            dirty.insert(data.id.clone());
                            break;
                        }
                    }
                } else {
                    dirty.insert(data.id.clone());
                }
            }
        }
        dirty
    }

    /// Flush this graph.
    /// This operation clears both deadpools, validates all nodes, and validates all data.
    pub fn flush(&mut self) {
        self.clear_node_deadpool();
        self.clear_data_deadpool();
        for nref in self.dirty_nodes(None) {
            if let Some(node) = nref.node_mut(self) {
                node.validate_clear();
            }
        }
        for dref in self.dirty_data(None) {
            if let Some(data) = dref.data_mut(self) {
                data.validate_clear();
            }
        }
    }

    /// Flush join.
    /// Joins another graph with this one via flushed nodes and data.
    pub fn flush_join(&mut self, other: &Self, gc_removed_nodes: bool) {
        crate::model::shape::shape_changed();
        // Delete nodes that have been deleted in other first
        for (id, _) in &other.node_deadpool {
            self.remove_node(id, gc_removed_nodes);
        }

        // Delete data that has been deleted in other next
        for (id, _) in &other.data_deadpool {
            self.remove_data(id, None);
        }

        // Update nodes in this graph that have been modified or inserted in other
        for nref in other.dirty_nodes(None) {
            if let Some(changed_node) = nref.node(other) {
                if let Some(existing) = nref.node_mut(self) {
                    if changed_node.name.as_str() != &ROOT_NODE_NAME {
                        existing.name = changed_node.name.clone();
                    }
                    existing.parent = changed_node.parent.clone();
                    existing.children = changed_node.children.clone();
                    existing.data = changed_node.data.clone();
                    existing.attributes = changed_node.attributes.clone();
                } else {
                    let mut inserted = changed_node.clone();
                    inserted.holders = FieldHolders::Many; // tracked by the other graph
                    self.nodes.insert(inserted.id.clone(), inserted);
                }
            }
        }

        // Update data in this graph that have been modified or inserted in other
        for dref in other.dirty_data(None) {
            if let Some(changed_data) = dref.data(other) {
                if let Some(existing) = dref.data_mut(self) {
                    existing.name = changed_data.name.clone();
                    existing.nodes = changed_data.nodes.clone();
                    existing.data = changed_data.data.clone();
                } else {
                    self.data.insert(changed_data.id.clone(), changed_data.clone());
                }
                if let Some(obj) = Self::held_obj(changed_data) { self.add_field_holder(&obj, Some(&dref)); }
            }
        }
    }

    /// Clone this graph with a given context.
    pub fn context_clone(&self, context: FxHashSet<NodeRef>) -> Self {
        let mut clone = Self::default();
        
        // Get a high-level snapshot of the nodes to add
        // This removes any children from within the context, because insert external adds child nodes
        let mut snapshot = FxHashSet::default();
        for a in &context {
            let mut is_child = false;
            for b in &context {
                if a != b && a.child_of(self, b) {
                    is_child = true;
                    break;
                }
            }
            if !is_child {
                snapshot.insert(a);
            }
        }

        // Add nodes from self that meet the snapshot into the cloned graph
        for nref in &snapshot {
            if let Some(node) = nref.node(self) {
                let mut parent = None;
                if let Some(prnt) = &node.parent {
                    if snapshot.contains(prnt) {
                        parent = Some(prnt.clone());
                    }
                }
                clone.insert_external_node(self, node, parent, None, None);
            }
        }

        // Make sure the main root has the name "root"
        let mut found_root = false;
        let mut new_roots = FxHashSet::default();
        let mut stof_node = None;
        for nref in &clone.roots {
            if let Some(node) = nref.node(&clone) {
                if node.name.as_str() == &ROOT_NODE_NAME {
                    new_roots.insert(nref.clone());
                    found_root = true;
                } else if node.name.as_ref() == "__stof__" {
                    stof_node = Some(nref.clone());
                } else {
                    new_roots.insert(nref.clone());
                }
            }
        }
        if !found_root {
            for rt in &new_roots {
                rt.rename_node(&mut clone, ROOT_NODE_NAME);
                break;
            }
        }
        clone.roots = new_roots;
        
        if let Some(srt) = stof_node {
            clone.roots.insert(srt);
        }

        // Add types that are in the clone
        for (k, v) in &self.typemap {
            let mut set = FxHashSet::default();
            for nref in v {
                if nref.node_exists(&clone) {
                    set.insert(nref.clone());
                }
            }
            if set.len() > 0 {
                clone.typemap.insert(k.clone(), set);
            }
        }

        clone
    }

    /// Garbage collect for the graph and table, optionally flushing the deadpools.
    /// Remove variables in the symbol table that no longer reference a valid object or data
    /// Remove data that has any hard references to a dead node
    ///
    /// Ex. gc_table(table, true) - will clear the deadpools
    pub fn gc_table(&mut self, table: &mut SymbolTable, flush_deadpools: bool) {
        // For each node that has been removed, remove all data that has a
        // hard reference to those nodes.
        if !self.node_deadpool.is_empty() {
            let mut to_remove = Vec::new(); // data IDs that have hard refs to dead nodes
            for (dref, data) in &self.data {
                for (dnref, _) in &self.node_deadpool {
                    if data.data.hard_node_ref(dnref) {
                        to_remove.push(dref.clone());
                    }
                }
            }
            for id in to_remove {
                // Have to take the long way here as other valid nodes might be referencing this data
                self.remove_data(&id, None);
            }

            for (dnref, _) in &self.node_deadpool {
                table.gc_node(dnref);
            }
        }

        // For each data that has been removed, remove all references in the table
        for (did, _data) in &self.data_deadpool {
            table.gc_data(did);
        }

        if flush_deadpools {
            self.clear_node_deadpool();
            self.clear_data_deadpool();
        }
    }


    /*****************************************************************************
     * Formats.
     *****************************************************************************/
    
    /// Load standard (included) formats.
    pub fn load_std_formats(&mut self) {
        #[cfg(feature = "stof_std")]
        {
            self.load_format(Arc::new(StofFormat{}));
            self.load_format(Arc::new(BstfFormat{}));
            self.load_format(Arc::new(MdDocsFormat{}));
            self.load_format(Arc::new(JsonFormat{}));
            self.load_format(Arc::new(TomlFormat{}));
            self.load_format(Arc::new(YamlFormat{}));
            self.load_format(Arc::new(TextFormat{}));
            self.load_format(Arc::new(MdFormat{}));
            self.load_format(Arc::new(BytesFormat{}));
            self.load_format(Arc::new(UrlEncodedFormat{}));
            self.load_format(Arc::new(HtmlFormat{}));
            self.load_format(Arc::new(XmlFormat{}));
        }

        #[cfg(feature = "pkg")]
        self.load_format(Arc::new(StofPackageFormat::default()));

        #[cfg(feature = "pdf")]
        self.load_format(Arc::new(PdfFormat{}));

        #[cfg(feature = "image")]
        load_image_formats(self);
        
        #[cfg(feature = "docx")]
        self.load_format(Arc::new(DocxFormat{}));
    }
    
    /// Load a format.
    pub fn load_format(&mut self, format: Arc<dyn Format>) {
        for id in format.identifiers() {
            self.formats.insert(id, format.clone());
        }
    }

    #[inline(always)]
    /// Get a format.
    pub fn get_format(&self, id: &str) -> Option<Arc<dyn Format>> {
        self.formats.get(id).cloned()
    }

    /// Get a format by content type. Parameters are ignored and case doesn't matter
    /// (Ex. "application/json; charset=utf-8" is the json format).
    pub fn get_format_by_content_type(&self, id: &str) -> Option<Arc<dyn Format>> {
        let media_type = id.split(';').next().unwrap_or_default().trim();
        for (_, fmt) in &self.formats {
            if fmt.content_type().eq_ignore_ascii_case(media_type) {
                return Some(fmt.clone());
            }
        }
        None
    }

    /// Remove this format completely, even if it has other identifiers.
    /// Returns true if the format was found and removed completely.
    pub fn remove_format(&mut self, id: &str) -> bool {
        if let Some(format) = self.formats.remove(id) {
            for id in format.identifiers() {
                self.formats.remove(&id);
            }
            true
        } else {
            false
        }
    }

    /// Remove a single format ID.
    /// Returns true if the format was completely removed in all of its identifiers.
    pub fn remove_format_id(&mut self, id: &str) -> bool {
        if let Some(format) = self.formats.remove(id) {
            for id in format.identifiers() {
                if self.formats.contains_key(&id) {
                    return false;
                }
            }
            return true;
        }
        false
    }

    /// Available format identifiers.
    pub fn available_formats(&self) -> FxHashSet<String> {
        let mut formats = FxHashSet::default();
        for (id, _) in &self.formats {
            formats.insert(id.clone());
        }
        formats
    }

    /// Binary import into this graph, using a loaded format.
    pub fn binary_import(&mut self, format: &str, bytes: Bytes, node: Option<NodeRef>, profile: &Profile) -> Result<(), Error> {
        let id = format;
        let res = if let Some(format) = self.get_format(id) {
            format.binary_import(self, id, bytes, node, profile)
        } else if let Some(format) = self.get_format_by_content_type(id) {
            format.binary_import(self, id, bytes, node, profile)
        } else if let Some(format) = self.get_format("bytes") {
            format.binary_import(self, id, bytes, node, profile)
        } else {
            Err(Error::GraphFormatNotFound)
        };
        self.sealed_result(res)
    }

    /// An import (or other host change) that a seal refused part of fails with why.
    fn sealed_result(&mut self, res: Result<(), Error>) -> Result<(), Error> {
        match self.take_seal_violation() {
            Some(why) if res.is_ok() => Err(Error::Sealed(why)),
            _ => res,
        }
    }

    /// Import a string into this graph, using a loaded format.
    pub fn string_import(&mut self, format: &str, src: &str, node: Option<NodeRef>, profile: &Profile) -> Result<(), Error> {
        let id = format;
        let res = if let Some(format) = self.get_format(id) {
            format.string_import(self, id, src, node, profile)
        } else if let Some(format) = self.get_format_by_content_type(id) {
            format.string_import(self, id, src, node, profile)
        } else if let Some(format) = self.get_format("text") {
            format.string_import(self, id, src, node, profile)
        } else {
            Err(Error::GraphFormatNotFound)
        };
        self.sealed_result(res)
    }

    /// File import into this graph, using a loaded format.
    pub fn file_import(&mut self, format: &str, path: &str, node: Option<NodeRef>, profile: &Profile) -> Result<(), Error> {
        let id = format;
        if let Some(format) = self.get_format(id) {
            format.file_import(self, id, path, node, profile)
        } else {
            Err(Error::GraphFormatNotFound)
        }
    }

    /// String export.
    pub fn string_export(&self, format: &str, node: Option<NodeRef>) -> Result<String, Error> {
        self.confined_export(&node)?;
        let id = format;
        if let Some(format) = self.get_format(id) {
            format.string_export(self, id, node)
        } else if let Some(format) = self.get_format_by_content_type(id) {
            format.string_export(self, id, node)
        } else {
            Err(Error::GraphFormatNotFound)
        }
    }

    /// String export that calls the format's computed values first (Ex. `#[attr]` functions in html), like
    /// `stringify` in Stof. The functions run in a runtime of their own, so an async host function can't finish
    /// here: for those, call `stringify` from Stof instead (Ex. in an async host call).
    pub fn stringify(&mut self, format: &str, node: Option<NodeRef>) -> Result<String, Error> {
        if !self.export_computes(format, &node) {
            return self.string_export(format, node);
        }
        match Runtime::eval(self, Self::export_instruction(format, node, false))? {
            Val::Str(src) => Ok(src.to_string()),
            _ => Err(Error::StdStringify("the export didn't produce a string".into())),
        }
    }

    /// Binary export that calls the format's computed values first (see `stringify`).
    pub fn blobify(&mut self, format: &str, node: Option<NodeRef>) -> Result<Bytes, Error> {
        if !self.export_computes(format, &node) {
            return self.binary_export(format, node);
        }
        match Runtime::eval(self, Self::export_instruction(format, node, true))? {
            Val::Blob(bytes) => Ok(bytes),
            _ => Err(Error::StdBlobify("the export didn't produce a blob".into())),
        }
    }

    /// Does an export of this node with this format call computed values?
    fn export_computes(&self, format: &str, node: &Option<NodeRef>) -> bool {
        let fmt = self.get_format(format).or_else(|| self.get_format_by_content_type(format));
        fmt.is_some_and(|fmt| !fmt.computed(self, format, node.clone(), &Default::default()).is_empty())
    }

    /// The Std stringify (or blobify) instruction, with its arguments.
    fn export_instruction(format: &str, node: Option<NodeRef>, binary: bool) -> Arc<dyn crate::runtime::instruction::Instruction> {
        use crate::{model::stof_std::StdIns, runtime::instructions::{Base, block::Block}};
        let ctx = match node { Some(node) => Val::Obj(node), None => Val::Null };
        Arc::new(Block { ins: imbl::vector![
            Arc::new(Base::Literal(Val::Str(format.into()))) as Arc<dyn crate::runtime::instruction::Instruction>,
            Arc::new(Base::Literal(ctx)),
            Arc::new(if binary { StdIns::Blobify } else { StdIns::Stringify }),
        ] })
    }

    /// Binary export.
    pub fn binary_export(&self, format: &str, node: Option<NodeRef>) -> Result<Bytes, Error> {
        self.confined_export(&node)?;
        let id = format;
        if let Some(format) = self.get_format(id) {
            format.binary_export(self, id, node)
        } else if let Some(format) = self.get_format_by_content_type(id) {
            format.binary_export(self, id, node)
        } else {
            Err(Error::GraphFormatNotFound)
        }
    }

    #[cfg(feature = "age_encrypt")]
    /// Age encryption binary export.
    pub fn age_encrypt_export<'a>(&self, format: &str, node: Option<NodeRef>, recipients: impl Iterator<Item = &'a dyn age::Recipient>) -> Result<Bytes, Error> {
        use std::io::Write;

        let mut bytes = self.binary_export(format, node)?;
        let age_error = |error: String| Error::StdBlobify(format!("age encryption: {error}"));
        let encryptor = age::Encryptor::with_recipients(recipients).map_err(|error| match error {
            // post-quantum and classic keys can't be mixed: the file would be only as safe as its classic keys
            age::EncryptError::IncompatibleRecipients { .. } => age_error("post-quantum (age1pq1...) and classic (age1...) public keys can't be mixed".into()),
            age::EncryptError::MissingRecipients => age_error("at least one recipient (public key) is required".into()),
            error => age_error(error.to_string()),
        })?;
        let mut encrypted = vec![];
        let mut writer = encryptor.wrap_output(&mut encrypted).map_err(|error| age_error(error.to_string()))?;
        writer.write_all(&bytes).map_err(|error| age_error(error.to_string()))?;
        writer.finish().map_err(|error| age_error(error.to_string()))?;

        bytes = Bytes::from(encrypted);
        Ok(bytes)
    }

    #[cfg(feature = "age_encrypt")]
    /// Age decription binary import.
    pub fn age_decrypt_import<'a>(&mut self, format: &str, bytes: Bytes, node: Option<NodeRef>, identity: &'a dyn age::Identity, profile: Option<Profile>) -> Result<(), Error> {
        use std::io::Read;

        let decryptor = age::Decryptor::new(bytes.as_ref()).map_err(|error| Error::StdParse(format!("age decryption: not age encrypted data ({error})")))?;
        let mut decrypted = vec![];
        if let Ok(mut reader) = decryptor.decrypt(std::iter::once(identity)) {
            reader.read_to_end(&mut decrypted).map_err(|error| Error::StdParse(format!("age decryption: {error}")))?;
            self.binary_import(format, Bytes::from(decrypted), node, &profile.unwrap_or_default())
        } else {
            Err(Error::AgeNoMatchingKeys)
        }
    }

    /// File export from this graph, using a loaded format.
    pub fn file_export(&self, format: &str, path: &str, node: Option<NodeRef>) -> Result<(), Error> {
        self.confined_export(&node)?;
        let id = format;
        if let Some(format) = self.get_format(id) {
            format.file_export(self, id, path, node)
        } else {
            Err(Error::GraphFormatNotFound)
        }
    }


    /*****************************************************************************
     * Field interface.
     *****************************************************************************/
    
    /// Get a field value by path.
    /// If no starting root, adds "root." in front.
    /// Helper for manually getting field values from a graph.
    pub fn field_value(&mut self, path: &str, start: Option<NodeRef>) -> Option<Val> {
        let pth;
        if start.is_none() && !path.contains('.') { pth = format!("root.{path}"); }
        else { pth = path.to_string(); }

        if let Some(dref) = Field::field_from_path(self, &pth, start) {
            if let Some(field) = self.get_stof_data::<Field>(&dref) {
                return Some(field.value.get());
            }
        }
        None
    }

    /// Get a field object nref by path.
    /// Helper for manually getting field values from a graph.
    pub fn field_obj(&mut self, path: &str, start: Option<NodeRef>) -> Option<NodeRef> {
        if let Some(val) = self.field_value(path, start) {
            if let Some(nref) = val.try_obj() {
                return Some(nref);
            }
        }
        None
    }

    /// Set a field value by path.
    /// Meant to be a quick helper - does not create nodes, fields, etc.
    pub fn set_field(&mut self, var: Variable, path: &str, start: Option<NodeRef>) -> bool {
        crate::model::shape::shape_changed();
        let pth;
        if start.is_none() && !path.contains('.') { pth = format!("root.{path}"); }
        else { pth = path.to_string(); }

        if let Some(field_ref) = Field::field_from_path(self, &pth, start.clone()) {
            let mut fvar = None;
            if let Some(field) = self.get_stof_data::<Field>(&field_ref) {
                if !field.can_set() { return false; }
                fvar = Some(field.value.clone());
            }
            if let Some(mut fvar) = fvar {
                let context;
                if start.is_some() { context = start; }
                else { context = Some(self.ensure_main_root()); }
                // a seal may refuse this change: check first (a list or map value is set in place)
                if self.guarding() && !self.may_change(&field_ref) { return false; }
                let res = fvar.set(&var, self, context);
                if res.is_err() { return false; } // const field

                if let Some(field) = self.get_mut_stof_data::<Field>(&field_ref) {
                    field.value = fvar;
                }
            }
            if let Some(field) = field_ref.data_mut(self) {
                field.invalidate_value();
            }
            return true;
        }
        false
    }


    /*****************************************************************************
     * Stof Language.
     *****************************************************************************/
    
    #[inline]
    /// Parse stof into this graph, optionally into a specific node.
    /// Use file_import for files...
    pub fn parse_stof_src(&mut self, stof: &str, node: Option<NodeRef>, profile: Profile) -> Result<(), Error> {
        // stof format creates a new context
        self.string_import("stof", stof, node, &profile)
    }

    /// Parse a stof file into this graph, optionally into a specific node.
    /// This serves as an entrypoint for parsing Stof into a graph.
    pub fn parse_stof_file(&mut self, format: &str, path: &str, node: Option<NodeRef>, profile: Profile) -> Result<(), Error> {
        let mut context = ParseContext::new(self, profile);
        context.parse_from_file(format, path, node)
    }

    /// Call a function (by named '.' separated path) in this graph.
    pub fn call(&mut self, func_path: &str, start: Option<NodeRef>, args: Vec<Val>) -> Result<Val, Error> {
        let search;
        if let Some(start) = start {
            if let Some(nodepath) = start.node_path(&self, true) {
                search = format!("{}.{}", nodepath.join("."), func_path);
            } else {
                return Err(Error::Custom("Graph call start node doesn't exist".into()));
            }
        } else if func_path.split('.').collect::<Vec<_>>().len() < 2 {
            search = format!("root.{func_path}");
        } else {
            search = func_path.to_string();
        }

        Runtime::call(self, &search, args)
    }

    /// Run the document's #[load] functions (Std.load), in the object given and the objects in it, or in the whole
    /// document, and wait for them and everything they start (Ex. imports). Returns how many ran. Hosts call this after
    /// parsing a document that brings in dependencies; it's safe to call again (imports already there aren't fetched).
    pub fn load(&mut self, node: Option<NodeRef>) -> Result<Val, Error> {
        use crate::runtime::instructions::{Base, AWAIT, block::Block, call::FuncCall};
        let target = match node {
            Some(node) => Val::Obj(node),
            None => Val::Null,
        };
        let mut block = Block::default();
        block.ins.push_back(Arc::new(FuncCall {
            as_ref: false,
            cnull: false,
            stack: false,
            func: None,
            search: Some(literal!("Std::load")),
            args: imbl::vector![Arc::new(Base::Literal(target)) as Arc<dyn crate::runtime::instruction::Instruction>],
            oself: None,
            site: Default::default(),
        }));
        block.ins.push_back(AWAIT.clone());
        Runtime::eval(self, Arc::new(block))
    }

    #[inline]
    /// Test this graph, calling all #[test] functions, optionally resulting in an Err or always Ok.
    pub fn test(&mut self, context: Option<String>, throw: bool) -> Result<String, String> {
        Runtime::test(self, context, throw)
    }

    #[inline]
    /// Test this graph one test at a time, also failing tests that leave objects behind (see Runtime::test_leaks).
    pub fn test_leaks(&mut self, context: Option<String>, throw: bool) -> Result<String, String> {
        Runtime::test_leaks(self, context, throw)
    }

    #[inline]
    /// Run this graph, calling all `#[main]` functions, optionally resulting in an Err or always Ok.
    pub fn run(&mut self, context: Option<String>, throw: bool) -> Result<String, String> {
        Runtime::run(self, context, throw)
    }

    #[inline]
    /// Use the "docs" format to export this graphs documentation to the requested directory.
    pub fn docs(&self, path: &str, node: Option<NodeRef>) -> Result<(), Error> {
        self.file_export("docs", path, node)
    }
}


/// Custom serialize for graph data.
fn serialize_data<S>(data: &FxHashMap<DataRef, Data>, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
    let mut serialized = Vec::new();
    for (_, data) in data {
        if let Ok(bytes) = bincode::serialize(data) {
            serialized.push(bytes);
        }
    }
    serialized.serialize(serializer)
}


/// Custom deserialize for graph data.
fn deserialize_data<'de, D>(deserializer: D) -> Result<FxHashMap<DataRef, Data>, D::Error> where D: serde::Deserializer<'de> {
    let data: Vec<Vec<u8>> = Deserialize::deserialize(deserializer)?;
    let mut deserialized = FxHashMap::default();
    for bytes in data {
        match crate::model::cautious::bincode_deserialize::<Data>(&bytes) {
            Ok(data) => { deserialized.insert(data.id.clone(), data); },
            // unknown data types are skipped, but don't silently drop data that is too deep to decode
            Err(error) if error.to_string().contains("nested too deeply") => return Err(serde::de::Error::custom(error)),
            Err(_) => {},
        }
    }
    Ok(deserialized)
}


/// Custom serialize for graph nodes.
fn serialize_nodes<S>(nodes: &FxHashMap<NodeRef, Node>, serializer: S) -> Result<S::Ok, S::Error> where S: serde::Serializer {
    let mut serialized = Vec::new();
    for (_, node) in nodes {
        if let Ok(bytes) = bincode::serialize(node) {
            serialized.push(bytes);
        }
    }
    serialized.serialize(serializer)
}


/// Custom deserialize for graph nodes.
fn deserialize_nodes<'de, D>(deserializer: D) -> Result<FxHashMap<NodeRef, Node>, D::Error> where D: serde::Deserializer<'de> {
    let data: Vec<Vec<u8>> = Deserialize::deserialize(deserializer)?;
    let mut deserialized = FxHashMap::default();
    for bytes in data {
        if let Ok(node) = crate::model::cautious::bincode_deserialize::<Node>(&bytes) {
            deserialized.insert(node.id.clone(), node);
        }
    }
    Ok(deserialized)
}


#[cfg(test)]
mod tests {
    use crate::{model::{Data, Field, Graph, ROOT_NODE_NAME, SPath, StofData}, runtime::{Val, Variable}};

    #[test]
    /// A copy of a document shares its instructions, and with them what each call keeps (see model::shape): a call
    /// in one finds what that document has, whatever the other has changed.
    fn kept_calls_stay_with_their_document() {
        let mut a = Graph::default();
        a.parse_stof_src(r#"
            Inner: { fn f() -> str { 'a' } }
            fn g() -> str { self.Inner.f() }
            fn change() { parse("fn f() -> str { 'b' }", self.Inner); }
        "#, None, crate::model::Profile::prod()).unwrap();
        assert_eq!(a.call("g", None, vec![]).unwrap(), Val::from("a"));
        assert_eq!(a.call("g", None, vec![]).unwrap(), Val::from("a")); // kept

        let mut b = a.clone();
        assert_ne!(a.instance, b.instance);
        b.call("change", None, vec![]).unwrap();
        for _ in 0..2 {
            assert_eq!(b.call("g", None, vec![]).unwrap(), Val::from("b"));
            assert_eq!(a.call("g", None, vec![]).unwrap(), Val::from("a"));
        }
    }

    #[test]
    /// Calling a function from source runs it on the root (or a given object) without adding anything.
    fn call_source_leaves_no_trace() {
        use crate::runtime::Runtime;
        let mut graph = Graph::default();
        graph.parse_stof_src("price: 2.5\nplans: { pro: { seats: 4 } }", None, crate::model::Profile::prod()).unwrap();
        let root = graph.main_root().unwrap();
        let roots = graph.roots.len();
        let fields = root.node(&graph).unwrap().data.len();
        let nodes = graph.nodes.len();
        let data = graph.data.len();

        let src = "fn total(qty: int) -> float { self.price * qty + self.extra() }\nfn extra() -> float { 1 }";
        assert_eq!(Runtime::call_source(&mut graph, src, None, vec![Val::from(2i64)]).unwrap(), Val::from(6.0));
        assert_eq!(graph.roots.len(), roots);
        assert_eq!(root.node(&graph).unwrap().data.len(), fields);
        assert_eq!(graph.nodes.len(), nodes);

        // on another object, and changes to the document stay
        let pro = graph.host_node("plans.pro");
        assert!(pro.is_some());
        Runtime::call_source(&mut graph, "fn grow() { self.seats += 1; }", pro, vec![]).unwrap();
        assert_eq!(Runtime::call_source(&mut graph, "fn seats() -> int { self.plans.pro.seats }", None, vec![]).unwrap(), Val::from(5i64));

        // errors leave nothing behind either
        assert!(Runtime::call_source(&mut graph, "fn bad() -> int { self.missing.call() }", None, vec![]).is_err());
        assert!(Runtime::call_source(&mut graph, "fn broken( {", None, vec![]).is_err());
        let err = Runtime::call_source(&mut graph, "x: 1", None, vec![]).unwrap_err().to_string();
        assert!(err.contains("no function"), "{err}");
        assert_eq!(graph.roots.len(), roots);
        assert_eq!(graph.nodes.len(), nodes);
        assert_eq!(graph.data.len(), data);

        // a function the object already has isn't replaced
        let err = Runtime::call_source(&mut graph, "fn run() -> int { self.price() }\nfn price() -> int { 1 }", None, vec![]).unwrap_err().to_string();
        assert!(err.contains("'price'"), "{err}");
        assert_eq!(Runtime::call(&mut graph, "self.price.round", vec![]).ok(), Some(Val::from(3i64)));
        assert_eq!(graph.data.len(), data);
    }

    #[test]
    /// Removing by path, like drop(): fields, functions, and objects (shallow keeps a field's object).
    fn remove_by_path() {
        use crate::runtime::Runtime;
        let mut graph = Graph::default();
        graph.parse_stof_src("a: 1\nfn f() -> int { 1 }\nplans: { pro: { seats: 4 } }\nkeep: { x: 1 }", None, crate::model::Profile::prod()).unwrap();
        assert!(graph.remove("a", false));
        assert!(!graph.remove("a", false));
        assert!(graph.remove("f", false));
        assert!(Runtime::call(&mut graph, "f", vec![]).is_err());
        assert!(graph.remove("plans.pro", false));
        assert!(graph.host_node("plans.pro").is_none());

        let keep = graph.host_node("keep").unwrap();
        assert!(graph.remove("keep", true));
        assert!(keep.node_exists(&graph)); // the object stays, only the field is gone
    }

    #[test]
    /// Runtime errors returned to a host carry a readable message and the Stof call stack: statement
    /// locations with debug profiles (Base::Src markers), function definitions otherwise.
    fn runtime_errors_have_locations() {
        use crate::runtime::{Runtime, Error, Val};
        let src = "config: { rate: 4 }\nfn helper(v: int) -> int {\n    const r = self.config.rat.round(2);\n    v * r\n}\nfn main() -> int {\n    self.helper(3)\n}\n";

        let mut graph = Graph::default();
        graph.parse_stof_src(src, None, crate::model::Profile::test()).unwrap();
        let err = Runtime::call(&mut graph, "main", vec![]).unwrap_err();
        assert!(matches!(err.inner(), Error::FuncDne(_)));
        let text = err.to_string();
        assert!(text.starts_with("function 'self.config.rat.round' not found"), "{text}");
        assert!(text.contains("note: 'self.config' has no field 'rat'"), "{text}");
        assert!(text.contains("at root.helper (3:5)\n  at root.main (7:5)"), "{text}");

        // prod: no markers (documents stay the same size), frames point at the definitions
        let mut graph = Graph::default();
        graph.parse_stof_src(src, None, crate::model::Profile::prod()).unwrap();
        let text = Runtime::call(&mut graph, "main", vec![]).unwrap_err().to_string();
        assert!(text.contains("at root.helper (defined at 2:1)\n  at root.main (defined at 6:1)"), "{text}");

        // catch blocks still get the error code form
        let mut graph = Graph::default();
        graph.parse_stof_src("fn f() -> str { try { const x = 5; x.split(','); } catch (e: str) { return e; } 'none' }", None, crate::model::Profile::test()).unwrap();
        assert_eq!(Runtime::call(&mut graph, "f", vec![]).unwrap(), Val::from("FuncDne(\"Num.split\")"));
    }

    #[test]
    /// Host APIs (JS/Python/Rust get, set, call) resolve paths from the main root (or start object) when the
    /// first segment is there; roots, types, and libraries keep working.
    fn using_values_dropped_on_uncaught_error() {
        use crate::runtime::Runtime;
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            fn fails() {
                using tmp = new { x: 1 };
                using other = new { y: 2 };
                throw('boom');
            }
        "#, None, crate::model::Profile::default()).unwrap();
        let before = graph.nodes.len();
        assert!(Runtime::call(&mut graph, "fails", vec![]).is_err());
        assert_eq!(graph.nodes.len(), before);
    }

    #[test]
    fn test_leaks_reports_unreferenced_objects() {
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            list kept: [];
            #[test] fn leaks() { const tmp = new { x: 1 }; }
            #[test] fn clean() { using tmp = new { x: 1 }; }
            #[test] fn stored() {
                self.field_obj = new { y: 2 };     // referenced by a field
                self.kept.push_back(new { z: 3 }); // referenced from a list in a field
            }
        "#, None, crate::model::Profile::test()).unwrap();
        let out = graph.test_leaks(None, true).unwrap_err();
        // the report is colored when the terminal supports it (Ex. Windows): compare the plain text
        let mut plain = String::new();
        let mut chars = out.chars();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' { for c in chars.by_ref() { if c == 'm' { break; } } } else { plain.push(c); }
        }
        let out = plain;
        assert!(out.contains("1 leaking tests"), "{out}");
        assert!(out.contains("leaks ... 1 object never dropped"), "{out}");
        assert!(out.contains("2 passed; 1 failed"), "{out}");

        // the normal runner doesn't check
        let mut graph = Graph::default();
        graph.parse_stof_src("#[test] fn leaks() { const tmp = new { x: 1 }; }", None, crate::model::Profile::test()).unwrap();
        assert!(graph.test(None, true).is_ok());
    }

    #[test]
    /// A quiet graph prints nothing but still returns everything: the test report, call errors, warnings.
    fn quiet_still_reports() {
        use crate::runtime::Runtime;
        let mut graph = Graph::default();
        graph.quiet(true);
        graph.parse_stof_src(r#"
            #[test]
            fn passes() { pln('not printed'); }
            #[test]
            fn fails() { assert_eq(1, 2, 'expected'); }
            fn throws() { throw('reported'); }
        "#, None, crate::model::Profile::test()).unwrap();
        let report = Runtime::test(&mut graph, None, false).unwrap(); // throw = false: the report comes back as Ok
        assert!(report.contains("fails") && report.contains("expected"), "{report}");
        let error = Runtime::call(&mut graph, "throws", vec![]).unwrap_err();
        assert!(format!("{error:?}").contains("reported"), "{error:?}");
    }

    #[test]
    fn failed_async_child_keeps_parent_using_values() {
        use crate::runtime::{Runtime, Val};
        let mut graph = Graph::default();
        graph.quiet(true); // the child's error is expected
        graph.parse_stof_src(r#"
            fn parent() -> bool {
                using kept = new { v: 1 };
                try {
                    await async { throw('child failed'); };
                } catch {}
                kept.exists()
            }
        "#, None, crate::model::Profile::default()).unwrap();
        let before = graph.nodes.len();
        assert_eq!(Runtime::call(&mut graph, "parent", vec![]).unwrap(), Val::Bool(true));
        assert_eq!(graph.nodes.len(), before); // and dropped when parent returned
    }

    #[test]
    /// Recursion with no end stops at the call depth limit, with an error, and the graph runs calls after it as
    /// before (nothing a call set up is left behind).
    fn recursion_stops_at_the_call_depth_limit() {
        use crate::runtime::{Runtime, Val};
        let mut graph = Graph::default();
        graph.quiet(true);
        graph.parse_stof_src(r#"
            fn forever(n: int) -> int { self.forever(n + 1) }
            fn fine(n: int) -> int { if (n == 0) return 0; self.fine(n - 1) + 1 }
        "#, None, crate::model::Profile::default()).unwrap();
        let error = Runtime::call(&mut graph, "forever", vec![Val::from(0)]).unwrap_err();
        assert!(error.message().contains("call stack overflow"), "{}", error.message());
        assert_eq!(Runtime::call(&mut graph, "fine", vec![Val::from(500)]).unwrap(), Val::from(500));
    }

    #[test]
    fn host_paths_are_relative_to_main_root() {
        use crate::runtime::{Runtime, Val};
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            config: { port: 8080, fn double() -> int { self.port * 2 } }
            fn hello() -> str { 'hi' }
            #[type] Vars: { v: 3 }
        "#, None, crate::model::Profile::default()).unwrap();
        graph.parse_stof_src("root Other { x: 1 }", None, crate::model::Profile::default()).unwrap();

        assert_eq!(graph.host_path("config.port", None), "self.config.port");
        assert_eq!(graph.host_path("hello", None), "self.hello");
        assert_eq!(graph.host_path("newfield", None), "self.newfield");
        assert_eq!(graph.host_path("Other.x", None), "Other.x");
        assert_eq!(graph.host_path("root.config", None), "root.config");
        assert_eq!(graph.host_path("<Vars>.v", None), "<Vars>.v");
        assert_eq!(graph.host_path("Num::abs", None), "Num::abs");

        assert_eq!(Runtime::call(&mut graph, "hello", vec![]).unwrap(), Val::from("hi"));
        assert_eq!(Runtime::call(&mut graph, "config.double", vec![]).unwrap(), Val::from(16160));
        assert_eq!(Runtime::call(&mut graph, "root.config.double", vec![]).unwrap(), Val::from(16160));
        assert_eq!(Runtime::call(&mut graph, "Num.abs", vec![Val::from(-2)]).unwrap(), Val::from(2));
    }

    #[test]
    /// Same-named types resolve deterministically: nearest to the context (the main root without one),
    /// ties broken by path name; qualified names filter by the end of the type's path.
    fn find_type_is_deterministic() {
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
            b: { #[type] Point: { v: 'b' } }
            a: { #[type] Point: { v: 'a' } }
            deep: { inner: { #[type] Point: { v: 'deep' } } }
        "#, None, crate::model::Profile::default()).unwrap();
        let path = |graph: &Graph, node: Option<crate::model::NodeRef>| node.and_then(|n| n.node_path(graph, true)).map(|p| p.join("."));

        for _ in 0..10 { // same answer every time (was hash-set order)
            assert_eq!(path(&graph, graph.find_type("Point", None)), Some("root.a.Point".into())); // tie at depth 2: by name
        }
        let deep = graph.find_node_named("root.deep.inner", None);
        assert_eq!(path(&graph, graph.find_type("Point", deep)), Some("root.deep.inner.Point".into())); // nearest
        assert_eq!(path(&graph, graph.find_qualified_type("b", "Point", None)), Some("root.b.Point".into()));
        assert_eq!(path(&graph, graph.find_qualified_type("deep.inner", "Point", None)), Some("root.deep.inner.Point".into()));
        assert_eq!(path(&graph, graph.find_qualified_type("root.deep.inner", "Point", None)), Some("root.deep.inner.Point".into()));
        assert_eq!(graph.find_qualified_type("deep", "Point", None), None); // "deep" isn't the parent of any Point
    }


    #[test]
    fn new_with_id() {
        let graph = Graph::new("hello");
        assert_eq!(graph.id.as_ref(), "hello");
    }

    #[test]
    fn default_graph() {
        let graph = Graph::default();
        assert_eq!(graph.id.len(), 14);
        assert_eq!(graph.roots.len(), 0);
        assert_eq!(graph.nodes.len(), 0);
        assert_eq!(graph.data.len(), 0);
    }

    #[test]
    fn ensure_main_root() {
        let mut graph = Graph::default();
        graph.ensure_main_root();

        assert!(graph.main_root().is_some());
        assert_eq!(graph.roots.len(), 1);
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.data.len(), 0);
        assert!(graph.find_root_named(ROOT_NODE_NAME).is_some());
    }

    #[test]
    fn insert_node_as_root() {
        let mut graph = Graph::default();
        let nref = graph.insert_node("root", None, false);

        assert!(nref.node_exists(&graph));
        assert_eq!(graph.roots.len(), 1);
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.data.len(), 0);
        assert!(graph.find_node_named("root", None).is_some());
    }

    #[test]
    fn paths() {
        let mut graph = Graph::default();
        let root = graph.ensure_main_root();
        let base;
        let top;

        let self_test;
        let super_test;
        {
            base = graph.insert_node("base", Some(root.clone()), false);
            {
                graph.insert_child("a", &base, false);
                graph.insert_child("b", &base, false);
            }
            top = graph.insert_child("top", &root, false);
            {
                graph.insert_child("a", &top, false);
                graph.insert_child("b", &top, false);

                self_test = graph.insert_child("self", &top, false);
                super_test = graph.insert_child("super", &top, false);
            }
        }
        assert_eq!(graph.find_node_named("root.base", None).unwrap(), base);
        assert_eq!(graph.find_node_named("root.base", Some(root.clone())).unwrap(), base);

        assert_eq!(graph.find_node_named("base", Some(root.clone())).unwrap(), base);
        assert_eq!(graph.find_node_named("base", Some(base.clone())).unwrap(), base);
        assert_eq!(graph.find_node_named("self", Some(base.clone())).unwrap(), base);
        assert_eq!(graph.find_node_named("super", Some(base.clone())).unwrap(), root);

        assert_eq!(graph.find_node_named("self.self", Some(top.clone())).unwrap(), self_test);
        assert_eq!(graph.find_node_named("super.super", Some(top.clone())).unwrap(), top);
        assert_eq!(graph.find_node_named("super", Some(top.clone())).unwrap(), super_test);
    }

    #[test]
    fn create_named_path() {
        let mut graph = Graph::default();
        let a = graph.ensure_named_nodes("root.base.a", None, false, None).unwrap();
        assert_eq!(a.node_name(&graph).unwrap().as_ref(), "a");

        let b = graph.ensure_named_nodes("root.base.b", None, false, None).unwrap();
        assert_eq!(b.node_name(&graph).unwrap().as_ref(), "b");

        assert!(graph.main_root().is_some());
        assert_eq!(graph.nodes.len(), 4);
        assert_eq!(graph.roots.len(), 1);
        assert_eq!(graph.data.len(), 0);
    }

    #[test]
    fn remove_node() {
        let mut graph = Graph::default();
        graph.set_deadpools_enabled(true);
        graph.ensure_named_nodes(SPath::from("root.base.a"), None, false, None);
        graph.ensure_named_nodes(SPath::from("root.base.b"), None, false, None);
        graph.ensure_named_nodes(SPath::from("root.top.a"), None, false, None);
        graph.ensure_named_nodes(SPath::from("root.top.b"), None, false, None);

        assert_eq!(graph.nodes.len(), 7);
        assert_eq!(graph.roots.len(), 1);

        let base = graph.find_node_named("root.base", None).unwrap();
        graph.remove_node(&base, false);

        assert!(!base.node_exists(&graph));
        assert_eq!(graph.nodes.len(), 4);
        assert_eq!(graph.roots.len(), 1);
        assert_eq!(graph.node_deadpool.len(), 3);

        let top = graph.find_node_named("root.top", None).unwrap();
        assert!(top.node_exists(&graph));

        assert_eq!(graph.all_child_nodes(&graph.main_root().unwrap(), true).len(), 4);
    }

    #[test]
    fn move_node_up() {
        let mut graph = Graph::default();
        graph.ensure_named_nodes(SPath::from("root.base.a"), None, false, None);
        graph.ensure_named_nodes(SPath::from("root.base.b"), None, false, None);
        graph.ensure_named_nodes(SPath::from("root.top.a"), None, false, None);
        graph.ensure_named_nodes(SPath::from("root.top.b"), None, false, None);

        let b = graph.find_node_named("root.base.b", None).unwrap();
        let root = graph.ensure_main_root();
        assert!(graph.move_node(&b, &root));
        assert_eq!(b.node_path(&graph, true).unwrap().join("."), "root.b");

        assert_eq!(root.node(&graph).unwrap().children.len(), 3);
        assert_eq!(b.node_parent(&graph).unwrap(), root);
    }

    #[test]
    fn move_node_to_current_parent() {
        let mut graph = Graph::default();
        graph.ensure_named_nodes(SPath::from("root.base.a"), None, false, None);

        let a = graph.find_node_named("root.base.a", None).unwrap();
        let base = graph.find_node_named("root.base", None).unwrap();
        assert!(graph.move_node(&a, &base)); // nothing to do
        assert_eq!(a.node_parent(&graph).unwrap(), base);
        assert!(base.node(&graph).unwrap().children.contains(&a));
        assert!(graph.find_node_named("root.base.a", None).is_some());

        assert!(!graph.move_node(&a, &a)); // a node can't be its own parent
        assert_eq!(a.node_parent(&graph).unwrap(), base);
    }

    #[test]
    /// gc removes fields anywhere that hold a removed node, children included (one pass for the whole tree).
    fn remove_node_gc_removes_references() {
        let mut graph = Graph::default();
        graph.ensure_named_nodes(SPath::from("root.a.c"), None, false, None);
        graph.ensure_named_nodes(SPath::from("root.b"), None, false, None);
        let a = graph.find_node_named("root.a", None).unwrap();
        let c = graph.find_node_named("root.a.c", None).unwrap();
        let b = graph.find_node_named("root.b", None).unwrap();
        let to_a = graph.insert_stof_data(&b, "to_a", Box::new(Field::new(Variable::val(Val::Obj(a.clone())), None)), None).unwrap();
        let to_c = graph.insert_stof_data(&b, "to_c", Box::new(Field::new(Variable::val(Val::Obj(c.clone())), None)), None).unwrap();
        let other = graph.insert_stof_data(&b, "other", Box::new(Field::new(Variable::val(Val::Obj(b.clone())), None)), None).unwrap();

        assert!(graph.remove_node(&a, true));
        assert!(!a.node_exists(&graph));
        assert!(!c.node_exists(&graph));
        assert!(!to_a.data_exists(&graph));
        assert!(!to_c.data_exists(&graph));
        assert!(other.data_exists(&graph));
    }

    #[test]
    /// The host sets how long a call can run.
    fn max_execution_time() {
        use crate::model::Profile;
        let mut graph = Graph::default();
        graph.parse_stof_src("fn spin() { let i = 0; while (true) { i += 1; } }", None, Profile::default()).unwrap();
        graph.max_execution_time = Some(std::time::Duration::from_millis(20));
        let start = std::time::Instant::now();
        let res = graph.call("spin", None, vec![]);
        assert!(format!("{res:?}").contains("ExecutionTimeout"), "{res:?}");
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn insert_external() {
        let mut graph = Graph::default();
        graph.ensure_named_nodes("Hello.dude.another.Hi", None, false, None);

        let mut other = Graph::default();
        other.ensure_named_nodes("Dude.dude.created", None, false, None);
        let external = other.find_node_named("Dude.dude", None).unwrap();
        graph.insert_external_node(&other, external.node(&other).unwrap(), None, Some(ROOT_NODE_NAME.into()), None);
    
        assert!(graph.find_node_named("root.created", None).is_some());
        assert_eq!(graph.nodes.len(), 6);
        assert_eq!(graph.roots.len(), 2);
    }

    #[test]
    fn insert_attach_data() {
        let mut graph = Graph::default();
        graph.set_deadpools_enabled(true);
        let root = graph.ensure_main_root();
        let child = graph.insert_child("child", &root, false);

        let dref = graph.insert_data(&root, Data::from(Box::new("value".to_owned()) as Box<dyn StofData>)).unwrap();
        assert!(graph.attach_data(&child, &dref));

        assert_eq!(dref.data_nodes(&graph).len(), 2);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.data.len(), 1);
        assert_eq!(graph.roots.len(), 1);
        assert_eq!(graph.get_stof_data::<String>(&dref).unwrap(), "value");
        assert_eq!(root.node(&graph).unwrap().data.len(), 1);
        assert_eq!(child.node(&graph).unwrap().data.len(), 1);

        graph.remove_data(&dref, Some(child.clone()));
        assert_eq!(dref.data_nodes(&graph).len(), 1);
        assert_eq!(root.node(&graph).unwrap().data.len(), 1);
        assert_eq!(child.node(&graph).unwrap().data.len(), 0);

        graph.remove_data(&dref, Some(root.clone()));
        assert!(!dref.data_exists(&graph));
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.data.len(), 0);
        assert_eq!(graph.data_deadpool.len(), 1);
        assert_eq!(root.node(&graph).unwrap().data.len(), 0);
        assert_eq!(child.node(&graph).unwrap().data.len(), 0);
    }

    #[test]
    fn named_data() {
        let mut graph = Graph::default();
        let root = graph.ensure_main_root();

        let dref = graph.insert_stof_data(&root, "test", Box::new("value".to_owned()), None).unwrap();
        assert_eq!(dref.data_name(&graph).unwrap().as_ref(), "test");
        assert_eq!(dref.tagname(&graph).unwrap(), "String");

        assert_eq!(root.node_data_named(&graph, "test").unwrap(), &dref);
        assert_eq!(graph.data.len(), 1);
        assert_eq!(graph.get_stof_data::<String>(&dref).unwrap(), "value");

        assert!(graph.rename_data(&dref, "renamed"));
        assert!(root.node_data_named(&graph, "test").is_none());
        assert_eq!(root.node_data_named(&graph, "renamed").unwrap(), &dref);
        assert_eq!(dref.data_name(&graph).unwrap().as_ref(), "renamed");
    }

    #[test]
    #[cfg(feature = "age_encrypt")]
    fn age_encryption() {
        use crate::model::Profile;

        let key = age::pq::Identity::generate();
        let pubkey = key.to_public();

        //let recipients: Vec<Box<dyn Recipient>> = vec![Box::new(pubkey.clone())];
        //let iter = recipients.iter().map(|v| v.as_ref());
        
        let mut graph = Graph::default();
        let _ = graph.parse_stof_src(r#"
            field: 42
            #[main] fn main() { pln('hi'); }
        "#, None, Profile::default());

        let bytes = graph.age_encrypt_export("stof", None, std::iter::once(&pubkey as _)).unwrap();
        
        let mut other = Graph::default();
        let _ = other.age_decrypt_import("stof", bytes, None, &key, None);
    }

    #[test]
    fn doc_field_interface() {
        let mut graph = Graph::default();
        graph.parse_stof_src(r#"
        
        field: 42
        sub: {
            field: 42
            msg: 'hello, world'
            sub: {
                valid: true
            }
        }

        "#, None, Default::default()).unwrap();

        graph.set_field(Variable::val(100.into()), "field", None);
        let field = graph.field_value("field", None).unwrap();
        assert_eq!(field, 100.into());
        
        let sub = graph.field_obj("sub", None).unwrap();
        graph.set_field(Variable::val("reset".into()), "msg", Some(sub.clone()));
        let msg = graph.field_value("msg", Some(sub)).unwrap();
        assert_eq!(msg, "reset".into());
    }
}


#[derive(Clone)]
/// A key for HTTP requests (see `Graph::http_secret`): the key, and the hosts it may go to.
pub struct HttpSecret {
    pub key: String,
    pub hosts: FxHashSet<String>,
    /// Given by the document (`Http::secret(name, key, hosts)`), not the host: a host's key replaces it, never the
    /// other way around.
    pub document: bool,
}
impl std::fmt::Debug for HttpSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // never the key, even in a debug print of the graph
        f.debug_struct("HttpSecret").field("hosts", &self.hosts).field("document", &self.document).finish_non_exhaustive()
    }
}
