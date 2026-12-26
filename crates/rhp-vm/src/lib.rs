//! The register bytecode VM.
//!
//! Executes a `rhp_bytecode::Program`. Every arithmetic/compare/concat/cast
//! opcode is a thin wrapper over the verified `rhp_values::ops` / value
//! `conv` functions, and calls go through `rhp_builtins`, so operator and
//! builtin semantics live in one place shared with the rest of the engine.
//!
//! `dispatch` runs the instruction loop. `calls`, `props`, `lvalue`, `types`,
//! `generators` and `include` hold what its handlers call; `errors` raises
//! diagnostics and unwinds exceptions; `lifecycle` builds the engine and runs
//! the shutdown sequence; `host` and `streams` serve the builtins.

mod append;
mod attributes;
mod autoload;
mod builtin_calls;
mod callables;
mod calls;
mod classes;
mod cli_modes;
mod closures;
mod compare;
mod const_link;
mod direct;
mod dispatch;
mod docref;
mod errors;
mod fibers;
mod frame_stack;
mod gc;
mod generators;
mod hooks;
mod host;
mod include;
mod inherit;
mod lazy;
mod lifecycle;
mod link_cache;
mod link_checks;
mod lookup_cache;
mod lvalue;
mod memory;
mod opcache;
mod output;
mod partial;
mod props;
mod reflect;
mod reflect_memo;
mod refsrc;
mod regs;
mod release;
mod request;
mod scope;
mod sites;
mod stream_filters;
mod streams;
mod stub_default;
mod traits;
mod types;
mod user_streams;
mod zpp;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rhp_builtins as builtins;
use rhp_builtins::ini_parse_bool as ini_bool;
use rhp_bytecode::{ClassProto, FunctionProto, Reg};
use rhp_values::ops::deref;
use rhp_values::{ClassId, ObjectHandle, PhpStr, Thrown, Value};

use calls::NativeCall;
use errors::FinallyCont;
use generators::GenRef;
use include::Includer;
use lvalue::{CursorRoot, CursorSteps};
use regs::Regs;
use streams::StreamTable;

pub use cli_modes::CliMode;
pub use include::IncludeError;
pub use link_cache::link_cache_stats;
pub use opcache::share_with_workers as share_opcache_with_workers;

/// [`Vm`]'s `recv_init_cache` key: proto address, parameter, scope.
type RecvInitKey = (usize, u16, Option<ClassId>);

