
interface SeekableIterator extends Iterator { public function seek(int $offset): void; }
class ArrayIterator implements SeekableIterator, ArrayAccess, Serializable, Countable {
    const STD_PROP_LIST = 1;
    const ARRAY_AS_PROPS = 2;
    public function __construct($array = [], int $flags = 0) { if (func_num_args()) { __spl_array_set($this, $array, func_num_args() === 1 ? null : $flags, 'ArrayIterator::__construct'); } }
    public function offsetExists($k): bool { return __spl_array_exists($this, $k); }
    public function offsetGet($k): mixed { return __spl_array_get($this, $k); }
    public function offsetSet($k, $v): void { __spl_array_put($this, $k, $v); }
    public function offsetUnset($k): void { __spl_array_unset($this, $k); }
    public function append($v): void { __spl_array_append($this, $v); }
    public function getArrayCopy(): array { return __spl_array_copy($this); }
    public function count(): int { return __spl_array_count($this); }
    #[\Deprecated(since: '8.6')]
    public function getFlags(): int { return __spl_array_flags($this); }
    #[\Deprecated(since: '8.6')]
    public function setFlags(int $flags): void { __spl_array_flags($this, $flags); }
    #[\Deprecated(since: '8.6')]
    public function asort(int $flags = SORT_REGULAR): true { $a = __spl_array_sort($this, 'asort'); try { ('asort')($a, $flags); } finally { __spl_array_sort($this, $a); } return true; }
    #[\Deprecated(since: '8.6')]
    public function ksort(int $flags = SORT_REGULAR): true { $a = __spl_array_sort($this, 'ksort'); try { ('ksort')($a, $flags); } finally { __spl_array_sort($this, $a); } return true; }
    // spl_array_method: a call of its own (hence the string), on traces too.
    // The callback is parsed as "z": uasort() checks it.
    #[\Deprecated(since: '8.6')]
    public function uasort($callback): true { $a = __spl_array_sort($this, 'uasort'); try { ('uasort')($a, $callback); } finally { __spl_array_sort($this, $a); } return true; }
    #[\Deprecated(since: '8.6')]
    public function uksort($callback): true { $a = __spl_array_sort($this, 'uksort'); try { ('uksort')($a, $callback); } finally { __spl_array_sort($this, $a); } return true; }
    #[\Deprecated(since: '8.6')]
    public function natsort(): true { $a = __spl_array_sort($this, 'natsort'); try { ('natsort')($a); } finally { __spl_array_sort($this, $a); } return true; }
    #[\Deprecated(since: '8.6')]
    public function natcasesort(): true { $a = __spl_array_sort($this, 'natcasesort'); try { ('natcasesort')($a); } finally { __spl_array_sort($this, $a); } return true; }
    #[\Deprecated(since: '8.6')]
    public function serialize(): string {
        __serialize_init();
        try {
            [$f, $a] = __spl_array_state($this);
            $s = 'x:' . serialize($f);
            if ($a !== null) { $s .= serialize($a) . ';'; }
            $s .= 'm:' . serialize(get_mangled_object_vars($this));
        } finally { __serialize_destroy(); }
        return $s;
    }
    #[\Deprecated(since: '8.6')]
    public function unserialize(string $data): void {
        if ($data === '') { return; }
        __spl_array_lock($this);
        [$f, $a, $m] = __spl_array_unserialize($data, 'ArrayIterator::unserialize');
        // (php loads the members even if it refuses the storage)
        try { __spl_array_restore($this, $f, $a, 'ArrayIterator::unserialize'); } finally { __object_properties_load($this, $m); }
    }
    public function __serialize(): array {
        $c = __spl_array_iterator_class($this);
        return [...__spl_array_state($this), get_mangled_object_vars($this), $c === 'ArrayIterator' ? null : $c];
    }
    public function __unserialize(array $data): void {
        if (!isset($data[0]) || !array_key_exists(1, $data) || !isset($data[2]) || !is_int($data[0]) || !is_array($data[2])
                || (isset($data[3]) && !is_string($data[3]))) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        // (SPL_ARRAY_IS_SELF: no storage)
        if (!($data[0] & 0x01000000) && !is_array($data[1]) && !is_object($data[1])) {
            throw new InvalidArgumentException('Passed variable is not an array or object');
        }
        __spl_array_restore($this, $data[0], $data[1], 'ArrayIterator::__unserialize');
        // object_properties_load: members keyed by mangled names.
        __object_properties_load($this, $data[2]);
        if (isset($data[3])) {
            $c = $data[3];
            // zend_lookup_class: what the autoloader throws becomes the previous exception.
            $e = null;
            try { $known = class_exists($c) || interface_exists($c, false) || trait_exists($c, false); } catch (Throwable $e) { $known = false; }
            if (!$known) {
                throw new UnexpectedValueException("Cannot deserialize ArrayObject with iterator class '$c'; no such class exists", 0, $e);
            }
            if (!is_a($c, 'ArrayIterator', true)) {
                throw new UnexpectedValueException("Cannot deserialize ArrayObject with iterator class '$c'; this class is not derived from ArrayIterator");
            }
            __spl_array_iterator_class($this, $c);
        }
    }
    public function __debugInfo(): array { return __spl_array_debug_info($this); }
    public function rewind(): void { __spl_array_rewind($this); }
    public function current(): mixed { return __spl_array_current($this); }
    public function key(): string|int|null { return __spl_array_key($this); }
    public function next(): void { __spl_array_next($this); }
    public function valid(): bool { return __spl_array_valid($this); }
    public function seek(int $offset): void { __spl_array_seek($this, $offset); }
}
class ArrayObject implements IteratorAggregate, ArrayAccess, Serializable, Countable {
    const STD_PROP_LIST = 1;
    const ARRAY_AS_PROPS = 2;
    public function __construct($array = [], int $flags = 0, $iteratorClass = 'ArrayIterator') {
        $n = func_num_args();
        if (!$n) { return; }
        if ($n > 2) {
            if (!is_array($array) && !is_object($array)) { __spl_not_array('ArrayObject::__construct', $array); }
            __spl_array_iterator_class($this, __spl_class_arg('ArrayObject::__construct', 3, 'iteratorClass', 'ArrayIterator', false, $iteratorClass));
        }
        __spl_array_set($this, $array, $n === 1 ? null : $flags, 'ArrayObject::__construct');
    }
    public function offsetExists($k): bool { return __spl_array_exists($this, $k); }
    public function offsetGet($k): mixed { return __spl_array_get($this, $k); }
    public function offsetSet($k, $v): void { __spl_array_put($this, $k, $v); }
    public function offsetUnset($k): void { __spl_array_unset($this, $k); }
    public function append($v): void { __spl_array_append($this, $v); }
    public function getArrayCopy(): array { return __spl_array_copy($this); }
    public function count(): int { return __spl_array_count($this); }
    public function getFlags(): int { return __spl_array_flags($this); }
    public function setFlags(int $flags): void { __spl_array_flags($this, $flags); }
    public function asort(int $flags = SORT_REGULAR): true { $a = __spl_array_sort($this, 'asort'); try { ('asort')($a, $flags); } finally { __spl_array_sort($this, $a); } return true; }
    public function ksort(int $flags = SORT_REGULAR): true { $a = __spl_array_sort($this, 'ksort'); try { ('ksort')($a, $flags); } finally { __spl_array_sort($this, $a); } return true; }
    // spl_array_method parses the callback as "z": uasort() checks it.
    public function uasort($callback): true { $a = __spl_array_sort($this, 'uasort'); try { ('uasort')($a, $callback); } finally { __spl_array_sort($this, $a); } return true; }
    public function uksort($callback): true { $a = __spl_array_sort($this, 'uksort'); try { ('uksort')($a, $callback); } finally { __spl_array_sort($this, $a); } return true; }
    public function natsort(): true { $a = __spl_array_sort($this, 'natsort'); try { ('natsort')($a); } finally { __spl_array_sort($this, $a); } return true; }
    public function natcasesort(): true { $a = __spl_array_sort($this, 'natcasesort'); try { ('natcasesort')($a); } finally { __spl_array_sort($this, $a); } return true; }
    public function serialize(): string {
        __serialize_init();
        try {
            [$f, $a] = __spl_array_state($this);
            $s = 'x:' . serialize($f);
            if ($a !== null) { $s .= serialize($a) . ';'; }
            $s .= 'm:' . serialize(get_mangled_object_vars($this));
        } finally { __serialize_destroy(); }
        return $s;
    }
    public function unserialize(string $data): void {
        if ($data === '') { return; }
        __spl_array_lock($this);
        [$f, $a, $m] = __spl_array_unserialize($data, 'ArrayObject::unserialize');
        // (php loads the members even if it refuses the storage)
        try { __spl_array_restore($this, $f, $a, 'ArrayObject::unserialize'); } finally { __object_properties_load($this, $m); }
    }
    public function __serialize(): array {
        $c = __spl_array_iterator_class($this);
        return [...__spl_array_state($this), get_mangled_object_vars($this), $c === 'ArrayIterator' ? null : $c];
    }
    public function __unserialize(array $data): void {
        if (!isset($data[0]) || !array_key_exists(1, $data) || !isset($data[2]) || !is_int($data[0]) || !is_array($data[2])
                || (isset($data[3]) && !is_string($data[3]))) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        // (SPL_ARRAY_IS_SELF: no storage)
        if (!($data[0] & 0x01000000) && !is_array($data[1]) && !is_object($data[1])) {
            throw new InvalidArgumentException('Passed variable is not an array or object');
        }
        __spl_array_restore($this, $data[0], $data[1], 'ArrayObject::__unserialize');
        // object_properties_load: members keyed by mangled names.
        __object_properties_load($this, $data[2]);
        if (isset($data[3])) {
            $c = $data[3];
            // zend_lookup_class: what the autoloader throws becomes the previous exception.
            $e = null;
            try { $known = class_exists($c) || interface_exists($c, false) || trait_exists($c, false); } catch (Throwable $e) { $known = false; }
            if (!$known) {
                throw new UnexpectedValueException("Cannot deserialize ArrayObject with iterator class '$c'; no such class exists", 0, $e);
            }
            if (!is_a($c, 'ArrayIterator', true)) {
                throw new UnexpectedValueException("Cannot deserialize ArrayObject with iterator class '$c'; this class is not derived from ArrayIterator");
            }
            __spl_array_iterator_class($this, $c);
        }
    }
    public function __debugInfo(): array { return __spl_array_debug_info($this); }
    public function getIterator(): Iterator { return __spl_array_iterator($this); }
    public function exchangeArray($array): array {
        if (!is_array($array) && !is_object($array)) { __spl_not_array('ArrayObject::exchangeArray', $array); }
        __spl_array_lock($this);
        $old = __spl_array_copy($this);
        __spl_array_set($this, $array, null, 'ArrayObject::exchangeArray');
        return $old;
    }
    public function setIteratorClass($iteratorClass): void { __spl_array_iterator_class($this, __spl_class_arg('ArrayObject::setIteratorClass', 1, 'iteratorClass', 'ArrayIterator', false, $iteratorClass)); }
    public function getIteratorClass(): string { return __spl_array_iterator_class($this); }
}


