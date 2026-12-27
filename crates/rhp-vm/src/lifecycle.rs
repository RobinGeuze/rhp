//! Engine construction, the global symbol table and superglobals, destructors
//! and the shutdown sequence.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use rhp_builtins as builtins;
use rhp_bytecode::{FunctionProto, Program, Reg};
use rhp_values::text::lossless;
use rhp_values::{ObjectHandle, Thrown, Value, Visibility};
use smallvec::SmallVec;

use crate::lvalue::CursorRoot;
use crate::streams::{StreamState, StreamTable};
use crate::{deref, output, request, CliMode, Frame, IncludeError, UnitFn, Vm};

/// The shutdown sequence's handler for an `exit` / uncaught throwable:
/// `Some(code)` ends the current step with that exit status.
type ShutdownThrow<'a> = dyn FnMut(&mut Vm, Thrown) -> Result<Option<i32>, Thrown> + 'a;

/// Resets the request state that builtins, the VM and the values keep in
/// thread-locals when the engine is dropped, after its own values: an idle
/// thread holds nothing of its last request (descriptors, handles, the
/// `putenv` overlay). The next `Vm::new` resets it again.
///
/// `left` is what the engine's own tables held: cycles they led to are
/// broken here (`gc::free_all`), as php drops the request's heap.
pub(crate) struct RequestStateReset {
    pub(crate) left: Vec<Value>,
    /// More requests may follow: a php-cli process ends with its only one
    /// and leaves the memory to the system.
    more: bool,
}

impl RequestStateReset {
    fn new() -> Self {
        RequestStateReset {
            left: Vec::new(),
            more: builtins::main::sapi::sapi_name() != "cli",
        }
    }
}

impl Drop for RequestStateReset {
    fn drop(&mut self) {
        if self.more {
            rhp_values::gc::free_all(std::mem::take(&mut self.left));
        }
        reset_request_state();
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        if !self._request_state.more {
            return;
        }
        let left = &mut self._request_state.left;
        let mut cell = |c: &Rc<RefCell<Value>>| {
            if c.try_borrow()
                .map_or(true, |v| rhp_values::gc::may_hold(&v))
            {
                left.push(Value::Ref(c.clone()));
            }
        };
        self.globals.values().for_each(&mut cell);
        self.statics.values().for_each(&mut cell);
        self.include_statics.values().for_each(&mut cell);
        for sp in self.classes.iter().flat_map(|c| c.static_props.values()) {
            cell(&sp.cell);
        }
        left.append(&mut self.exception_handlers);
        left.extend(self.error_handlers.drain(..).map(|(h, _)| h));
        left.extend(self.stream_contexts.drain().map(|(_, v)| v));
        left.extend(self.stream_notifiers.drain().map(|(_, v)| v));
        left.extend(self.destructibles.drain(..).map(Value::Object));
        left.extend(self.marked_destructed.drain(..).map(Value::Object));
        left.extend(self.free_at_end.drain(..).map(Value::Object));
    }
}

/// Every thread-local that holds request state, back to a new request's
/// (docs/design/request-state.md).
fn reset_request_state() {
    builtins::reset_request_state();
    rhp_values::handles::reset_object_ids();
    rhp_values::gc::reset();
    crate::generators::reset_freed();
    crate::lvalue::reset_path_diags();
}

impl Vm {
    /// A fresh engine for one request under `sapi`: its name
    /// (`php_sapi_name()`, `PHP_SAPI`), ini defaults, header semantics and
    /// output sink. Set ini values, then compile and run.
    pub fn new(sapi: Box<dyn builtins::main::sapi::Sapi>) -> Self {
        // Builtin state is per request: never inherit a previous engine's.
        reset_request_state();
        rhp_values::mem::end_request();
        let name = sapi.name().to_string();
        builtins::main::sapi::set_sapi(&name, &sapi.ini_defaults());
        builtins::main::sapi::set_additional_functions(sapi.additional_functions());
        builtins::main::sapi::set_server_functions(sapi.server_functions());
        let mut constants = crate::host::Constants::new();
        constants.insert(b"PHP_SAPI".to_vec(), Value::str(name.into_bytes()));
        // Seed the stream-wrapper registry: the default `file://` plus every
        // module-provided wrapper (`phar://`, …).
        let mut wrappers: HashMap<Vec<u8>, Rc<dyn builtins::StreamWrapper>> = HashMap::new();
        wrappers.insert(b"file".to_vec(), builtins::main::streams::file_wrapper());
        wrappers.insert(
            b"glob".to_vec(),
            builtins::main::streams::glob_wrapper::glob_wrapper(),
        );
        for reg in builtins::stream_wrappers() {
            wrappers.insert(reg.scheme.as_bytes().to_vec(), (reg.factory)());
        }
        rhp_values::set_object_free_hook(crate::generators::object_freed);
        rhp_values::set_weak_notify_hook(builtins::zend::weakrefs::notify);
        builtins::zend::weakrefs::reset();
        Vm {
            prop_guards: Default::default(),
            pending_magic_fetch: Default::default(),
            magic_fetch: Default::default(),
            output: output::Output::default(),
            stack: crate::frame_stack::FrameStack::new(rhp_values::mem::state()),
            reg_pool: Default::default(),
            spare_rare: Default::default(),
            arg_counts: Default::default(),
            units: Vec::new(),
            functions: Vec::new(),
            fn_names: Default::default(),
            sites: Default::default(),
            closures: Vec::new(),
            closure_cache: Default::default(),
            partials: Default::default(),
            decl_classes: Vec::new(),
            decl_runtime: std::collections::HashSet::new(),
            class_order: Vec::new(),
            class_aliases: Vec::new(),
            constants,
            user_const_order: Vec::new(),
            user_const_files: Vec::new(),
            const_attrs: HashMap::new(),
            const_guard: Vec::new(),
            timeout_prev: None,
            ticks_count: 0,
            timeout_wait: None,
            native_calls: Vec::new(),
            exception_handlers: Vec::new(),
            shutdown_functions: Vec::new(),
            shutdown_names: Vec::new(),
            cursor_root: CursorRoot::Cv(0),
            cursor_steps: Default::default(),
            cursor_global: None,
            classes: Vec::new(),
            class_ids: Default::default(),
            class_names: Default::default(),
            class_bytes: Default::default(),
            reflect_memo: Default::default(),
            globals: Default::default(),
            jit_globals: HashMap::new(),
            unset_typed_props: HashMap::new(),
            ref_globals: Default::default(),
            statics: Default::default(),
            include_statics: Default::default(),
            generators: Default::default(),
            yield_out: None,
            gen_stack: Vec::new(),
            gen_resumes: Vec::new(),
            gen_abort: false,
            includer: None,
            fcc_scope: std::cell::Cell::new(None),
            fcc_this: std::cell::RefCell::new(None),
            recv_init_cache: Default::default(),
            included_files: Default::default(),
            internal_classes: 0,
            link_cache: Default::default(),
            trace_names: Default::default(),
            diag_seq: 0,
            autoloaders: Vec::new(),
            autoload_depths: Vec::new(),
            in_autoload: Default::default(),
            inherit: Default::default(),
            pending_named: None,
            cuf_caller: None,
            cuf_direct: false,
            cuf_checked: false,
            cuf_args: None,
            unused_call_depth: usize::MAX,
            dyn_call: false,
            dyn_raw_args: false,
            passed_args: Vec::new(),
            call_direct: false,
            builtin_dynamic: false,
            builtin_frameless: false,
            callable_refused: None,
            zpp_fcc: Default::default(),
            wrappers,
            wrappers_off: HashMap::new(),
            user_wrappers: Vec::new(),
            main_script_path: None,
            auto_prepend: true,
            streams: StreamTable::default(),
            readonly_reinit: Default::default(),
            hook_bypass: false,
            last_dir: None,
            default_context: None,
            next_resource_id: 1,
            input_body: false,
            resource_list: Default::default(),
            stream_contexts: HashMap::new(),
            watched_contexts: Default::default(),
            stream_notifiers: HashMap::new(),
            argv: Vec::new(),
            silence: 0,
            last_fatal_trace: None,
            silence_stack: Vec::new(),
            active_fiber: None,
            gc_dtor: Default::default(),
            quiet: 0,
            rw_null_keys: 0,
            rw_aborted: false,
            typed_write_result: None,
            typed_refs: Default::default(),
            want_typed_result: false,
            incdec_write: false,
            cursor_static: None,
            deferred_undef_src: None,
            hold_throw: false,
            dyn_prop_threw: false,
            rw_leaf_threw: false,
            deferred_undef_key: None,
            skip_false_dep: 0,
            compound_free: None,
            cursor_leaf: None,
            cursor_null_key: false,
            cursor_ref_null: 0,
            last_error: None,
            error_handlers: Vec::new(),
            pending_throw: None,
            include_docref: None,
            include_docref_depth: 0,
            held_streams: Vec::new(),
            open_options: 0,
            closing_resources: false,
            closing_status: None,
            unclean_shutdown: false,
            filtered_streams: 0,
            native_resources: HashMap::new(),
            stdin_reader: None,
            destructibles: VecDeque::new(),
            marked_destructed: Vec::new(),
            free_at_end: Vec::new(),
            incomplete_class: None,
            throwable_class: None,
            dtor_check: false,
            releases: Default::default(),
            dtor_pending_checks: 0,
            ctor_frames: Vec::new(),
            finished_main: None,
            main_ret: None,
            primary_next: false,
            cli_mode: None,
            main_compile_error: None,
            main_unopened: None,
            script_filename: Vec::new(),
            hide_script: false,
            in_shutdown_scope: false,
            module_states: rustc_hash::FxHashMap::default(),
            sapi: request::SapiState::new(sapi),
            opcache: None,
            preload_rec: None,
            preloaded: None,
            mem: rhp_values::mem::state(),
            gc: rhp_values::gc::state(),
            dropped_streams: rhp_values::dropped_streams_flag(),
            stream_errors: builtins::main::streams::stream_errors::pending_flag(),
            interrupt: builtins::zend::timeout::interrupt_flag(),
            interrupt_is_process: builtins::main::sapi::is_command_line(),
            delayed_oom: None,
            _request_state: RequestStateReset::new(),
        }
    }

