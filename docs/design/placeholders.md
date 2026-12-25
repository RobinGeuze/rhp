# Placeholders & partial implementations

**Status:** engineering backlog (as of 2026-12-25).
**Purpose:** the places where rhp fakes, stubs or approximates a piece of
PHP behaviour, with what it would take to finish each.
**Ground truth:** the reference `php` (see `crates/rhp-builtins/src/version.rs`).
Every entry below was checked by running a small script under rhp and php
8.6.1 and comparing the output. An entry goes when its script prints the
same under both.

This list began with the first engine, which faked much of the runtime to
get `composer.phar --version` through. What it listed then and is
implemented now was removed on 2026-12-25; the file's history has the notes.
Not repeated here: gaps with a document of their own (the `Gaps` of
[`sapi.md`](./sapi.md), *Not implemented* under its opcache section, *Not done* in
[`gc.md`](./gc.md)), and the extensions rhp does not
have, which the top-level README lists under its test table.

| # | What | Breaks | Effort | Priority |
|---|---|---|---|---|
| 1 | Writing executable phars | building or changing a `.phar`, `composer self-update` | high | low |
| 2 | ArrayObject / ArrayIterator over an object | later changes to the object, nested writes, integer keys | med | low |
| 3 | Typed class constants: no autoload in the check | a redeclaration that names a class not loaded yet | low | low |
| 4 | `unserialize()` references to typed properties | the type is not enforced through the reference | low | low |
| 5 | Resetting a lazy object during `foreach` over it | an Error php throws; the loop may not end | low | low |
| 6 | Cycles through generators made from closures | freed at the end, not by `gc_collect_cycles()` | med | low |
| 7 | open_basedir in SplFileInfo's stat methods | the exception's text, or a warning instead of it | low | low |
| 8 | A user stream wrapper's `$context` | visibility, readonly | low | low |
| 9 | Attributes: names and texts | a deprecation's text, `ReflectionAttribute::__toString()` | low | low |
| 10 | `memory_get_usage()` | the absolute number | n/a | low |

## 1. Phar: no writing of executable phars

- **Now:** `ext/phar/` reads native, tar and zip archives, gz and bzip2
  entries included, and checks every signature type. `PharData` writes tar
  and zip archives. With `phar.readonly=0`, creating a `.phar`, or
  `addFromString()`, `setStub()`, `delete()` and `setMetadata()` on one, throws
  "phar error: writing "x.phar" is not supported" (or "creating archive ...
  is not supported"). Opening a file of a native phar through `phar://` for
  writing fails. `unlink("phar://...")` fails, in a `PharData` archive too,
  and `Phar::mount()` is not there.
- **Full impl:** a writer for the native format (stub, manifest, data,
  signature) and the write half of the `phar://` wrapper.

## 2. ArrayObject / ArrayIterator over an object: a snapshot plus write-through

- **Now:** the prelude keeps the object's properties as an array, taken when
  the ArrayObject is made. Offset writes, unsets and `exchangeArray()` also
  write through to the object (`__spl_obj_store`), and `append()` throws as
  php's does.
- **Breaks:** properties the object gains or changes afterwards are not seen
  through the ArrayObject; after `$ao[5] = v`, iterating or copying `$ao`
  gives the key `5` where php gives `"5"`; `$ao['z'] = v` writes a protected
  property `z` of the object, which php leaves alone; `serialize($ao)` writes
  the array instead of the object; nested writes (`$ao['a']['b'] = v`)
  and `foreach ($ao as &$v)` do not reach the object; an ArrayIterator, and an
  ArrayObject over another object-backed one, do not write through at all.
- **Full impl:** let the storage be the object's property table itself
  (`spl_array_get_hash_table`). php 8.5 deprecated an object as the backing array.

## 3. Typed class constant compatibility: no autoload

- **Now:** linking checks a redeclared typed constant with a port of
  zend_perform_covariant_type_check in `vm/const_link.rs`. A check that
  needs a class nobody loaded yet is an error ("Type of I::X must be
  compatible with H::X of type ?Base") where php autoloads the class.
- **Full impl:** autoload the classes an unresolved check needs, as linking
  methods does.

## 4. Typed references made by `unserialize()`

`O:1:"U":2:{s:1:"i";i:5;s:1:"r";R:2;}`, with `public int $i`, makes `$r` a
reference to `$i`. php records the typed property as a source of the
reference, so `$u->r = 'str'` throws "Cannot assign string to reference held
by property U::$i of type int". rhp assigns it. References made with `&` are
checked (value-model.md §4).

## 5. Lazy objects

`resetAsLazyGhost()` on an object a running `foreach` iterates throws "Can not
reset an object during property iteration" in php; rhp resets it and goes on
with the reset object. A by-value loop starts at the first property again, so
one that resets on every pass never ends.

## 6. Cycles through generators

`$o->g = (function () use ($o) { yield 1; })()`: a generator made from a
closure that captures the object holding it, or is bound to it, is not
collected. `gc_collect_cycles()` returns 0 where php frees 3, and pending
`finally` blocks run at the end of the request, where php runs them in the
call. The same cycle through a generator function's or closure's parameter is
collected, but counted lower when the function is a closure or the generator's
current key or value is part of the cycle (1 where php returns 2 or 3).

## 7. open_basedir in SplFileInfo

Outside open_basedir, php's stat methods of `SplFileInfo` throw "open_basedir
restriction in effect". In rhp `getSize()`, `getPerms()`, `getMTime()` and the
other getters throw "stat failed for ..." (`getType()`: "Lstat failed"), and
`isFile()`, `isReadable()` and the other `is*()` warn as `is_file()` does. `openFile()`, `SplFileObject`,
`DirectoryIterator` and `CURLFile` uploads agree.

## 8. User stream wrappers: `$context`

The `context` property is written without php's visibility and readonly
checks: a wrapper that declares it `private`, `protected` or `readonly` gets
the resource where php throws "Cannot access private property W::$context" or "Cannot modify protected(set) readonly property W::$context
from global scope".

## 9. Attributes

- `#[\Deprecated]` on a `__call` / `__callStatic` reached directly
  (`$o->__call('x', [])`) names the method after the first argument, as the
  trampoline does; php names `__call` there.
- `ReflectionAttribute::__toString()` prints a constant php substitutes at
  compile time (`K::Y` of a class declared earlier in the file,
  `PHP_INT_SIZE`, `E_ALL | 1`) as the expression, not its value.
- `stdClass` and `__PHP_Incomplete_Class` do not list their
  `#[\AllowDynamicProperties]` in Reflection.

## 10. `memory_get_usage()`

rhp counts its own allocations the way php's allocator would (sapi.md,
*Memory*), so growth agrees roughly and limits work, but the number a script
starts with does not (55184 against php's 480376 as the first statement of a small script):
rhp counts from the start of the script. It stays approximate.