// ext/spl/spl_dllist.c. The list is nodes keyed by id: `__v` the values,
// `__nx` / `__pv` the links (a missing link is NULL). A node the traverse
// pointer still holds after it left the list has no value and no links, as
// php's element kept alive by its refcount.
class SplDoublyLinkedList implements Iterator, Countable, ArrayAccess, Serializable {
    const IT_MODE_LIFO = 2; const IT_MODE_FIFO = 0; const IT_MODE_DELETE = 1; const IT_MODE_KEEP = 0;
    private $__v = []; private $__nx = []; private $__pv = [];
    private $__h = null; private $__t = null; private $__n = 0; private $__id = 0;
    private $__tp = null; private $__pos = 0;
    // null until first used: spl_dllist_object_new_ex's SplStack/SplQueue bits.
    private $__fl = null;
    private function __flags(): int {
        return $this->__fl ??= ($this instanceof SplStack ? 6 : ($this instanceof SplQueue ? 4 : 0));
    }
    protected function __push($v): void {
        $id = ++$this->__id;
        $this->__v[$id] = $v;
        if ($this->__t !== null) { $this->__pv[$id] = $this->__t; $this->__nx[$this->__t] = $id; } else { $this->__h = $id; }
        $this->__t = $id; $this->__n++;
    }
    private function __drop($id): void { unset($this->__v[$id], $this->__nx[$id], $this->__pv[$id]); }
    private function __pop() {
        $t = $this->__t;
        $p = $this->__pv[$t] ?? null;
        if ($p !== null) { unset($this->__nx[$p]); } else { $this->__h = null; }
        $this->__t = $p; $this->__n--;
        $v = $this->__v[$t]; $this->__drop($t);
        return $v;
    }
    protected function __shift() {
        if ($this->__n === 0) { throw new RuntimeException("Can't shift from an empty datastructure"); }
        $h = $this->__h;
        $nx = $this->__nx[$h] ?? null;
        if ($nx !== null) { unset($this->__pv[$nx]); } else { $this->__t = null; }
        $this->__h = $nx; $this->__n--;
        $v = $this->__v[$h]; $this->__drop($h);
        return $v;
    }
    // spl_ptr_llist_offset
    private function __offset(int $i) {
        $back = ($this->__flags() & 2) !== 0;
        $c = $back ? $this->__t : $this->__h;
        for ($p = 0; $c !== null && $p < $i; $p++) { $c = $back ? ($this->__pv[$c] ?? null) : ($this->__nx[$c] ?? null); }
        return $c;
    }
    private static function __index($fn, $i): int { return __zpp_arg("SplDoublyLinkedList::$fn", 1, 'index', 'int', $i); }
    private static function __range($fn): never { throw new OutOfRangeException("SplDoublyLinkedList::$fn(): Argument #1 (\$index) is out of range"); }
    public function add(int $index, mixed $value): void {
        if ($index < 0 || $index > $this->__n) { self::__range('add'); }
        if ($index === $this->__n) { $this->__push($value); return; }
        $e = $this->__offset($index);
        $id = ++$this->__id;
        $this->__v[$id] = $value;
        $p = $this->__pv[$e] ?? null;
        $this->__nx[$id] = $e;
        if ($p === null) { $this->__h = $id; } else { $this->__pv[$id] = $p; $this->__nx[$p] = $id; }
        $this->__pv[$e] = $id;
        $this->__n++;
    }
    public function pop(): mixed { if ($this->__n === 0) { throw new RuntimeException("Can't pop from an empty datastructure"); } return $this->__pop(); }
    public function shift(): mixed { return $this->__shift(); }
    public function push(mixed $value): void { $this->__push($value); }
    public function unshift(mixed $value): void {
        $id = ++$this->__id;
        $this->__v[$id] = $value;
        if ($this->__h !== null) { $this->__nx[$id] = $this->__h; $this->__pv[$this->__h] = $id; } else { $this->__t = $id; }
        $this->__h = $id; $this->__n++;
    }
    public function top(): mixed { if ($this->__t === null) { throw new RuntimeException("Can't peek at an empty datastructure"); } return $this->__v[$this->__t]; }
    public function bottom(): mixed { if ($this->__h === null) { throw new RuntimeException("Can't peek at an empty datastructure"); } return $this->__v[$this->__h]; }
    private function __list(): array { $a = []; for ($c = $this->__h; $c !== null; $c = $this->__nx[$c] ?? null) { $a[] = $this->__v[$c]; } return $a; }
    public function __debugInfo(): array {
        return __spl_user_props($this) + ["\0SplDoublyLinkedList\0flags" => $this->__flags(), "\0SplDoublyLinkedList\0dllist" => $this->__list()];
    }
    public function count(): int { return $this->__n; }
    public function isEmpty(): bool { return $this->__n === 0; }
    public function setIteratorMode(int $mode): int {
        $f = $this->__flags();
        if (($f & 4) && ($f & 2) !== ($mode & 2)) { throw new RuntimeException("Iterators' LIFO/FIFO modes for SplStack/SplQueue objects are frozen"); }
        return $this->__fl = ($mode & 3) | ($f & 4);
    }
    public function getIteratorMode(): int { return $this->__flags(); }
    public function offsetExists($index): bool { $index = self::__index('offsetExists', $index); return $index >= 0 && $index < $this->__n; }
    public function offsetGet($index): mixed {
        $index = self::__index('offsetGet', $index);
        if ($index < 0 || $index >= $this->__n) { self::__range('offsetGet'); }
        return $this->__v[$this->__offset($index)];
    }
    public function offsetSet($index, mixed $value): void {
        if ($index === null) { $this->__push($value); return; }
        $index = __zpp_arg('SplDoublyLinkedList::offsetSet', 1, 'index', '?int', $index);
        if ($index < 0 || $index >= $this->__n) { self::__range('offsetSet'); }
        $e = $this->__offset($index);
        // The old value is released after the new one is in place.
        $old = $this->__v[$e]; $this->__v[$e] = $value; unset($old);
    }
    public function offsetUnset($index): void {
        $index = self::__index('offsetUnset', $index);
        if ($index < 0 || $index >= $this->__n) { self::__range('offsetUnset'); }
        $e = $this->__offset($index);
        $p = $this->__pv[$e] ?? null; $x = $this->__nx[$e] ?? null;
        if ($p !== null) { if ($x !== null) { $this->__nx[$p] = $x; } else { unset($this->__nx[$p]); } }
        if ($x !== null) { if ($p !== null) { $this->__pv[$x] = $p; } else { unset($this->__pv[$x]); } }
        if ($e === $this->__h) { $this->__h = $x; }
        if ($e === $this->__t) { $this->__t = $p; }
        $this->__n--;
        if ($this->__tp === $e) { $this->__tp = null; }
        // The value is released while the element is unlinked (a destructor
        // may use the list).
        $old = $this->__v[$e]; $this->__drop($e); unset($old);
    }
    public function rewind(): void {
        if ($this->__flags() & 2) { $this->__pos = $this->__n - 1; $this->__tp = $this->__t; }
        else { $this->__pos = 0; $this->__tp = $this->__h; }
    }
    public function current(): mixed { return $this->__tp === null ? null : ($this->__v[$this->__tp] ?? null); }
    public function key(): int { return $this->__pos; }
    // spl_dllist_it_helper_move_forward
    private function __forward(int $f): void {
        $old = $this->__tp;
        if ($old === null) { return; }
        if ($f & 2) {
            $this->__tp = $this->__pv[$old] ?? null; $this->__pos--;
            if (($f & 1) && $this->__n > 0) { $this->__pop(); }
        } else {
            $this->__tp = $this->__nx[$old] ?? null;
            if ($f & 1) { if ($this->__n > 0) { $this->__shift(); } } else { $this->__pos++; }
        }
    }
    public function prev(): void { $this->__forward($this->__flags() ^ 2); }
    public function next(): void { $this->__forward($this->__flags()); }
    public function valid(): bool { return $this->__tp !== null; }
    public function unserialize(string $data): void {
        if ($data === '') { return; }
        while ($this->__n > 0) { $this->__pop(); }
        $n = strlen($data);
        __unserialize_init();
        try {
            [$ok, $flags, $p] = __unserialize_value($data, 0, 'SplDoublyLinkedList::unserialize');
            if ($ok && is_int($flags)) {
                $this->__fl = $flags;
                while (($data[$p] ?? '') === ':') {
                    $p++;
                    [$ok, $v, $p] = __unserialize_value($data, $p, 'SplDoublyLinkedList::unserialize');
                    if (!$ok) { break; }
                    $this->__push($v);
                }
                if ($ok && $p >= $n) { return; }
            }
        } finally { __unserialize_destroy(); }
        throw new UnexpectedValueException("Error at offset $p of $n bytes");
    }
    public function serialize(): string {
        __serialize_init();
        try {
            $s = serialize($this->__flags());
            // The next element is held while a value's __serialize() runs: one
            // that left the list meanwhile ends the loop.
            for ($c = $this->__h; $c !== null && array_key_exists($c, $this->__v); $c = $next) {
                $next = $this->__nx[$c] ?? null;
                $s .= ':' . serialize($this->__v[$c]);
            }
        } finally { __serialize_destroy(); }
        return $s;
    }
    public function __serialize(): array { return [$this->__flags(), $this->__list(), get_mangled_object_vars($this)]; }
    public function __unserialize(array $data): void {
        if (!isset($data[0], $data[1], $data[2]) || !is_int($data[0]) || !is_array($data[1]) || !is_array($data[2])) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        $this->__fl = $data[0];
        foreach ($data[1] as $v) { $this->__push($v); }
        __object_properties_load($this, $data[2]);
    }
}