    /// Start the request in `dir` (php-cgi's script directory, an embedder's
    /// document root); relative paths, `getcwd()` and child processes use
    /// it. The process's working directory never changes: each thread's
    /// engine has its own (`rhp_builtins::zend::virtual_cwd`). `false` when `dir` isn't
    /// a directory.
    pub fn set_cwd(&mut self, dir: &[u8]) -> bool {
        builtins::zend::virtual_cwd::set_cwd(dir)
    }

    /// A startup ini setting (`-d key=value`); unknown directives are ignored.
    pub fn set_ini(&mut self, name: &[u8], value: &[u8]) {
        builtins::ini_startup_set(name, value);
    }

    /// Load an ini file into the configuration hash (php_init_config);
    /// false on a syntax error.
    pub fn load_ini_file(&mut self, src: &[u8]) -> bool {
        builtins::config_load_file(self, src)
    }

    /// Set the CLI argument vector (`$argv`; `argv[0]` is the script name).
    pub fn set_argv(&mut self, argv: Vec<Vec<u8>>) {
        self.argv = argv;
    }

    /// Get or create the shared global cell for `name` in the global symbol
    /// table, used for {main}'s variables, superglobals, `global` and
    /// `$GLOBALS[...]`.
    pub(crate) fn global_cell(&mut self, name: &[u8]) -> Rc<RefCell<Value>> {
        if let Some(c) = self.globals.get(name) {
            return c.clone();
        }
        let init = self.jit_globals.remove(name).unwrap_or(Value::Undef);
        let c = Rc::new(RefCell::new(init));
        self.globals.insert(name.to_vec(), c.clone());
        c
    }

    /// Point global `name` at `cell` (after the variable was unset or
    /// re-pointed with `=&`): the symbol-table entry is replaced, and every
    /// live global-scope frame ({main}, top-level includes) follows. What
    /// they held is let go at once.
    pub(crate) fn rebind_global(&mut self, name: &[u8], cell: Rc<RefCell<Value>>) {
        let old = match self.globals.get_mut(name) {
            Some(slot) => Some(std::mem::replace(slot, cell.clone())),
            None => self.globals.insert(name.to_vec(), cell.clone()),
        };
        let mut old: SmallVec<[Value; 2]> = old.map(Value::Ref).into_iter().collect();
        for f in self.stack.iter_mut().filter(|f| f.global_scope) {
            if let Some(i) = f
                .proto
                .cv_var_names
                .iter()
                .position(|n| n.as_bytes() == name)
            {
                old.push(std::mem::replace(&mut f.regs[i], Value::Ref(cell.clone())));
            }
        }
        if self.release_pending() {
            self.note_drops(old.iter());
        }
    }

    /// `unset($GLOBALS[$name])`: the global becomes undefined, in every live
    /// global-scope frame too. Its symbol-table entry stays (php keeps the
    /// bucket of a variable a frame has a slot for), so the order of
    /// `$GLOBALS` does not change when it is assigned again.
    pub(crate) fn unset_global(&mut self, name: &[u8]) {
        if is_auto_global(name) {
            if self.globals.contains_key(name) {
                self.unset_superglobal(name);
            }
            return;
        }
        if self.globals.contains_key(name) {
            self.rebind_global(name, Rc::new(RefCell::new(Value::Undef)));
            self.ref_globals.remove(name);
        }
    }

    /// `unset($_GET)` and friends: the symbol-table entry is deleted (no
    /// frame has a slot for it in php, so a later assignment appends it)
    /// and replaced by a fresh undefined cell (a reference to the old one
    /// keeps it); every live frame's superglobal slot follows.
    pub(crate) fn unset_superglobal(&mut self, name: &[u8]) {
        let cell = Rc::new(RefCell::new(Value::Undef));
        self.globals.shift_remove(name);
        self.rebind_global(name, cell.clone());
        for f in self.stack.iter_mut() {
            let sg = f
                .proto
                .superglobals
                .iter()
                .find(|(_, n)| n.as_bytes() == name);
            if let Some(&(cv, _)) = sg {
                f.regs[cv as usize] = Value::Ref(cell.clone());
            }
        }
        self.ref_globals.remove(name);
        self.dtor_check = true;
    }

    /// After CV `cv` of frame `top` was overwritten as a slot (unset, `=&`),
    /// keep the global symbol table in step when `top` runs in global scope,
    /// and the including function's variables when `top` is an include.
    pub(crate) fn sync_global_cv(&mut self, top: usize, cv: Reg) {
        let f = &self.stack[top];
        if !f.global_scope && f.include_kind().is_some() {
            self.sync_include_cv(top, cv);
            return;
        }
        if !f.global_scope || cv as usize >= f.proto.cv_var_names.len() {
            return;
        }
        let name = f.proto.cv_var_names[cv as usize].as_bytes().to_vec();
        if name.is_empty() || name == b"this" || is_auto_global(&name) {
            return;
        }
        let cell = match &self.stack[top].regs[cv as usize] {
            Value::Ref(rc) => {
                if !self.ref_globals.contains(&name) {
                    self.ref_globals.insert(name.clone());
                }
                rc.clone()
            }
            v => {
                self.ref_globals.remove(&name);
                Rc::new(RefCell::new(v.copy_slot()))
            }
        };
        self.rebind_global(&name, cell);
    }

    /// [`Self::sync_global_cv`] for an include or eval that runs in a
    /// function's scope: php has one symbol table for the function and every
    /// file it includes, so the variable is re-pointed (or undefined) in all
    /// of their frames at once.
    #[inline(never)]
    fn sync_include_cv(&mut self, top: usize, cv: Reg) {
        let proto = self.stack[top].proto.clone();
        let Some(name) = proto.cv_var_names.get(cv as usize) else {
            return;
        };
        let name = name.as_bytes();
        if name.is_empty() || name == b"this" || is_auto_global(name) {
            return;
        }
        let cell = match &self.stack[top].regs[cv as usize] {
            Value::Ref(rc) => rc.clone(),
            v => Rc::new(RefCell::new(v.copy_slot())),
        };
        let owner = self.scope_owner(top);
        for i in owner..=top {
            if self.scope_owner(i) != owner {
                continue;
            }
            match crate::scope::named_cv(&self.stack[i].proto, name) {
                Some(r) => self.stack[i].regs[r as usize] = Value::Ref(cell.clone()),
                None if i == owner => {
                    let dyn_vars = &mut self.stack[i].rare.make().dyn_vars;
                    dyn_vars.insert(name.to_vec(), cell.clone());
                }
                None => {}
            }
        }
    }