/// The virtual machine: call stack + global tables, running one request
/// under its SAPI.
pub struct Vm {
    /// Typed references and their type sources (see `refsrc`).
    typed_refs: refsrc::TypedRefs,
    /// Active magic-accessor guards: (object id, accessor, property name).
    prop_guards: rustc_hash::FxHashSet<(u32, &'static [u8], PhpStr)>,
    /// The fetch the next magic accessor or ArrayAccess call serves (php's
    /// `BP_VAR_W` below a write, `check_empty` for `empty()`); the next
    /// synchronous call takes it.
    pending_magic_fetch: builtins::MagicFetch,
    /// The fetch the running accessor serves ([`builtins::Host::magic_fetch`]), and
    /// the stack index of that accessor's frame: code it calls runs in
    /// frames above and sees a plain read.
    magic_fetch: (usize, builtins::MagicFetch),
    /// The output layer (main/output.c): the `ob_start` handler stack every
    /// write passes through on its way to [`Vm::emit_stdout`].
    output: output::Output,
    stack: frame_stack::FrameStack,
    /// What call sites resolved to: php's run-time caches. (After `stack`,
    /// whose frames point into it.)
    sites: sites::Sites,
    /// Internal functions' signature argument counts, by defining class
    /// and name (see `Vm::internal_arg_count_error`).
    arg_counts: rustc_hash::FxHashMap<(ClassId, PhpStr), Option<calls::ArgRange>>,
    /// Register files of returned frames, for the next calls.
    reg_pool: frame_stack::RegPool,
    /// An empty box of a frame that returned, for the next frame that
    /// needs one.
    spare_rare: RareBox,
    /// The programs installed so far: the main script is unit 0, then each
    /// included file and eval()'d string, in load order. A program installed
    /// right after one that added no closures and no class declarations
    /// shares that unit, since their bases are equal.
    units: Vec<UnitBase>,
    functions: Vec<UnitFn>,
    fn_names: rustc_hash::FxHashMap<Vec<u8>, usize>, // lowercase name -> index into `functions`
    /// Every unit's closure protos (and conditional functions), indexed by
    /// `ClosureData::fnidx`: a unit's `MakeClosure`/`DeclareFunc` operand
    /// plus its [`UnitBase::closures`].
    closures: Vec<UnitFn>,
    /// The Closure objects shared between evaluations (`closures`).
    closure_cache: closures::ClosureCache,
    /// The bodies compiled for partial applications.
    partials: partial::PartialCache,
    /// Flat table of user class declarations (a unit's `DeclareClass`
    /// operand plus its [`UnitBase::classes`]): each file's top-level
    /// class-likes then its nested ones.
    decl_classes: Vec<DeclSlot>,
    /// `decl_classes` slots declared by an executed `DeclareClass` (not
    /// early-bound): running that declaration again is a redeclaration.
    decl_runtime: std::collections::HashSet<usize>,
    /// Per class id: its position in php's class table — the `decl_classes`
    /// slot it was compiled into (php adds every declaration to the table
    /// at compile time and renames it in place when it is declared), so
    /// `get_declared_classes()` lists classes in compile order.
    class_order: Vec<usize>,
    /// `class_alias()` entries of the class table: (lowercased alias, class,
    /// `decl_classes.len()` when added), for `get_declared_classes()`.
    class_aliases: Vec<(Vec<u8>, ClassId, usize)>,
    constants: host::Constants,
    /// User-defined constant names in definition order (`get_defined_constants`).
    user_const_order: Vec<Vec<u8>>,
    /// The file that declared each (zend_constant's `filename`).
    user_const_files: Vec<Option<Vec<u8>>>,
    /// Attributed global constants' attributes, by constant name.
    const_attrs: HashMap<Vec<u8>, attributes::ConstAttrs>,
    /// The `#[\Deprecated]` global constants whose deprecation is being
    /// raised (php's CONST_PROTECT_RECURSION).
    const_guard: Vec<Vec<u8>>,
    /// After max_execution_time ran out: the (frame, pc) of the last user
    /// instruction run. php raises the timeout where a jump lands or a
    /// function starts (its VM interrupt checks).
    timeout_prev: Option<(usize, usize)>,
    /// EG(ticks_count): statements run under `declare(ticks)` since the
    /// tick functions last ran.
    ticks_count: u32,
    /// A jump landed on a loop head: php's layout tests the condition at
    /// the bottom, so its landing is the body start, here (frame, pc).
    timeout_wait: Option<(usize, usize)>,
    /// Builtin calls in progress (innermost last), for exception traces.
    native_calls: Vec<NativeCall>,
    /// `set_exception_handler` stack (innermost last; null = none).
    exception_handlers: Vec<Value>,
    /// `register_shutdown_function` callbacks with their arguments, in order.
    shutdown_functions: Vec<(Value, Vec<Value>)>,
    /// The entries of `shutdown_functions` registered under a name
    /// (register_user_shutdown_function), with their index.
    shutdown_names: Vec<(Vec<u8>, usize)>,
    // lvalue cursor: a root in the current frame (CV or a static-prop cell) +
    // pending path steps. Cursor opcodes are emitted contiguously, so a single
    // cursor never nests.
    cursor_root: CursorRoot,
    cursor_steps: CursorSteps,
    // The global's name when the open cursor is rooted at `$GLOBALS[name]`
    // (`$GLOBALS[name] = &$v` rebinds the symbol-table entry itself).
    cursor_global: Option<Vec<u8>>,
    // OOP class table (see `classes` module).
    classes: Vec<classes::ClassEntry>,
    class_ids: rustc_hash::FxHashMap<Vec<u8>, ClassId>, // lowercase name -> id
    /// What class names in protos resolved to (`lookup_cache`).
    class_names: lookup_cache::ClassNameCache,
    class_bytes: lookup_cache::ClassBytesCache,
    /// The descriptors Reflection built (`reflect_memo`).
    reflect_memo: reflect_memo::ReflectMemo,
    // The global symbol table (php's EG(symbol_table)), in insertion order:
    // one shared cell per global variable. {main}'s CVs, top-level included
    // files, `global $x` and `$GLOBALS[...]` all alias these cells.
    globals: indexmap::IndexMap<Vec<u8>, Rc<RefCell<Value>>, rustc_hash::FxBuildHasher>,
    // Auto-globals php creates on first use (auto_globals_jit): their initial
    // value, moved into `globals` when a script first references the name.
    jit_globals: HashMap<Vec<u8>, Value>,
    // Typed property slots that were `unset()` (object id -> storage keys):
    // php clears a slot's IS_PROP_UNINIT flag on unset, after which an absent
    // slot defers to the magic accessors; a never-initialized one does not.
    unset_typed_props: HashMap<u32, Vec<PhpStr>>,
    // Globals that became PHP references (`global $x`, `=&`, by-ref passing):
    // php's shutdown sweep only destroys plain (non-reference) object globals.
    ref_globals: rustc_hash::FxHashSet<Vec<u8>>,
    // `static $x`: persistent cells keyed by (function proto pointer, unit,
    // class, var name).
    statics: rustc_hash::FxHashMap<StaticKey, Rc<RefCell<Value>>>,
    // The statics of the running include and eval `{main}` frames, keyed by
    // stack index; each frame's are dropped when it returns.
    include_statics: rustc_hash::FxHashMap<StaticKey, Rc<RefCell<Value>>>,
    // Non-constant class const / static-prop / property-default initializers,
    // evaluated after all classes link (so cross-class/enum refs resolve).
    // Generator runtime state, keyed by the Generator object's id.
    generators: rustc_hash::FxHashMap<u32, GenRef>,
    // Set by `Yield` / `YieldFrom` to tell the generator driver why the
    // frame stopped.
    yield_out: Option<generators::YieldOut>,
    // Stack of generator ids currently being advanced (innermost last).
    gen_stack: Vec<u32>,
    // The running generator frames: (stack index, the generator, the leaf
    // generator it runs for), so traces show the `yield from` chain.
    gen_resumes: Vec<(usize, u32, u32)>,
    // A force-closed generator ended without a return value.
    gen_abort: bool,
    // `include`/`require`: a callback (injected by the SAPI) that parses+compiles
    // an included file's source into a Program, keeping the VM compiler-agnostic.
    includer: Option<Includer>,
    /// The scope a first-class callable was created in, while its wrapped
    /// callable is resolved (php resolves `$this->priv(...)` at creation).
    fcc_scope: std::cell::Cell<Option<(Option<ClassId>, Option<ClassId>)>>,
    /// The `$this` that goes with `fcc_scope` (a callable bound when it was
    /// checked, such as a shutdown function's).
    fcc_this: std::cell::RefCell<Option<ObjectHandle>>,
    /// RECV_INIT's runtime cache: a parameter default already evaluated, by
    /// (proto address, parameter, scope: a trait method's using class); the
    /// proto is kept alive with it.
    recv_init_cache: rustc_hash::FxHashMap<RecvInitKey, (Rc<FunctionProto>, Value)>,
    // Resolved real paths already included (for the `_once` variants), in
    // inclusion order (`get_included_files`).
    included_files: indexmap::IndexSet<Vec<u8>, rustc_hash::FxBuildHasher>,
    /// Classes `[0, internal_classes)` are the built-in (prelude) ones.
    internal_classes: usize,
    /// The linked-class cache's per-request side (`link_cache`).
    link_cache: link_cache::LinkCacheState,
    /// See [`errors::TraceNames`].
    trace_names: errors::TraceNames,
    /// Diagnostics raised so far (a link that raised one is not cached).
    diag_seq: u64,
    // Registered `spl_autoload_register` callables, in call order.
    autoloaders: Vec<autoload::Autoloader>,
    /// Lowercased class names whose autoload is in progress (php's
    /// `EG(in_autoload)`): a nested lookup of the same name does not re-enter
    /// the autoloaders.
    in_autoload: rustc_hash::FxHashSet<Vec<u8>>,
    /// Stack depth at each running autoload: php's zend_lookup_class clears
    /// the constant-expression file/line override for the loader.
    autoload_depths: Vec<usize>,
    /// Inheritance-check state while classes link (see `inherit`).
    inherit: inherit::LinkState,
    /// Named-argument binding for the frame about to be pushed: the skipped
    /// parameter mask and the extra named arguments collected by a variadic
    /// parameter. Set by a call instruction right before the push.
    pending_named: Option<(u64, Vec<(PhpStr, Value)>)>,
    /// Set while a statically resolved `call_user_func[_array]()` builtin runs:
    /// the caller's `strict_types`, consumed by its single callback dispatch.
    cuf_caller: Option<bool>,
    /// Set with `cuf_caller` when php binds the callback at compile time
    /// (`CallFlags::CT_BOUND`): its call is a direct one.
    cuf_direct: bool,
    /// Set with `cuf_caller` when the callback was checked already
    /// (`CallFlags::CHECKED`): its deprecations were raised.
    cuf_checked: bool,
    /// Set with `cuf_caller`: the callback's arguments, taken from the
    /// builtin's. Only the callee's frame holds them (ZEND_SEND_USER,
    /// ZEND_SEND_ARRAY).
    cuf_args: Option<(Vec<Value>, crate::calls::NamedArgs)>,
    /// The stack depth of the builtin call whose result is unused
    /// (`CallFlags::RESULT_UNUSED`), else `usize::MAX`.
    unused_call_depth: usize,
    /// Set by `$f(...)` right before its callable dispatch, which then
    /// resolves the value as a dynamic call (zend_init_dynamic_call_*).
    dyn_call: bool,
    /// The builtin about to run got a dynamic call's raw arguments: its
    /// by-value positions are dereferenced first.
    dyn_raw_args: bool,
    /// For running builtins whose zpp parsed arguments into other types: the
    /// start of the arguments, and those as they were passed (for traces).
    passed_args: Vec<(*const Value, Vec<(usize, Value)>)>,
    /// Set by a direct call by name (`f(...)`) right before its builtin
    /// runs; any other way to reach a builtin is php's ZEND_CALL_DYNAMIC.
    call_direct: bool,
    /// The running builtin was called dynamically (a callback, `$f()`):
    /// the scope functions refuse that (zend_forbid_dynamic_call).
    builtin_dynamic: bool,
    /// The running builtin's call is a ZEND_FRAMELESS_ICALL.
    builtin_frameless: bool,
    /// A callable check's deprecation threw, and the value is no callable
    /// either: php's reason, which is null when the check stopped at the
    /// exception (see `Vm::check_callable_ex`).
    callable_refused: Option<Option<rhp_builtins::NotCallable>>,
    /// The callable argument the running builtin's zpp resolved, by its
    /// address in the builtin's argument vector (alive and unmodified for
    /// the call), so calling it needs no second lookup. Cleared before
    /// each builtin's zpp and after it returns.
    zpp_fcc: Option<(*const Value, calls::Callee)>,
    // Stream wrappers by scheme (`file`, `phar`, …), installed at startup from
    // the module list; runtime-mutable later via `stream_wrapper_register`.
    wrappers: HashMap<Vec<u8>, Rc<dyn builtins::StreamWrapper>>,
    // Built-in wrappers `stream_wrapper_unregister` took out, kept for
    // `stream_wrapper_restore` (None: one served outside `wrappers`).
    wrappers_off: HashMap<Vec<u8>, Option<Rc<dyn builtins::StreamWrapper>>>,
    // User wrappers in `wrappers`, in registration order (php's hash order
    // for `stream_get_wrappers`).
    user_wrappers: Vec<(Vec<u8>, Rc<builtins::main::streams::userspace::UserWrapper>)>,
    // Filesystem path of the top-level script (for `Phar::mapPhar`).
    main_script_path: Option<Vec<u8>>,
    /// Whether auto_prepend_file and auto_append_file run around the main
    /// script (not for `-r` code, which php evaluates without
    /// php_execute_script).
    auto_prepend: bool,
    /// Open stream resources (fopen family), one record per resource id.
    streams: StreamTable,
    /// Clones whose `__clone` runs (object id -> the frame's stack index
    /// and the readonly slots it may still modify once).
    readonly_reinit: HashMap<u32, (usize, Vec<PhpStr>)>,
    /// Inside php's parent-hook trampoline (`parent::$p::get()` without a
    /// parent hook): property access uses the backing value.
    hook_bypass: bool,
    next_resource_id: u32,
    // php-cli's request body stream (php://temp, two resource ids) exists:
    // php creates it on the first php://input open.
    input_body: bool,
    /// The resource values made, by id, for `get_resources()` (php's
    /// EG(regular_list)): a resource is listed while a value holds it.
    resource_list: std::collections::BTreeMap<u32, Vec<std::rc::Weak<rhp_values::ResourceData>>>,
    // The most recently opened directory stream (`readdir()` with no handle).
    // The last opened directory handle (php's DIRG(default_dir), which holds
    // a reference so the handle stays open).
    last_dir: Option<Value>,
    // The lazily-allocated default stream context resource id.
    default_context: Option<u32>,
    // Stream-context resources (`stream_context_create`), id -> options array.
    stream_contexts: HashMap<u32, Value>,
    /// Those of them whose end may run a destructor: each counts in
    /// [`Vm::filtered_streams`].
    watched_contexts: rustc_hash::FxHashSet<u32>,
    // The `notification` callback of each stream context, by context id.
    stream_notifiers: HashMap<u32, Value>,
    // CLI arguments ($argv / $_SERVER['argv']); argv[0] is the script name.
    argv: Vec<Vec<u8>>,
    // `@` nesting depth (the error_reporting mask itself is in the ini
    // value, as php's EG(error_reporting)).
    silence: u32,
    // Active `@` regions: (frame depth, silence level to restore, the
    // error_reporting value before it).
    silence_stack: Vec<(usize, u32, i64)>,
    // Engine-internal quiet regions (preloading): nothing is displayed.
    quiet: u32,
    // Null-key deprecations a read-modify-write path already raised (its
    // write converts those keys quietly).
    rw_null_keys: u32,
    // An error handler destroyed the container of a read-modify-write
    // fetch (zend_undefined_index_write failed): the operation is dropped.
    rw_aborted: bool,
    // The value a cursor write stored in a typed property after coercion
    // (the assignment expression's value).
    typed_write_result: Option<Value>,
    // `StoreProp` wants `typed_write_result` from the write it runs.
    want_typed_result: bool,
    // The running cursor write is a `++`/`--`.
    incdec_write: bool,
    // The static property an open cursor is rooted at: its cell, the class
    // it was reached through and its name (valid while the root is that cell).
    cursor_static: Option<lvalue::StaticRoot>,
    // An undefined variable assigned below a `__get` property: php reads
    // it (and warns) after fetching the container.
    deferred_undef_src: Option<Reg>,
    // An undefined variable as the last key of an assignment's path: php
    // reads it after checking the container (see `assign_undef_key`).
    deferred_undef_key: Option<Reg>,
    // False-to-array deprecations already raised for the open cursor's
    // write (its walk then converts quietly).
    skip_false_dep: u32,
    // A compound assignment's operator left its operands for the
    // `AssignLval` to free once the store is done (`free_bin_operands`).
    compound_free: Option<(Reg, Reg)>,
    // The typed property the open cursor's leaf is, as the last
    // `cursor_through_check` found it.
    cursor_leaf: Option<(ClassId, ClassId, PhpStr, Rc<rhp_bytecode::TypeHint>)>,
    // The open cursor has a null key (set by `LvalKey`).
    cursor_null_key: bool,
    /// Steps (bit per index) of the open cursor whose key is a reference
    /// holding null.
    cursor_ref_null: u64,
    // The last raised diagnostic (`error_get_last`): type, message, file, line.
    last_error: Option<(i64, Vec<u8>, Vec<u8>, i64)>,
    /// EG(last_fatal_error_backtrace): `error_get_last()['trace']`.
    last_fatal_trace: Option<rhp_values::PhpArray>,
    /// `set_error_handler` stack (innermost last): (callback or null, mask).
    error_handlers: Vec<(Value, i64)>,
    /// A user error handler is running (php unsets the handler meanwhile).
    /// An exception a user error handler threw while a builtin (or the
    /// engine) raised a diagnostic: php's pending `EG(exception)`, thrown
    /// once the builtin returns.
    pending_throw: Option<Thrown>,
    /// `pending_throw` waits for the end of the instruction ([`Vm::go_on`]).
    hold_throw: bool,
    /// [`Vm::check_dynamic_prop`]'s last error was thrown by the handler of
    /// the deprecation.
    dyn_prop_threw: bool,
    /// The error handler threw on the missing property a compound
    /// assignment or `++` works on ([`Vm::cursor_read`]'s error): php made
    /// it null and computes all the same.
    rw_leaf_threw: bool,
    /// The include kind while an include opens its file (php's docref
    /// names the include then).
    include_docref: Option<&'static str>,
    /// The frame depth an include reads its stream at: php's docref names
    /// the include there.
    include_docref_depth: usize,
    /// Streams of includes a fatal error cut short: php closes them with
    /// the resource list at shutdown.
    held_streams: Vec<Value>,
    /// Options for the next stream open (`Host::stream_set_open_options`).
    open_options: i64,
    /// The end-of-request resource list close is running: filters see a
    /// null stream.
    closing_resources: bool,
    /// The exit status an exception, a fatal error or `exit` in PHP code
    /// run by that close left behind.
    closing_status: Option<i32>,
    /// `CG(unclean_shutdown)`: a fatal error bailed out. User filters no
    /// longer run.
    unclean_shutdown: bool,
    /// Open streams with a filter layer, plus user wrapper streams and
    /// others whose close may run PHP code (their
    /// release is checked at once: php frees a resource on its last
    /// reference, and their close runs PHP code).
    filtered_streams: u32,
    // Opaque native resources (e.g. `proc_open` process handles), by id.
    native_resources: HashMap<u32, Box<dyn std::any::Any>>,
    // The `STDIN` constant's reader: a buffered stream over a dup of fd 0
    // (created on first read).
    stdin_reader: Option<builtins::main::streams::plain_wrapper::FdStream>,
    // Live objects whose class has a `__destruct` (strong handles, creation
    // order). An entry whose only owner is this list has been released by the
    // program: its destructor runs at the next check (`dtor_check`), as php's
    // refcount release would. Whatever is left runs at request shutdown.
    destructibles: std::collections::VecDeque<ObjectHandle>,
    // Objects a fatal error's bailout marked destructed
    // (zend_objects_store_mark_destructed): kept, never destructed, until
    // shutdown ends.
    marked_destructed: Vec<ObjectHandle>,
    // Objects whose `free_obj_host` runs when the shutdown is over.
    free_at_end: Vec<ObjectHandle>,
    // `__PHP_Incomplete_Class`, once linked: its objects take
    // incomplete_class.c's property and method handlers.
    incomplete_class: Option<ClassId>,
    // `Throwable`, once the prelude is linked (new objects check it).
    throwable_class: Option<ClassId>,
    // Set when a reference to an object may have been dropped (a frame
    // returned, a variable holding an object was overwritten or unset).
    dtor_check: bool,
    /// What precise release checks found due (see `release`).
    releases: release::Pending,
    // Checks requested since the last full scan of `destructibles` (scans of a
    // long list are rationed to keep the cost amortized).
    dtor_pending_checks: usize,
    // Constructor frames in flight: (stack index, object pointer). A
    // constructor that throws leaves its object marked destructed (php's
    // `zend_object_store_ctor_failed`): its destructor never runs.
    ctor_frames: Vec<(usize, usize)>,
    // The {main} frame once the script finished (returned, exited or threw):
    // kept so shutdown functions and destructors still see the globals.
    finished_main: Option<Frame>,
    // The primary script's return value, for the SAPI's `script_done`.
    main_ret: Option<Value>,
    // The next include runs as the request's next primary script.
    primary_next: bool,
    // php-cli: the shell, -R, --rf, ... run instead of a script.
    cli_mode: Option<CliMode>,
    // The main script's compile error (with its file), raised after
    // auto_prepend_file ran: php compiles the main script after it.
    main_compile_error: Option<(Vec<u8>, include::IncludeError)>,
    /// The main script, when it did not open ([`Vm::defer_main_unopened`]).
    main_unopened: Option<String>,
    /// php-cli's `script_filename`: the script as the command line names it.
    script_filename: Vec<u8>,
    /// php-cli's -H: `$_SERVER` names no script.
    hide_script: bool,
    // The shutdown sequence's stack ({main} as an internal frame) is set up.
    in_shutdown_scope: bool,
    // Per-run extension state (`Host::module_state`), by module key.
    module_states: HashMap<&'static str, Box<dyn std::any::Any>>,
    /// The server API layer: sink, response headers, request input.
    sapi: request::SapiState,
    /// This request's view of the compiled-script cache, once used.
    opcache: Option<opcache::Request>,
    /// While running `opcache.preload`: the files compiled so far and where
    /// they were installed.
    preload_rec: Option<Vec<opcache::PreloadRec>>,
    /// What preloading declared, once installed in this request.
    preloaded: Option<Rc<opcache::Preload>>,
    /// This thread's cycle-collector state (frames release into it).
    gc: &'static rhp_values::gc::State,
    /// This thread's memory accounting (checked between instructions).
    mem: &'static rhp_values::mem::MemState,
    /// Whether [`rhp_values::take_dropped_streams`] would give any.
    dropped_streams: &'static std::cell::Cell<bool>,
    /// `stream_errors::pending`, read after every builtin.
    stream_errors: &'static std::cell::Cell<bool>,
    /// `EG(vm_interrupt)`, polled between instructions: the process-wide
    /// flag under the command-line SAPIs (pcntl signals, the interval
    /// timer), else this thread's (its max_execution_time timer).
    interrupt: &'static std::sync::atomic::AtomicBool,
    /// Whether [`Vm::interrupt`] is the process-wide flag.
    interrupt_is_process: bool,
    /// A memory_limit crossing waiting for an interrupt point.
    delayed_oom: Option<Box<memory::DelayedOom>>,
    /// EG(active_fiber): the running Fiber object.
    active_fiber: Option<ObjectHandle>,
    /// The cycle collector's destructor fiber and the state of a
    /// collection's destructor phase.
    gc_dtor: gc::DtorState,
    /// Last, so it drops after every value above: the request state kept
    /// outside the Vm is reset when the engine goes.
    _request_state: lifecycle::RequestStateReset,
}

/// A function-static slot: (proto address, unit, class it runs as,
/// variable name).
type StaticKey = (usize, UnitId, Option<ClassId>, Vec<u8>);

/// Index into [`Vm::units`].
type UnitId = u32;

/// An installed program (the main script, an included file, eval()'d
/// code): where its file-local closure and class-declaration indices start
/// in the VM's flat tables. Bytecode stays as compiled and is shared (with
/// opcache, across requests); a frame carries its unit, and the VM adds
/// these bases when it runs `MakeClosure`, `DeclareFunc` or `DeclareClass`.
#[derive(Clone, Copy, PartialEq)]
struct UnitBase {
    closures: u32,
    classes: u32,
}

/// A function proto and the unit it was installed with.
#[derive(Clone)]
struct UnitFn {
    proto: Rc<FunctionProto>,
    unit: UnitId,
}

/// One entry of [`Vm::decl_classes`]: a class declaration, its unit, and
/// whether it has been declared (hoisted or executed).
struct DeclSlot {
    proto: Rc<ClassProto>,
    unit: UnitId,
    done: bool,
}

/// One activation record.
struct Frame {
    proto: Rc<FunctionProto>,
    /// The unit `proto` belongs to.
    unit: UnitId,
    regs: Regs,
    /// The call sites of `proto`; null until the frame first runs
    /// ([`Vm::frame_sites`]).
    sites: *const std::cell::Cell<sites::Site>,
    /// Set for a frame that [`direct`] pushed: its registers are the
    /// arena's, and its return may go the direct way.
    target: Option<&'static direct::Target>,
    /// The next instruction, in `proto.code` ([`Frame::pc`]).
    ip: *const rhp_bytecode::Instr,
    /// Caller register that receives this frame's return value (unused for main).
    ret_dst: Reg,
    /// The class whose body this is (`self::`/`parent::`/`__CLASS__`); None outside methods.
    defining_class: Option<ClassId>,
    /// The late-static-binding class (`static::`); None outside methods.
    called_class: Option<ClassId>,
    /// A synchronous (re-entrant) call: when this frame returns, `do_return`
    /// hands the value back to the Rust caller instead of delivering to a reg.
    capture: bool,
    /// Number of positional arguments actually passed (for non-constant parameter
    /// default-init guards in the prologue).
    argc: u32,
    /// Runs in the global scope ({main}, or a file included from it): its
    /// CVs are the global symbol table's cells.
    global_scope: bool,
    /// The Closure object this frame runs (`Closure::getCurrent()`, the
    /// closure's own static variables).
    closure: Option<Rc<rhp_values::ClosureData>>,
    /// What a variadic parameter collected, as bound: php copies those
    /// arguments into the parameter's array and keeps them in the frame
    /// until it goes, so `func_get_args()` and traces show them and their
    /// objects live whatever the function does to the parameter. Of a
    /// `__call` the named arguments, which php keeps likewise.
    variadic_args: Option<rhp_values::PhpArray>,
    /// What few frames have.
    rare: RareBox,
    /// Called by a prelude function: php has no such call, so its `$this`
    /// is no possible root when the frame ends.
    internal_caller: bool,
    /// A frame [`direct`] pushed: what is special about it (bits).
    direct: u8,
    /// What php's VM stack holds for this frame, in bytes, and whether it
    /// took a page of its own (set by [`frame_stack::FrameStack::push`]).
    vm_size: u32,
    vm_page: bool,
}

/// The fields of a [`Frame`] that few calls use.
#[derive(Default)]
struct Rare {
    /// What each running `finally` block (keyed by its start pc) must do when
    /// it finishes: re-raise, return, or jump on (php's per-finally fast_call).
    pending: Vec<(u32, FinallyCont)>,
    /// Parameters below `argc` that a named-argument call skipped (bit i =
    /// parameter i): their defaults still apply, as if not passed.
    holes: u64,
    /// Arguments passed beyond the declared parameters (non-variadic callee):
    /// kept for `func_get_args()` and exception-trace `args`.
    extra_args: Vec<Value>,
    /// Arguments of a prelude function as they were passed, where zpp
    /// converts a copy (parameter, scalar): what a trace shows.
    as_passed: Vec<(usize, Value)>,
    /// `include`/`require`/`eval` frame: the construct name shown in
    /// traces, and the frame whose variable scope it runs in.
    include: Option<(&'static str, usize)>,
    /// Variables created by name (`$$n = v`) that have no compiled slot.
    dyn_vars: DynVars,
    /// HashTable iterators of the running foreach loops over an object or
    /// by reference. A loop left without its `FeFree` (an exception, a jump
    /// through a finally) gives its iterator up when a catch frees its
    /// temporaries or the frame goes.
    fe_live: Vec<FeLive>,
}

impl Rare {
    /// Whether a frame with these can go like one without.
    fn holds_nothing(&self) -> bool {
        self.pending.is_empty()
            && self.extra_args.is_empty()
            && self.dyn_vars.0.is_none()
            && self.fe_live.is_empty()
            && self.include.is_none()
    }
}

/// A frame's [`Rare`] fields, allocated (uncounted) with the first of them.
#[derive(Default)]
struct RareBox(Option<Box<Rare>>);

impl RareBox {
    #[inline(always)]
    fn get(&self) -> Option<&Rare> {
        self.0.as_deref()
    }