class SplQueue extends SplDoublyLinkedList {
    public function enqueue(mixed $value): void { $this->__push($value); }
    public function dequeue(): mixed { return $this->__shift(); }
}

class SplStack extends SplDoublyLinkedList {}

// php_spl.c: the default autoloader. The extension list lives in a
// static (php's spl_autoload_extensions global, per request).
function spl_autoload_extensions(?string $file_extensions = null): string {
    static $exts = null;
    if ($file_extensions !== null) { $exts = $file_extensions; }
    return $exts ?? '.inc,.php';
}
function spl_autoload(string $class, ?string $file_extensions = null): void {
    $exts = $file_extensions ?? spl_autoload_extensions();
    $lc = strtolower(($class[0] ?? '') === '\\' ? substr($class, 1) : $class);
    while ($exts !== '') {
        $c = strpos($exts, ',');
        $ext = $c === false ? $exts : substr($exts, 0, $c);
        $exts = $c === false ? '' : substr($exts, $c + 1);
        // php_stream_open_for_zend_ex(USE_PATH): silent when missing; a
        // file already included is not run again.
        $file = stream_resolve_include_path(str_replace('\\', '/', $lc . $ext));
        if ($file !== false && !in_array($file, get_included_files(), true)) {
            include $file;
            if (class_exists($lc, false) || interface_exists($lc, false) || trait_exists($lc, false)) { return; }
        }
    }
}