    /// Make CV `cv` of frame `top` a reference to `rc` (a by-ref foreach
    /// variable), keeping the global symbol table in step.
    pub(crate) fn bind_ref_cv(&mut self, top: usize, cv: Reg, rc: Rc<RefCell<Value>>) {
        self.rebind_cv(top, cv, Value::Ref(rc));
        self.sync_global_cv(top, cv);
    }

    /// Bind every named CV of a global-scope frame to its global cell.
    pub(crate) fn bind_global_scope(&mut self, frame: &mut Frame) {
        frame.global_scope = true;
        let proto = frame.proto.clone();
        for (i, name) in proto.cv_var_names.iter().enumerate() {
            let n = name.as_bytes();
            if n.is_empty() || n == b"this" || is_auto_global(n) {
                continue;
            }
            frame.regs[i] = Value::Ref(self.global_cell(n));
        }
    }

    /// `$GLOBALS` read: a by-value copy of the global symbol table (php 8.1+).
    /// Undefined variables are left out, as php skips its IS_UNDEF entries;
    /// a variable that is a PHP reference stays one in the copy
    /// (zend_array_dup keeps a reference that something else shares).
    pub(crate) fn globals_array(&self) -> Value {
        use rhp_values::{ArrayKey, PhpArray};
        // A global-scope frame's slot holding a cell is the symbol-table
        // entry itself in php, not another reference to it.
        let mut held: HashMap<*const RefCell<Value>, usize> = HashMap::new();
        if !self.ref_globals.is_empty() {
            for f in self.stack.iter().filter(|f| f.global_scope) {
                for v in f.regs.iter().take(f.proto.num_cvs as usize) {
                    if let Value::Ref(rc) = v {
                        *held.entry(Rc::as_ptr(rc)).or_default() += 1;
                    }
                }
            }
        }
        let mut a = PhpArray::new();
        for (k, c) in &self.globals {
            let v = c.borrow();
            if matches!(*v, Value::Undef) {
                continue;
            }
            let shared =
                || Rc::strong_count(c) - held.get(&Rc::as_ptr(c)).copied().unwrap_or(0) > 1;
            let v = if self.ref_globals.contains(&k[..]) && shared() {
                Value::Ref(c.clone())
            } else {
                deref(&v)
            };
            a.insert(ArrayKey::from_bytes(k), v);
        }
        Value::Array(a)
    }