    #[inline(always)]
    fn get_mut(&mut self) -> Option<&mut Rare> {
        self.0.as_deref_mut()
    }

    /// The box without what is in it.
    #[inline]
    fn emptied(&mut self) -> RareBox {
        if let Some(r) = self.get_mut() {
            drop(std::mem::take(r));
        }
        RareBox(self.0.take())
    }

    /// Take `spare`'s box if there is none yet.
    #[inline]
    fn reuse(&mut self, spare: &mut RareBox) {
        if self.0.is_none() {
            self.0 = spare.0.take();
        }
    }

    fn make(&mut self) -> &mut Rare {
        self.0
            .get_or_insert_with(|| rhp_values::mem::uncounted(Box::default))
    }
}

impl Drop for RareBox {
    #[inline(always)]
    fn drop(&mut self) {
        #[cold]
        fn free(mut b: Box<Rare>) {
            drop(std::mem::take(&mut *b));
            rhp_values::mem::uncounted(|| drop(b));
        }
        if let Some(b) = self.0.take() {
            free(b);
        }
    }
}

type DynVarMap = indexmap::IndexMap<Vec<u8>, Rc<RefCell<Value>>, rustc_hash::FxBuildHasher>;

/// A frame's variables created by name, boxed on first use.
#[derive(Default)]
struct DynVars(Option<Box<DynVarMap>>);

impl DynVars {
    fn get(&self, name: &[u8]) -> Option<&Rc<RefCell<Value>>> {
        self.0.as_ref()?.get(name)
    }