function iterator_to_array(Traversable|array $iterator, bool $preserve_keys = true) {
    if (is_array($iterator)) { return $preserve_keys ? $iterator : array_values($iterator); }
    // foreach takes an aggregate's iterator as spl_iterator_apply does
    // (an internal class's get_iterator, else getIterator()).
    $arr = [];
    foreach ($iterator as $k => $v) {
        if ($preserve_keys) { $arr[$k] = $v; } else { $arr[] = $v; }
    }
    return $arr;
}

function iterator_count(Traversable|array $iterator) {
    if (is_array($iterator)) { return count($iterator); }
    $count = 0;
    // (the parameter stays as it was: a trace shows it)
    $it = IteratorIterator::__newIterator($iterator, true);
    // (a list's foreach has a position of its own, a directory's runs
    // without the constructor)
    if (!($it instanceof Iterator) || $it instanceof SplDoublyLinkedList || $it instanceof DirectoryIterator) {
        foreach ($it as $_) { unset($_); $count++; }
        return $count;
    }
    IteratorIterator::__opened($it);
    $free = $it instanceof RecursiveIteratorIterator ? __spl_iterator_dtor($it) : null;
    for ($it->rewind(); $it->valid(); $it->next()) { $count++; }
    return $count;
}

function iterator_apply(Traversable $iterator, callable $callback, ?array $args = null) {
    $call = __spl_fcc($callback);
    $count = 0;
    $it = IteratorIterator::__newIterator($iterator, true);
    if (!($it instanceof Iterator) || $it instanceof SplDoublyLinkedList || $it instanceof DirectoryIterator) {
        foreach ($it as $_) { unset($_); $count++; if (!call_user_func_array($call, $args ?? [])) { break; } }
        return $count;
    }
    IteratorIterator::__opened($it);
    $free = $it instanceof RecursiveIteratorIterator ? __spl_iterator_dtor($it) : null;
    for ($it->rewind(); $it->valid(); $it->next()) {
        // spl_iterator_func_apply: the call that stops it counts too.
        $count++;
        if (!call_user_func_array($call, $args ?? [])) { break; }
    }
    return $count;
}