    /// Populate the superglobal global cells ($_SERVER, $argv, …) for a CLI run.
    fn seed_superglobals(&mut self) {
        use rhp_values::{ArrayKey, PhpArray};
        if self.sapi.request.is_some() {
            self.seed_request_superglobals();
            return;
        }
        let argv_arr = {
            let mut a = PhpArray::new();
            for arg in &self.argv {
                a.push(Value::str(arg.clone()));
            }
            a
        };
        let argc = self.argv.len() as i64;
        let mut script = self.argv.first().cloned().unwrap_or_default();

        // variables_order: $_SERVER needs 'S', $_ENV 'E'.
        let order = builtins::ini_value(b"variables_order")
            .flatten()
            .unwrap_or_default();
        let has = |c: u8| order.iter().any(|b| b.eq_ignore_ascii_case(&c));
        // sapi_cli_register_variables: the environment, then the script
        // names, then the request time; argv/argc come last.
        let mut server = PhpArray::new();
        for (k, v) in std::env::vars() {
            server.insert(
                ArrayKey::from_bytes(k.as_bytes()),
                Value::str(v.into_bytes()),
            );
        }
        // sapi_cli_register_variables: filenames are empty for stdin (and
        // for `-r` code).
        let mut script_fn = std::mem::take(&mut self.script_filename);
        if self.hide_script {
            script.clear();
            script_fn.clear();
        }
        for (k, v) in [
            (&b"PHP_SELF"[..], &script[..]),
            (b"SCRIPT_NAME", &script),
            (b"SCRIPT_FILENAME", &script_fn),
            (b"PATH_TRANSLATED", &script_fn),
            (b"DOCUMENT_ROOT", b""),
        ] {
            server.insert(ArrayKey::from_bytes(k), Value::str(v));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        server.insert(
            ArrayKey::from_bytes(b"REQUEST_TIME_FLOAT"),
            Value::Float(now),
        );
        server.insert(
            ArrayKey::from_bytes(b"REQUEST_TIME"),
            Value::Int(now as i64),
        );
        server.insert(
            ArrayKey::from_bytes(b"argv"),
            Value::Array(argv_arr.clone()),
        );
        server.insert(ArrayKey::from_bytes(b"argc"), Value::Int(argc));

        let set = |vm: &mut Vm, name: &[u8], v: Value| {
            *vm.global_cell(name).borrow_mut() = v;
        };
        // php's CLI order: argv/argc (register_argc_argv), the request
        // auto-globals, then $_SERVER; $_ENV/$_REQUEST are created on first use.
        set(self, b"argv", Value::Array(argv_arr));
        set(self, b"argc", Value::Int(argc));
        for empty in [&b"_GET"[..], b"_POST", b"_COOKIE", b"_FILES"] {
            set(self, empty, Value::Array(PhpArray::new()));
        }
        if !has(b'S') {
            server = PhpArray::new();
        }
        let filtered_server = builtins::main::sapi::filtered_server_vars(&server);
        builtins::main::sapi::apply_default_filter_server(self, &mut server);
        set(self, b"_SERVER", Value::Array(server));
        let mut env = PhpArray::new();
        for (k, v) in std::env::vars().filter(|_| has(b'E')) {
            env.insert(
                ArrayKey::from_bytes(k.as_bytes()),
                Value::str(v.into_bytes()),
            );
        }
        // ext/filter's copies of the input (php_sapi_filter).
        let empty = PhpArray::new();
        builtins::main::sapi::set_filter_input(&empty, &empty, &empty, filtered_server, &env);
        self.jit_globals.insert(b"_ENV".to_vec(), Value::Array(env));
        // ($_SESSION exists once ext/session creates it.)
        self.jit_globals
            .insert(b"_REQUEST".to_vec(), Value::Array(PhpArray::new()));
    }

    /// Bind a frame's superglobal CVs to their shared global cells.
    #[inline]
    pub(crate) fn bind_superglobals(&mut self, frame: &mut Frame) {
        if !frame.proto.superglobals.is_empty() {
            self.bind_superglobals_slow(frame);
        }
    }

    #[inline(never)]
    fn bind_superglobals_slow(&mut self, frame: &mut Frame) {
        for (cv, name) in frame.proto.superglobals.clone() {
            if name.as_bytes() == b"GLOBALS" {
                continue; // `$GLOBALS` compiles to its own opcodes
            }
            let cell = self.global_cell(name.as_bytes());
            frame.regs[cv as usize] = Value::Ref(cell);
        }
    }

    /// Set (or override) an engine constant, e.g. the SAPI's `PHP_BINARY`.
    pub fn set_constant(&mut self, name: &str, value: Value) {
        self.constants.insert(name.as_bytes().to_vec(), value);
    }

    /// Record the top-level script's filesystem path (for `Phar::mapPhar`).
    pub fn set_main_script_path(&mut self, path: impl Into<Vec<u8>>) {
        self.main_script_path = Some(path.into());
    }

    /// php-cli's `script_filename`, `$_SERVER['SCRIPT_FILENAME']`: the
    /// script's name as it was given.
    pub fn set_script_filename(&mut self, name: impl Into<Vec<u8>>) {
        self.script_filename = name.into();
    }

    /// php-cli's -H wipes the command line before `$_SERVER` is made, the
    /// script's name with it.
    pub fn hide_script_name(&mut self) {
        self.hide_script = true;
    }

    /// php -a: after the (empty) main script, the readline shell reads and
    /// runs statements until its input ends.
    pub fn set_interactive(&mut self) {
        self.cli_mode = Some(CliMode::Shell);
    }

    /// Skip auto_prepend_file and auto_append_file (`-r` code).
    pub fn disable_auto_prepend(&mut self) {
        self.auto_prepend = false;
    }

    /// A fatal error bailed out (php_error_cb's
    /// zend_objects_store_mark_destructed): no object alive now runs its
    /// destructor. Objects created later (by shutdown functions) still do.
    pub(crate) fn mark_objects_destructed(&mut self) {
        self.unclean_shutdown = true;
        let marked = std::mem::take(&mut self.destructibles);
        self.marked_destructed.extend(marked);
    }

    /// Remember a new object whose class defines `__destruct` or has a
    /// native `dtor_obj`, `dtor_obj_after` or `free_obj_host` (that is not `free_on_request`).
    pub(crate) fn track_destructible(&mut self, h: &ObjectHandle) {
        let cls = h.borrow().class;
        if self.is_destructible(cls) {
            self.track(h);
        }
    }

    /// Whether [`Vm::track_destructible`] remembers objects of class `cls`.
    pub(crate) fn is_destructible(&self, cls: rhp_values::ClassId) -> bool {
        self.class(cls).handlers.is_some_and(|t| {
            t.dtor_obj.is_some()
                || t.dtor_obj_after.is_some()
                || (t.free_obj_host.is_some() && !t.free_on_request)
        }) || self.lookup_method(cls, b"__destruct").is_some()
    }

    /// Puts `h` on the destructor list, once.
    pub(crate) fn track(&mut self, h: &ObjectHandle) {
        let id = h.borrow().id;
        if rhp_values::gc::flags(id) & rhp_values::gc::TRACKED == 0 {
            rhp_values::gc::set_flag(id, rhp_values::gc::TRACKED, true);
            self.destructibles.push_back(h.clone());
        }
    }

    /// Destruct `h` (already removed from the tracking list, so it runs at
    /// most once): the class's native `dtor_obj` first, then `__destruct`
    /// (zend_objects_destroy_object) and `dtor_obj_after`, then
    /// `free_obj_host` unless the destructor kept a reference.
    pub(crate) fn call_destructor(&mut self, h: ObjectHandle) -> Result<(), Thrown> {
        self.destroy_object(&h, false)
    }

    /// Whether objects of class `cls` are only tracked for their
    /// `free_obj_host`: php runs no destructor for them.
    pub(crate) fn only_freed(&self, cls: rhp_values::ClassId) -> bool {
        self.class(cls).handlers.is_some_and(|t| {
            t.dtor_obj.is_none() && t.dtor_obj_after.is_none() && t.free_obj_host.is_some()
        }) && self.lookup_method(cls, b"__destruct").is_none()
    }

    /// The object's `free_obj_host`.
    pub(crate) fn free_object_host(&mut self, h: &ObjectHandle) -> Result<(), Thrown> {
        let cls = h.borrow().class;
        match self.class(cls).handlers.and_then(|t| t.free_obj_host) {
            Some(f) => f(self, h),
            None => Ok(()),
        }
    }

    /// zend_objects_store_free_object_storage: `free_obj_host` of the
    /// objects that outlived the destructors. Until here the shutdown code
    /// (a session handler) can use them.
    fn free_object_storage(&mut self) -> Result<(), Thrown> {
        for h in std::mem::take(&mut self.free_at_end) {
            let r = self.free_object_host(&h);
            if Rc::strong_count(&h) > 1 {
                self._request_state.left.push(Value::Object(h));
            }
            r?;
        }
        Ok(())
    }

    /// [`Vm::call_destructor`]; at the end of the request (`at_end`) an
    /// object that is still referenced is only freed after the shutdown.
    pub(crate) fn destroy_object(&mut self, h: &ObjectHandle, at_end: bool) -> Result<(), Thrown> {
        let (cls, id) = {
            let o = h.borrow();
            (o.class, o.id)
        };
        rhp_values::gc::set_flag(id, rhp_values::gc::TRACKED, false);
        if self.generators.contains_key(&id) {
            return self.gen_dtor(id);
        }
        let handlers = self.class(cls).handlers;
        let native = match handlers.and_then(|t| t.dtor_obj) {
            Some(f) => f(self, h),
            None => Ok(()),
        };
        let mut kept = false;
        // zend_objects_destroy_object: a lazy object is not destructed.
        let lazy = h.borrow().is_lazy();
        let mut dtor = self.lookup_method(cls, b"__destruct").filter(|_| !lazy);
        if let Some(m) = &dtor {
            if m.visibility != Visibility::Public {
                // The destructor's visibility against the releasing scope.
                let vis = if m.visibility == Visibility::Private {
                    "private"
                } else {
                    "protected"
                };
                let cname = self.class_name_lossy(cls);
                if self.no_code_running() {
                    let msg = format!(
                        "Call to {vis} {cname}::__destruct() from global scope during shutdown ignored"
                    );
                    self.raise_error_at(
                        rhp_values::E_WARNING,
                        &rhp_values::text::bytes(&msg),
                        b"Unknown".to_vec(),
                        0,
                    );
                    dtor = None;
                } else {
                    let scope = self.stack.last().and_then(|f| f.defining_class);
                    if !self.method_accessible(m, scope) {
                        let from = match scope {
                            Some(c) => format!("scope {}", self.class_name_lossy(c)),
                            None => "global scope".to_string(),
                        };
                        return Err(Thrown::error(
                            "Error",
                            format!("Call to {vis} {cname}::__destruct() from {from}"),
                        ));
                    }
                }
            }
        }
        if let Some(m) = dtor {
            let before = Rc::strong_count(h);
            let r = self.call_sync(&m, Some(h.clone()), cls, Vec::new());
            if let Some(f) = handlers.and_then(|t| t.dtor_obj_after) {
                let after = f(self, h, r.is_err());
                r.and(after)?;
            } else {
                r?;
            }
            kept = Rc::strong_count(h) > before;
        } else if let Some(f) = handlers.and_then(|t| t.dtor_obj_after) {
            f(self, h, false)?;
        }
        let freed = match handlers.and_then(|t| t.free_obj_host) {
            Some(_) if at_end && Rc::strong_count(h) > 1 => {
                self.free_at_end.push(h.clone());
                Ok(())
            }
            Some(f) if !kept => {
                // What the storage held goes with it, before the handle.
                let mut held = Vec::new();
                if let Some(get_gc) = handlers.and_then(|t| t.get_gc) {
                    get_gc(h, &mut held);
                }
                let r = f(self, h);
                for v in held {
                    self.note_drop(&v);
                }
                r
            }
            _ => Ok(()),
        };
        native.and(freed)
    }

    /// Destruct every tracked object nothing else references any more (php
    /// destructs on the refcount reaching zero): the scan, in list order.
    pub(crate) fn collect_released(&mut self) -> Result<(), Thrown> {
        if self.scan_waits() {
            return self.collect_put_off();
        }
        let n = self.destructibles.len();
        self.releases.scanned = self.releases.scanned.saturating_add(n);
        self.dtor_pending_checks = 0;
        self.collect_released_now()
    }

    /// Destruct every tracked object nothing references any more (a full
    /// scan, repeated until no destructor releases further objects).
    pub(crate) fn collect_released_now(&mut self) -> Result<(), Thrown> {
        self.releases.owed = false;
        self.releases.checks = self.releases.checks.wrapping_add(1);
        let mut pending: Option<Thrown> = None;
        loop {
            let more = self.drop_freed_generators();
            let put_off = self.collect_put_off();
            let r = match put_off {
                Ok(()) if !crate::release::any_released(&self.destructibles) => {
                    if more {
                        continue;
                    }
                    break;
                }
                Ok(()) => {
                    let (released, kept): (Vec<_>, Vec<_>) =
                        std::mem::take(&mut self.destructibles)
                            .into_iter()
                            .partition(|h| Rc::strong_count(h) == 1);
                    self.destructibles = kept.into();
                    let paid = released.len() * 4096;
                    self.releases.scanned = self.releases.scanned.saturating_sub(paid);
                    self.run_released(released, false)
                }
                r => r,
            };
            match r {
                Ok(()) => {}
                Err(e) if !e.is_catchable() => return Err(e),
                Err(e) => {
                    let e = self.materialize(e, None);
                    if let Some(prev) = pending.take() {
                        self.chain_previous(&e, prev);
                    }
                    pending = Some(e);
                }
            }
        }
        pending.map_or(Ok(()), Err)
    }

    /// php_request_shutdown: 1. the `register_shutdown_function` callbacks,
    /// in order (including ones registered meanwhile; an `exit` or uncaught
    /// throwable stops the rest), 2. destructors — globals holding the only
    /// reference to an object first (in reverse order), then every remaining
    /// object in creation order, 3. flush all output buffers. `on_throw`
    /// handles an `exit` / uncaught throwable (`Some(code)`: it ends that
    /// step with this exit status). Runs with {main}'s globals in scope.
    fn shutdown_sequence(
        &mut self,
        mut status: i32,
        on_throw: &mut ShutdownThrow,
    ) -> Result<i32, Thrown> {
        self.oom_reset();
        // 1. shutdown functions
        let mut i = 0;
        while i < self.shutdown_functions.len() {
            let (cb, args) = self.shutdown_functions[i].clone();
            i += 1;
            self.enter_shutdown_scope();
            let r = self.call_and_release(&cb, args);
            // zend_call_function's interrupt check after the call.
            if let Err(t) = r.and_then(|_| self.oom_interrupt()) {
                self.enter_shutdown_scope();
                if let Some(c) = on_throw(self, t)? {
                    status = c;
                    break;
                }
            }
        }
        // php_free_shutdown_functions is step 7: the callbacks (and their
        // object handles) live until after the destructors.
        let registered = std::mem::take(&mut self.shutdown_functions);
        self.shutdown_names.clear();
        // 2. destructors
        self.enter_shutdown_scope();
        if let Some(c) = self.shutdown_destructors(on_throw)? {
            status = c;
        } else if let Err(t) = self.oom_interrupt() {
            self.enter_shutdown_scope();
            if let Some(c) = on_throw(self, t)? {
                status = c;
            }
        }
        self.forget_destructibles();
        // (streams that only those objects held close with them, before the
        // modules' RSHUTDOWN)
        if let Err(t) = self.reap_dropped_streams() {
            self.enter_shutdown_scope();
            if let Some(c) = on_throw(self, t)? {
                status = c;
            }
        }
        // 3. php_output_end_all: finalize each buffer into the one below it
        // (an exception from a handler is fatal here).
        self.enter_shutdown_scope();
        self.output_end_all();
        if let Some(t) = self.pending_throw.take() {
            self.enter_shutdown_scope();
            if let Some(c) = on_throw(self, t)? {
                status = c;
            }
            self.output_end_all();
        }
        // zend_deactivate_modules: the modules' RSHUTDOWN (the session is
        // written and closed).
        self.enter_shutdown_scope();
        if let Err(t) = builtins::request_deactivate(self) {
            self.enter_shutdown_scope();
            if let Some(c) = on_throw(self, t)? {
                status = c;
            }
        }
        // 6. php_output_deactivate sends the headers: a callback of
        // header_register_callback can still autoload.
        self.enter_shutdown_scope();
        self.sapi_send_headers();
        if let Some(t) = self.pending_throw.take() {
            self.enter_shutdown_scope();
            if let Some(c) = on_throw(self, t)? {
                status = c;
            }
        }
        // 7. the shutdown functions and 8. the autoloaders go, with what only
        // their closures hold.
        drop(registered);
        for autoloaders in [false, true] {
            if autoloaders {
                self.autoloaders.clear();
            }
            self.enter_shutdown_scope();
            let r = self
                .collect_released_now()
                .and_then(|()| self.reap_dropped_streams());
            if let Some(t) = r.err().or_else(|| self.pending_throw.take()) {
                self.enter_shutdown_scope();
                if let Some(c) = on_throw(self, t)? {
                    status = c;
                }
            }
        }
        // zend_deactivate closes the resource list: streams still open with
        // filters run them a last time.
        self.enter_shutdown_scope();
        let r = self
            .close_filtered_streams()
            .and_then(|()| self.free_object_storage());
        // (What PHP code threw there has been reported.)
        if let Some(c) = self.closing_status.take() {
            status = c;
        }
        if let Some(t) = r.err().or_else(|| self.pending_throw.take()) {
            self.enter_shutdown_scope();
            if let Some(c) = on_throw(self, t)? {
                status = c;
            }
        }
        self.pending_throw = None;
        self.shutdown_functions.clear();
        self.stack.clear();
        Ok(status)
    }

    /// The destructor list lets go of its objects: what a bailout or an
    /// exception left there is not destructed any more. Those with a
    /// `free_obj_host` wait for it ([`Vm::free_object_storage`]); what other
    /// garbage holds goes with the engine.
    fn forget_destructibles(&mut self) {
        let marked = std::mem::take(&mut self.marked_destructed);
        let listed = std::mem::take(&mut self.destructibles);
        for h in marked.into_iter().chain(listed) {
            let cls = h.borrow().class;
            let t = self.class(cls).handlers;
            if t.is_some_and(|t| t.free_obj_host.is_some()) {
                self.free_at_end.push(h);
            } else if Rc::strong_count(&h) > 1 {
                self._request_state.left.push(Value::Object(h));
            }
        }
    }

    /// The stack shutdown code runs on: just {main}'s frame (so `global`
    /// still reaches the script's variables), shown in traces as php's
    /// `[internal function]` caller. Frames left above it by an earlier
    /// shutdown step are dropped.
    pub(crate) fn enter_shutdown_scope(&mut self) {
        if self.in_shutdown_scope && !self.stack.is_empty() {
            self.stack.truncate(1);
            return;
        }
        self.stack.clear();
        match self.finished_main.take() {
            Some(mut main) => {
                let mut p = (*main.proto).clone();
                p.debug.file = rhp_values::PhpStr::from("");
                p.flags.insert(rhp_bytecode::ProtoFlags::SHUTDOWN_SCOPE);
                // {main}'s temporaries are dead once it finished (php frees
                // TMP/VAR slots as it goes): only its variables keep values.
                let ncv = (p.num_cvs as usize).min(main.regs.len());
                for r in &mut main.regs[ncv..] {
                    *r = Value::Null;
                }
                main.proto = Rc::new(p);
                main.finished();
                main.sites = std::ptr::null();
                self.stack.push(main);
            }
            None => self.push_internal_main(),
        }
        self.in_shutdown_scope = true;
    }

    /// php's `shutdown_destructors`. With no code running an exception from
    /// a destructor goes to the exception handler at once, and the other
    /// destructors still run; the fatal error for one without a handler
    /// bails out. The status `on_throw` ended with, if it did.
    fn shutdown_destructors(
        &mut self,
        on_throw: &mut ShutdownThrow,
    ) -> Result<Option<i32>, Thrown> {
        self.dtor_pending_checks = usize::MAX / 2;
        let r = self.collect_released();
        if let Some(c) = self.destructor_threw(r, on_throw)? {
            return Ok(Some(c));
        }
        // Globals holding the sole reference to an object, last first, until
        // nothing changes (php's `zval_call_destructor` sweep over the global
        // symbol table).
        loop {
            let mut changed = false;
            let names: Vec<Vec<u8>> = self.globals.keys().rev().cloned().collect();
            for name in names {
                let Some(cell) = self.globals.get(&name[..]).cloned() else {
                    continue;
                };
                // A global that is a PHP reference (made one by `global`,
                // `=&`, by-ref passing, or aliased beyond the table and the
                // global-scope frames' own slots) is not an object.
                if self.ref_globals.contains(&name) {
                    continue;
                }
                let frame_slots = self
                    .stack
                    .iter()
                    .flat_map(|f| f.regs.iter())
                    .filter(|v| matches!(v, Value::Ref(r) if Rc::ptr_eq(r, &cell)))
                    .count();
                if Rc::strong_count(&cell) != 2 + frame_slots {
                    continue; // (+1: our clone)
                }
                // A Closure is an object too: freeing the last one releases
                // what it captured.
                let sole_closure =
                    matches!(&*cell.borrow(), Value::Closure(c) if Rc::strong_count(c) == 1);
                if sole_closure {
                    self.globals.shift_remove(&name[..]);
                    let v = std::mem::replace(&mut *cell.borrow_mut(), Value::Null);
                    drop(v);
                    let r = self.collect_released_now();
                    if let Some(c) = self.destructor_threw(r, on_throw)? {
                        return Ok(Some(c));
                    }
                    changed = true;
                    continue;
                }
                let h = match &*cell.borrow() {
                    Value::Object(h) => h.clone(),
                    _ => continue,
                };
                let ptr = Rc::as_ptr(&h) as usize;
                let idx = self
                    .destructibles
                    .iter()
                    .position(|d| Rc::as_ptr(d) as usize == ptr);
                // owners: the global + (if tracked) our list + our clone
                if Rc::strong_count(&h) != 2 + idx.is_some() as usize {
                    continue;
                }
                drop(h);
                self.globals.shift_remove(&name[..]);
                let v = std::mem::replace(&mut *cell.borrow_mut(), Value::Null);
                if idx.is_none() {
                    // (What it holds goes in its class's order.)
                    self.note_drop(&v);
                }
                drop(v);
                if let Some(h) = idx.and_then(|i| self.destructibles.remove(i)) {
                    let base = self.steps_base();
                    let mut r = self.run_released(vec![h], true);
                    loop {
                        if let Some(c) = self.destructor_threw(r, on_throw)? {
                            return Ok(Some(c));
                        }
                        if !self.steps_left(base) {
                            break;
                        }
                        r = self.run_steps(base, true);
                    }
                }
                // Objects only the freed one held die with it.
                let r = self.collect_released_now();
                if let Some(c) = self.destructor_threw(r, on_throw)? {
                    return Ok(Some(c));
                }
                changed = true;
            }
            if !changed {
                break;
            }
        }
        // Then every object still alive, in the order of the handles (objects
        // created by destructors included). From here on freed handles are
        // not reused (zend_objects_store_call_destructors).
        rhp_values::handles::stop_object_id_reuse();
        let id = |h: &ObjectHandle| h.try_borrow().map_or(0, |o| o.id);
        self.destructibles.make_contiguous().sort_by_key(id);
        while let Some(h) = self.destructibles.pop_front() {
            let mut r = self.destroy_object(&h, true);
            // (Never freed here, even when the destructor let go of it.)
            self._request_state.left.push(Value::Object(h));
            loop {
                if let Some(c) = self.destructor_threw(r, on_throw)? {
                    return Ok(Some(c));
                }
                r = self.collect_put_off();
                if r.is_ok() {
                    break;
                }
            }
        }
        Ok(None)
    }

    /// A destructor [`Self::shutdown_destructors`] ran ended with `r`:
    /// `Some` status when no more of them run.
    fn destructor_threw(
        &mut self,
        r: Result<(), Thrown>,
        on_throw: &mut ShutdownThrow,
    ) -> Result<Option<i32>, Thrown> {
        let Err(t) = r else { return Ok(None) };
        self.enter_shutdown_scope();
        let ended = on_throw(self, t)?;
        self.enter_shutdown_scope();
        Ok(ended)
    }

    /// Execute a compiled program; returns the process exit code.
    fn run(&mut self, prog: &Program) -> Result<i32, Thrown> {
        // The request's memory accounting starts here, with its limits
        // (compiling the main script doesn't count, as with opcache).
        builtins::apply_memory_limits();
        rhp_values::mem::begin_request();
        let unit = self.install_program(prog)?;
        // Bind the standard stream resources (CLI SAPI) once.
        if self.streams.is_empty() {
            // Forget drops left over from a previous VM on this thread.
            rhp_values::take_dropped_streams();
            let stdin = self.std_stream(StreamState::Stdin, 0, b"php://stdin", b"rb");
            let stdout = self.std_stream(StreamState::Stdout, 1, b"php://stdout", b"wb");
            let stderr = self.std_stream(StreamState::Stderr, 2, b"php://stderr", b"wb");
            // (php-cli's --rf, --rc, --re and --rz run without them.)
            let reflects = matches!(self.cli_mode, Some(CliMode::Reflection { .. }));
            if builtins::main::sapi::sapi_name() == "cli" && !reflects {
                self.constants.insert(b"STDIN".to_vec(), stdin);
                self.constants.insert(b"STDOUT".to_vec(), stdout);
                self.constants.insert(b"STDERR".to_vec(), stderr);
            } else {
                // Only php-cli defines the standard stream constants (web
                // code tests `defined('STDIN')` to detect a console).
                for k in [&b"STDIN"[..], b"STDOUT", b"STDERR"] {
                    self.constants.remove(k);
                }
                if !reflects {
                    self.constants.remove(&b"PHP_CLI_PROCESS_TITLE"[..]);
                }
            }
            // php_request_startup: the output_handler / output_buffering
            // buffer opens before php_hash_environment builds the request
            // superglobals (whose warnings then land in it).
            self.output_startup();
            self.seed_superglobals();
            self.oom_startup()?;
            // zlib's and tidy's RINIT (zend_activate_modules): their output
            // handlers
            if let Err(t) = builtins::output_handlers_startup(self) {
                self.pending_throw.get_or_insert(t);
            }
        }
        // The modules' RINIT (session.auto_start), before any user class
        // exists.
        // (Request startup: its diagnostics are "in Unknown on line 0".)
        self.sapi.startup = true;
        let activated = builtins::request_activate(self);
        self.sapi.startup = false;
        activated?;
        let top = self.register_decl_classes(prog, unit);
        // Preloaded functions and classes exist before the script compiles.
        self.install_preload();
        let mut main_frame = Frame::new(prog.main.clone(), unit, 0);
        self.bind_superglobals(&mut main_frame);
        // {main}'s variables are the global symbol table's entries.
        self.bind_global_scope(&mut main_frame);
        self.stack.push(main_frame);
        // php_execute_script: the script runs under max_execution_time
        // (max_input_time covered reading the input).
        builtins::zend::timeout::script_startup();
        // auto_prepend_file runs first, required in the global scope
        // (php_execute_script's zend_execute_scripts).
        let prepend = builtins::ini_value(b"auto_prepend_file")
            .flatten()
            .filter(|p| !p.is_empty() && self.auto_prepend);
        let prepended = match prepend {
            Some(path) => self.run_auto_prepend(path),
            None => Ok(()),
        };
        // php opens and compiles the main script only now.
        let prepended = prepended.and_then(|_| {
            if let Some(path) = self.main_unopened.take() {
                // (looked up again for its errno)
                self.unopenable(0, &path);
                return Err(self.required_unopened(&path));
            }
            if let Some((file, e)) = self.main_compile_error.take() {
                return Err(self.main_compile_failed(&file, e));
            }
            // (No frame runs while it compiles.)
            let mut main_frame = self.stack.pop().expect("{main}");
            self.push_internal_main();
            let r = self.declare_main(prog, top);
            self.stack.pop();
            self.bind_global_scope(&mut main_frame);
            self.stack.push(main_frame);
            r
        });
        // zend_execute_script raises an out-of-memory error still pending
        // when the script ends.
        match prepended
            .and_then(|_| self.run_loop())
            .and_then(|v| self.oom_interrupt().map(|_| v))
        {
            Ok(v) => {
                self.main_ret = Some(v);
                Ok(self.sapi.exit_status)
            }
            // exit(n) sets EG(exit_status): a later bailout (a client
            // abort in a shutdown function) keeps it.
            Err(Thrown::Exit(code)) => {
                self.sapi.exit_status = code;
                Ok(code)
            }
            Err(other) => Err(other),
        }
    }

    /// The prelude of `prog` and its unit, the first one.
    fn install_program(&mut self, prog: &Program) -> Result<crate::UnitId, Thrown> {
        // The prelude functions; the script's own are declared once it
        // compiles ([`Self::declare_main`]).
        for (idx, proto) in prog.functions[..prog.num_prelude_functions]
            .iter()
            .enumerate()
        {
            // Engine helpers are builtins, not prelude functions, so a user
            // function may take any helper's name.
            debug_assert!(!crate::calls::is_helper_function(proto.name.as_bytes()));
            self.functions.push(UnitFn {
                proto: proto.clone(),
                unit: 0,
            });
            self.add_fn_name(proto.name.as_bytes().to_ascii_lowercase(), idx);
        }
        // The main script is unit 0: register its anonymous closure /
        // arrow-function protos (indexed by fnidx).
        self.decl_classes.clear();
        self.decl_runtime.clear();
        let unit = self.add_unit(prog);
        debug_assert_eq!(unit, 0);
        // Link the built-in prelude classes, then hoist the user's top-level
        // classes (those whose dependencies are available); the rest, and
        // nested declarations, are declared when execution reaches them.
        // (Engine data php has before a request starts: not counted. The upload
        // progress of a request body needs the classes.)
        rhp_values::mem::uncounted(|| {
            self.install_prelude(&prog.classes[..prog.num_prelude_classes])
        })?;
        self.internal_classes = self.classes.len();
        Ok(unit)
    }

    /// php_lint_script: declare what compiling `prog` declares and run
    /// nothing. False, with the error reported, when that fails: the class
    /// table php binds classes to their parents with is there.
    pub fn lint(&mut self, prog: &Program) -> bool {
        let r = self.install_program(prog).and_then(|unit| {
            let top = self.register_decl_classes(prog, unit);
            self.push_internal_main();
            let r = self.declare_main(prog, top);
            self.stack.pop();
            r
        });
        match r {
            Ok(()) => true,
            Err(t) => {
                // (without a handler that only reports it)
                let _ = self.uncaught_in_main_handled(t);
                false
            }
        }
    }

    /// What compiling the main script does to the request: its diagnostics,
    /// its top-level functions and the classes bound early (`top`). An
    /// exception a user error handler threw (auto_prepend_file may set one)
    /// is returned: the script does not run.
    fn declare_main(
        &mut self,
        prog: &Program,
        top: crate::classes::DeclRanges,
    ) -> Result<(), Thrown> {
        self.report_compiled(prog, false);
        for (idx, proto) in prog
            .functions
            .iter()
            .enumerate()
            .skip(prog.num_prelude_functions)
        {
            let lc = proto.name.as_bytes().to_ascii_lowercase();
            // zend_begin_func_decl: a top-level function whose name the
            // function table already has is a compile error at its
            // declaration, and the compile stops there.
            if self.function_declared(&lc) {
                let file = proto.debug.file.as_bytes().to_vec();
                let e = IncludeError::Compile {
                    message: self.redeclare_function_msg(&lc, &proto.name),
                    line: proto.meta.start_line,
                    diags: Vec::new(),
                };
                return Err(self.main_compile_failed(&file, e));
            }
            let at = self.functions.len();
            debug_assert!(at >= idx);
            self.functions.push(UnitFn {
                proto: proto.clone(),
                unit: 0,
            });
            self.add_fn_name(lc, at);
        }
        self.hoist_decl_classes(top)?;
        match self.pending_throw.take() {
            Some(t) => Err(t),
            None => Ok(()),
        }
    }

    /// Push php's "no user code running" frame: callbacks invoked after the
    /// script (exception handler, shutdown functions) are called from
    /// `[internal function]`.
    fn push_internal_main(&mut self) {
        let mut main = FunctionProto::new(rhp_values::PhpStr::from("{main}"));
        main.debug.file = rhp_values::PhpStr::from("");
        main.flags.insert(rhp_bytecode::ProtoFlags::INTERNAL);
        main.flags.insert(rhp_bytecode::ProtoFlags::SHUTDOWN_SCOPE);
        self.stack.push(Frame::new(Rc::new(main), 0, 0));
    }

    /// Run the script and php's request shutdown (php_execute_script +
    /// php_request_shutdown): an uncaught throwable goes to the exception
    /// handler or is reported, then the shutdown functions run (a fatal or
    /// `exit` in one stops the rest), then every output buffer is flushed.
    /// Returns the exit status; `Err` only for an engine refusal.
    /// auto_prepend_file or auto_append_file, required with no script
    /// running: a file that won't open is reported "in Unknown on line 0",
    /// and the failed require is an E_ERROR (zend_throw_error outside
    /// execution).
    fn run_auto_prepend(&mut self, path: Vec<u8>) -> Result<(), Thrown> {
        let depth = self.stack.len();
        let path_str = String::from_utf8_lossy(&path).into_owned();
        if self.unopenable(depth - 1, &path_str) {
            return Err(self.required_unopened(&path_str));
        }
        let r = self.do_include(depth - 1, path, rhp_bytecode::IncludeKind::Require);
        if r.is_err() {
            self.stack.truncate(depth - 1);
        }
        r.map(|_| ())
    }

    /// Whether a file php_execute_script is to run, `path`, does not open
    /// (it is missing or unreadable, or open_basedir forbids it).
    fn unopenable(&self, top: usize, path: &str) -> bool {
        builtins::main::streams::clear_errno();
        if builtins::main::streams::is_data_url(path.as_bytes()) {
            return false;
        }
        match self.resolve_include_file(top, path) {
            None => true,
            Some((real, crate::include::IncludeSource::File(_))) => {
                builtins::main::fopen_wrappers::refusal(&real).is_some()
            }
            Some(_) => false,
        }
    }

    /// A file php_execute_script was to run and that does not open: the
    /// opener's warnings and the failed require, in Unknown on line 0.
    fn required_unopened(&mut self, path: &str) -> Thrown {
        // (php_check_open_basedir names the path it resolved, if any)
        let real = builtins::zend::virtual_cwd::realpath(path.as_bytes());
        let checked = real.as_deref().unwrap_or(path.as_bytes());
        if let Some(m) = builtins::main::fopen_wrappers::refusal(checked) {
            let msg = format!("Unknown: {m}");
            self.raise_error_at(
                builtins::E_WARNING,
                &rhp_values::text::bytes(&msg),
                b"Unknown".to_vec(),
                0,
            );
        }
        let errno = builtins::main::streams::last_errno().unwrap_or(2);
        let reason = builtins::main::streams::strerror(errno);
        let warning = format!("Unknown: Failed to open stream: {reason}");
        self.raise_error_at(
            builtins::E_WARNING,
            warning.as_bytes(),
            b"Unknown".to_vec(),
            0,
        );
        let ip = builtins::Host::ini_get(self, b"include_path").unwrap_or_default();
        let msg = format!(
            "Failed opening required '{path}' (include_path='{}')",
            lossless(&ip)
        );
        self.fatal_error_at(1, &rhp_values::text::bytes(&msg), b"Unknown".to_vec(), 0)
    }

    pub fn run_main(&mut self, prog: &Program) -> Result<i32, Thrown> {
        // The hard timeout's message names where the script is; the engine
        // does not move while it runs.
        builtins::zend::timeout::set_locator(self as *const Vm as *const (), locate);
        let r = self.run_main_located(prog);
        builtins::zend::timeout::clear_locator();
        r
    }

    fn run_main_located(&mut self, prog: &Program) -> Result<i32, Thrown> {
        let status = match self.run(prog) {
            // The script returned (not `exit`): auto_append_file next.
            Ok(c) if self.main_ret.is_some() => self.auto_append(c)?,
            Ok(c) => c,
            Err(t) => match self.uncaught_in_main_handled(t)? {
                // The exception handler took it: zend_execute_script
                // succeeded, so the append file still runs.
                None => self.auto_append(self.sapi.exit_status)?,
                Some(c) => c,
            },
        };
        let status = match self.cli_mode.take() {
            Some(mode) => self.run_cli_mode(mode)?,
            None => status,
        };
        let status = self.primary_script_done(status)?;
        let status = self.shutdown_sequence(status, &mut |vm, t| vm.shutdown_throw(t))?;
        // php_request_shutdown sends the headers if no output did: a throw
        // from the header_register_callback callback is reported there.
        self.sapi_send_headers();
        if let Some(t) = self.pending_throw.take() {
            return Ok(self.top_level_throw(t)?.unwrap_or(255));
        }
        Ok(status)
    }
}

impl Vm {
    /// A throwable that left the primary script: the exception handler or
    /// the fatal report, on the shutdown stack. `None` when the exception
    /// handler took the throwable, else the exit status.
    fn uncaught_in_main_handled(&mut self, t: Thrown) -> Result<Option<i32>, Thrown> {
        self.enter_shutdown_scope();
        if t.is_catchable() {
            // The unwound frames' locals were destroyed on the way out
            // (php runs their destructors before the exception reaches
            // the handler or the fatal report).
            self.dtor_pending_checks = usize::MAX / 2;
            let _ = self.collect_released();
        }
        // Reporting it does not bail out (E_DONT_BAIL), but an exception from
        // the handler does: no code was running.
        let handler =
            matches!(self.exception_handlers.last(), Some(h) if !matches!(h, Value::Null));
        if handler {
            self.shutdown_throw(t)
        } else {
            self.top_level_throw(t)
        }
    }