    fn insert(&mut self, name: Vec<u8>, cell: Rc<RefCell<Value>>) {
        self.0.get_or_insert_default().insert(name, cell);
    }

    fn shift_remove(&mut self, name: &[u8]) -> Option<Rc<RefCell<Value>>> {
        self.0.as_mut()?.shift_remove(name)
    }

    /// The variable `name`, created undefined when missing.
    fn cell(&mut self, name: &[u8]) -> Rc<RefCell<Value>> {
        self.0
            .get_or_insert_default()
            .entry(name.to_vec())
            .or_insert_with(|| Rc::new(RefCell::new(Value::Undef)))
            .clone()
    }

    fn iter(&self) -> impl Iterator<Item = (&Vec<u8>, &Rc<RefCell<Value>>)> {
        self.0.iter().flat_map(|m| m.iter())
    }
}

/// A running foreach's iterator: `(pos_reg, arr, by_ref, id)`.
type FeLive = (Reg, Reg, bool, u32);

impl Drop for Frame {
    fn drop(&mut self) {
        if !self.regs.is_empty() || self.closure.is_some() {
            self.release(rhp_values::gc::state());
        }
        // Temporaries go with the register file.
        self.regs = Regs::from(Vec::new());
    }
}

impl Frame {
    /// The extra arguments and what a variadic parameter collected: they go
    /// after the variables, and before `$this` and the temporaries.
    #[inline(always)]
    fn release_arguments(&mut self) {
        if let Some(r) = self.rare.get_mut() {
            drop(std::mem::take(&mut r.extra_args));
        }
        drop(self.variadic_args.take());
    }