// Its elements, handlers and method bodies are native: ext/spl/fixedarray.rs.
// An `if` on a helper's result (never a bool) is where an out-of-memory error
// the helper ran into is raised, with the method still on the trace.
class SplFixedArray implements IteratorAggregate, ArrayAccess, Countable, JsonSerializable {
    private $__size = 0;
    public function __construct(int $size = 0) { if (__spl_fixedarray_construct($this, $size)) { return; } }
    public function count(): int { return $this->__size; }
    public function getSize(): int { return $this->__size; }
    public function setSize(int $size): bool { if (__spl_fixedarray_set_size($this, $size)) { return true; } return true; }
    public function toArray(): array { return __spl_fixedarray_to_array($this); }
    public function jsonSerialize(): array { return __spl_fixedarray_to_array($this); }
    public static function fromArray(array $array, bool $preserveKeys = true): SplFixedArray { if ($a = __spl_fixedarray_from_array($array, $preserveKeys)) { return $a; } return $a; }
    public function offsetExists($index): bool { return __spl_fixedarray_exists($this, $index); }
    public function offsetGet($index): mixed { return __spl_fixedarray_get($this, $index); }
    public function offsetSet($index, mixed $value): void { __spl_fixedarray_set($this, $index, $value); }
    public function offsetUnset($index): void { __spl_fixedarray_unset($this, $index); }
    public function getIterator(): Iterator { return __spl_fixedarray_iterator($this); }
    #[\Deprecated(since: '8.4', message: 'this method is obsolete, as serialization hooks are provided by __unserialize() and __serialize()')]
    public function __wakeup(): void {
        if (__spl_fixedarray_wakeup($this, __spl_user_props($this))) {
            foreach (array_keys(get_object_vars($this)) as $k) { unset($this->$k); }
        }
    }
    public function __serialize(): array { return __spl_fixedarray_serialize($this); }
    public function __unserialize(array $data): void { __object_properties_load($this, __spl_fixedarray_unserialize($this, $data)); }
}