    /// [`Self::top_level_throw`] for a throwable from a call made while no
    /// code was running (zend_throw_exception_internal): the fatal error for
    /// it bails out, which sets CG(unclean_shutdown); so does an `exit`.
    fn shutdown_throw(&mut self, t: Thrown) -> Result<Option<i32>, Thrown> {
        let ended = self.top_level_throw(t)?;
        self.unclean_shutdown |= ended.is_some();
        Ok(ended)
    }

    /// php_execute_script's auto_append_file, once the primary script
    /// succeeded: required in the global scope, its return value unused.
    /// Its own `exit` or uncaught throwable ends the script as one in the
    /// primary script would.
    fn auto_append(&mut self, status: i32) -> Result<i32, Thrown> {
        if !self.auto_prepend {
            return Ok(status);
        }
        let Some(r) = self.run_auto_append() else {
            return Ok(status);
        };
        // An exit or a fatal error bails out of php_execute_script: the
        // script's return value no longer counts (a cli-server router's).
        match r {
            Ok(()) => Ok(self.sapi.exit_status),
            Err(Thrown::Exit(code)) => {
                self.main_ret = None;
                Ok(code)
            }
            Err(t) => match self.uncaught_in_main_handled(t)? {
                None => Ok(0),
                Some(c) => {
                    self.main_ret = None;
                    Ok(c)
                }
            },
        }
    }