    /// Free the frame's variables, extra arguments, `$this` and Closure as
    /// php's leave helper does (what dropping it starts with; done again, it
    /// does nothing).
    #[inline(always)]
    fn release(&mut self, gc: &rhp_values::gc::State) {
        self.release_variables(gc, |_| {});
        self.release_arguments();
        self.release_this(gc, |_| {});
    }

    /// The first step of [`Frame::release`]. `note` sees each value before
    /// it is dropped.
    #[inline(always)]
    fn release_variables(&mut self, gc: &rhp_values::gc::State, mut note: impl FnMut(&Value)) {
        if let Some(r) = self.rare.get_mut() {
            for (pos, arr, by_ref, id) in std::mem::take(&mut r.fe_live) {
                dispatch::release_fe_iter(&mut self.regs, pos, arr, by_ref, id);
            }
        }
        // php frees a frame's variables, then its `$this`: the handles come
        // back in that order. Each variable may become a possible root of
        // a cycle as it goes (a prelude function is internal in php: it
        // has none). Scalars and temporaries go with the register file.
        let proto = &*self.proto;
        let this = proto.this_cv.map_or(usize::MAX, usize::from);
        if !proto.is_internal() {
            let n = (proto.num_cvs as usize).min(self.regs.len());
            for (i, slot) in self.regs[..n].iter_mut().enumerate() {
                if i == this {
                    continue;
                }
                if let Value::Object(_)
                | Value::Array(_)
                | Value::Ref(_)
                | Value::Closure(_)
                | Value::Resource(_) = slot
                {
                    let v = std::mem::replace(slot, Value::Undef);
                    rhp_values::gc::possible_root_in(gc, &v);
                    note(&v);
                    drop(v);
                }
            }
        }
        if this < self.regs.len() {
            // A prelude method's variables go before its `$this` too.
            for (i, slot) in self.regs.iter_mut().enumerate() {
                if i != this && !dispatch::is_scalar(slot) {
                    let v = std::mem::replace(slot, Value::Null);
                    note(&v);
                }
            }
        }
    }