    /// auto_append_file, if set, required in the global scope; `None`
    /// when there is none.
    pub(crate) fn run_auto_append(&mut self) -> Option<Result<(), Thrown>> {
        let path = builtins::ini_value(b"auto_append_file")
            .flatten()
            .filter(|p| !p.is_empty())?;
        // {main} is back on the stack (as for the cli-server's next
        // primary script), or the shutdown scope is after an exception
        // the handler took.
        let pushed = self.stack.is_empty();
        if pushed {
            let Some(mut main) = self.finished_main.take() else {
                return Some(Ok(()));
            };
            main.finished();
            self.stack.push(main);
        }
        let depth = self.stack.len();
        let path_str = String::from_utf8_lossy(&path).into_owned();
        Some(if self.unopenable(depth - 1, &path_str) {
            let t = self.unopened_alone(&path_str);
            if pushed {
                self.finished_main = self.stack.pop();
            }
            Err(t)
        } else {
            // Run as php runs it (zend_execute_script): its {main} in place
            // of the finished one, in the global scope.
            let main_ret = self.main_ret.take();
            self.primary_next = true;
            let r = self.do_include(depth - 1, path, rhp_bytecode::IncludeKind::Require);
            self.primary_next = false;
            self.main_ret = main_ret;
            if pushed && self.stack.len() >= depth {
                self.stack.truncate(depth);
                self.finished_main = self.stack.pop();
            }
            r.map(|_| ())
        })
    }

    /// [`Self::required_unopened`] with {main} set aside: no script runs
    /// then.
    fn unopened_alone(&mut self, path: &str) -> Thrown {
        let stack = std::mem::replace(
            &mut self.stack,
            crate::frame_stack::FrameStack::new(self.mem),
        );
        let t = self.required_unopened(path);
        self.stack = stack;
        t
    }

    /// php_execute_script returned: tell the SAPI ([`Sapi::script_done`]),
    /// and run the script it names next, if any, in the same request.
    ///
    /// [`Sapi::script_done`]: builtins::main::sapi::Sapi::script_done
    fn primary_script_done(&mut self, mut status: i32) -> Result<i32, Thrown> {
        while let Some(next) = self.notify_script_done() {
            status = match self.run_next_primary(next) {
                Ok(()) => self.auto_append(self.sapi.exit_status)?,
                Err(Thrown::Exit(code)) => code,
                Err(t) => match self.uncaught_in_main_handled(t)? {
                    None => self.auto_append(0)?,
                    Some(c) => c,
                },
            };
        }
        Ok(status)
    }

    /// Call the SAPI's `script_done` with the primary script's return value
    /// (`None` when it did not return: a compile error, `exit`, a throw).
    pub fn notify_script_done(&mut self) -> Option<Vec<u8>> {
        let ret = self.main_ret.take();
        let last = self
            .last_error
            .as_ref()
            .map(|(t, m, f, l)| (*t, &m[..], &f[..], *l));
        let s = &mut self.sapi;
        s.sapi.script_done(builtins::main::sapi::ScriptDone {
            ret: ret.as_ref(),
            response: &mut s.response,
            last_error: last,
        })
    }