    /// The last step of [`Frame::release`]: `$this`, then the Closure.
    #[inline(always)]
    fn release_this(&mut self, gc: &rhp_values::gc::State, mut note: impl FnMut(&Value)) {
        let this = self.proto.this_cv;
        let this = this.and_then(|cv| self.regs.get_mut(cv as usize));
        if let Some(this) = this.map(|s| std::mem::replace(s, Value::Null)) {
            if self.closure.is_none() && !self.internal_caller {
                rhp_values::gc::possible_root_in(gc, &this);
            }
            note(&this);
            drop(this);
        }
        // A closure call releases the Closure (not its bound `$this`).
        if let Some(c) = self.closure.take() {
            let c = Value::Closure(c);
            rhp_values::gc::possible_root_in(gc, &c);
            note(&c);
            drop(c);
        }
    }
}

impl Frame {
    /// See [`Rare::include`].
    #[inline]
    fn include_kind(&self) -> Option<&'static str> {
        self.rare.get()?.include.map(|i| i.0)
    }

    /// See [`Rare::include`].
    #[inline]
    fn include_caller(&self) -> Option<usize> {
        self.rare.get()?.include.map(|i| i.1)
    }

    /// See [`Rare::extra_args`].
    fn extra_args(&self) -> &[Value] {
        self.rare.get().map_or(&[], |r| &r.extra_args)
    }