    /// php_execute_script for another primary script of the request: in
    /// its directory, in the global scope of the one before.
    fn run_next_primary(&mut self, path: Vec<u8>) -> Result<(), Thrown> {
        self.run_primary_file(path, true)
    }

    /// php_execute_script for a further primary script, in the global
    /// scope of the one before: auto_prepend_file, then the file, in its
    /// directory when `chdir` (php-cli's -F runs one per line).
    pub(crate) fn run_primary_file(&mut self, path: Vec<u8>, chdir: bool) -> Result<(), Thrown> {
        let slash = path.iter().rposition(|&b| b == b'/');
        if let Some(slash) = slash.filter(|_| chdir) {
            let dir = if slash == 0 {
                &path[..1]
            } else {
                &path[..slash]
            };
            builtins::zend::virtual_cwd::set_cwd(dir);
        }
        let Some(mut main) = self.finished_main.take() else {
            return Ok(());
        };
        main.finished();
        self.stack.push(main);
        let depth = self.stack.len();
        // php_execute_script: auto_prepend_file first, as for the first.
        let prepend = builtins::ini_value(b"auto_prepend_file")
            .flatten()
            .filter(|p| !p.is_empty());
        let r = match prepend {
            Some(p) => self.run_auto_prepend(p),
            None => Ok(()),
        };
        let r = r.and_then(|_| {
            let name = String::from_utf8_lossy(&path);
            if self.unopenable(depth - 1, &name) {
                return Err(self.unopened_alone(&name));
            }
            self.primary_next = true;
            let r = self.do_include(depth - 1, path, rhp_bytecode::IncludeKind::Require);
            self.primary_next = false;
            r
        });
        self.stack.truncate(depth);
        if let Some(main) = self.stack.pop() {
            self.finished_main = Some(main);
        }
        r.map(|v| self.main_ret = Some(v))
    }
}

/// The hard timeout's [`builtins::zend::timeout::Locator`]: the innermost
/// user frame's file and line (zend_get_executed_filename/lineno).
///
/// # Safety
/// `ctx` is the running `Vm`; called from the signal handler, it only reads.
unsafe fn locate(ctx: *const (), buf: &mut [u8]) -> Option<(usize, u32)> {
    // SAFETY: run_main installed its own engine, alive until it returns.
    let vm = unsafe { &*(ctx as *const Vm) };
    let f = vm.stack.iter().rev().find(|f| !f.proto.is_internal())?;
    let file = f.proto.debug.file.as_bytes();
    if file.is_empty() || file.starts_with(b"[") {
        return None;
    }
    let n = file.len().min(buf.len());
    buf[..n].copy_from_slice(&file[..n]);
    Some((n, crate::errors::frame_line(f)))
}

/// php's auto-globals (`$_SERVER`, …, `$GLOBALS`): bound by name in every
/// scope, never as a plain global-scope variable.
fn is_auto_global(name: &[u8]) -> bool {
    matches!(
        name,
        b"GLOBALS"
            | b"_SERVER"
            | b"_GET"
            | b"_POST"
            | b"_REQUEST"
            | b"_SESSION"
            | b"_ENV"
            | b"_COOKIE"
            | b"_FILES"
    )
}