    /// See [`Rare::as_passed`].
    fn as_passed(&self, i: usize) -> Option<&Value> {
        let kept = &self.rare.get()?.as_passed;
        kept.iter().find(|(k, _)| *k == i).map(|(_, v)| v)
    }

    /// See [`Rare::dyn_vars`].
    fn dyn_vars(&self) -> impl Iterator<Item = (&Vec<u8>, &Rc<RefCell<Value>>)> {
        self.rare.get().into_iter().flat_map(|r| r.dyn_vars.iter())
    }

    /// See [`Rare::fe_live`].
    fn fe_live(&self) -> &[FeLive] {
        self.rare.get().map_or(&[], |r| &r.fe_live)
    }

    /// Whether parameter `i` was passed: below `argc`, and not left out by a
    /// named-argument call.
    #[inline]
    fn passed(&self, i: usize) -> bool {
        i < self.argc as usize
            && self
                .rare
                .get()
                .is_none_or(|r| i >= 64 || r.holes & (1u64 << i) == 0)
    }

    /// Take what the finally block starting at `fin` does when it ends.
    fn take_pending(&mut self, fin: u32) -> Option<FinallyCont> {
        let pend = &mut self.rare.get_mut()?.pending;
        let i = pend.iter().position(|(k, _)| *k == fin)?;
        Some(pend.remove(i).1)
    }

    fn new(proto: Rc<FunctionProto>, unit: UnitId, ret_dst: Reg) -> Self {
        // Every register starts undefined (a zero tag, so this is a fill
        // of zeroes): a variable must be, and a temporary is written before
        // it is read (a copy reads `Undef` as null, a move turns it into
        // null, and `undef_cv` never warns for one).
        let n = proto.num_registers as usize;
        let regs = frame_stack::alloc_regs(n, rhp_values::mem::state());
        Self::with_regs(proto, unit, ret_dst, regs)
    }

    /// The index of the next instruction.
    #[inline(always)]
    fn pc(&self) -> usize {
        // SAFETY: `ip` always points into `proto`'s code, which stays as it
        // is while a frame runs it.
        unsafe { self.ip.offset_from_unsigned(self.proto.code.as_ptr()) }
    }

    /// Go on at instruction `pc`: a jump target, or the one after the
    /// instruction that runs. (Behind the last one a frame only stands, as
    /// that returns: `ProtoBuilder::finish`.)
    #[inline(always)]
    fn set_pc(&mut self, pc: usize) {
        debug_assert!(pc <= self.proto.code.len());
        // SAFETY: see above.
        self.ip = unsafe { self.proto.code.as_ptr().add(pc) };
    }

    /// The frame of a {main} that ran to its end stands behind the return
    /// there (the compiler puts another one after it).
    fn finished(&mut self) {
        self.set_pc(self.proto.code.len() - 1);
    }

    /// [`Frame::new`] with a register file of undefined registers.
    #[inline]
    fn with_regs(proto: Rc<FunctionProto>, unit: UnitId, ret_dst: Reg, regs: Vec<Value>) -> Self {
        Frame {
            ip: proto.code.as_ptr(),
            proto,
            unit,
            regs: Regs::from(regs),
            sites: std::ptr::null(),
            target: None,
            direct: 0,
            ret_dst,
            defining_class: None,
            called_class: None,
            capture: false,
            argc: 0,
            global_scope: false,
            closure: None,
            variadic_args: None,
            rare: RareBox::default(),
            internal_caller: false,
            vm_size: 0,
            vm_page: false,
        }
    }
}
