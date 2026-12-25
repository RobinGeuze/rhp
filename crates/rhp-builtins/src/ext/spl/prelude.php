
interface SeekableIterator extends Iterator { public function seek(int $offset): void; }
class ArrayIterator implements SeekableIterator, ArrayAccess, Serializable, Countable {
    const STD_PROP_LIST = 1;
    const ARRAY_AS_PROPS = 2;
    private $__s = []; private $__f = 0; private $__k = []; private $__p = 0;
    // nApplyCount: the sorts running on this storage.
    private $__n = 0;
    // The backing object (foreach by reference reaches its property slots).
    private $__o = null;
    // The ArrayObject / ArrayIterator whose storage this one shares.
    private $__w = null;
    public function __construct($array = [], int $flags = 0) { if (!func_num_args()) { return; } if (!is_array($array) && !is_object($array)) { __spl_not_array('ArrayIterator::__construct', $array); } if ($this->__n) { self::__sorting(); } $this->__o = is_object($array) && !($array instanceof ArrayObject || $array instanceof ArrayIterator) ? $array : null; if (is_object($array)) { __spl_deprecated('ArrayIterator::__construct(): Using an object as a backing array for ' . ($this instanceof ArrayIterator ? 'ArrayIterator' : 'ArrayObject') . ' is deprecated, as it allows violating class constraints and invariants'); } self::__store($this, $array); $this->__f = $flags; $this->__k = array_keys($this->__s); }
    // The storage of an ArrayObject / ArrayIterator over $array: another
    // one's storage (shared, shown as that object), else the array or the
    // object's properties.
    private static function __store($me, $array): void {
        // (storage another one shares stays shared: it sees the new array)
        if ($me->__w !== null) { __spl_array_bind($me, null); $me->__w = null; }
        if (($array instanceof ArrayObject || $array instanceof ArrayIterator) && $array !== $me) { __spl_array_bind($me, $array); $me->__w = $array; }
        else { $me->__s = is_object($array) ? get_object_vars($array) : $array; }
    }
    public function current(): mixed { $k = $this->__k[$this->__p] ?? null; return $k === null ? null : ($this->__s[$k] ?? null); }
    public function key(): mixed { return $this->__k[$this->__p] ?? null; }
    public function next(): void { $this->__p++; }
    public function rewind(): void { $this->__k = array_keys($this->__s); $this->__p = 0; }
    public function valid(): bool { return $this->__p < count($this->__k); }
    public function seek(int $offset): void {
        if ($offset < 0 || $offset >= count($this->__s)) { throw new OutOfBoundsException("Seek position $offset is out of range"); }
        $this->__k = array_keys($this->__s); $this->__p = $offset;
    }
    public function count(): int { return count($this->__s); }
    private static function __sorting(): never { throw new Error('Modification of ArrayObject during sorting is prohibited'); }
    // spl_array_has_dimension_ex(check_empty=2): the key exists, even
    // with a null value.
    public function offsetExists($k): bool { return isset($this->__s[$k]) || ($k === null || is_scalar($k)) && array_key_exists($k === null ? '' : (is_float($k) || is_bool($k) ? (int) $k : $k), $this->__s); }
    public function offsetGet($k): mixed { return $this->__s[$k]; }
    public function offsetSet($k, $v): void {
        if ($this->__n) { self::__sorting(); }
        if ($k === null) { $this->__s[] = $v; $this->__k[] = array_key_last($this->__s); }
        else { $new = !array_key_exists($k, $this->__s); $this->__s[$k] = $v; if ($new) { $this->__k[] = array_key_last($this->__s); } }
    }
    public function offsetUnset($k): void {
        if ($this->__n) { self::__sorting(); }
        if (!array_key_exists($k, $this->__s)) { return; }
        unset($this->__s[$k]);
        $i = array_search($k, $this->__k, true);
        if ($i !== false) { array_splice($this->__k, $i, 1); if ($i < $this->__p) { $this->__p--; } }
    }
    public function getArrayCopy(): array { return $this->__s; }
    public function append($v): void { $this->offsetSet(null, $v); }
    // spl_array_object's ar_flags, for the iterators that read them.
    protected function __arFlags(): int { return $this->__f; }
    #[\Deprecated(since: '8.6')]
    public function getFlags(): int { return $this->__f; }
    #[\Deprecated(since: '8.6')]
    public function setFlags(int $flags): void { $this->__f = $flags; }
    #[\Deprecated(since: '8.6')]
    public function asort(int $flags = SORT_REGULAR): true { $this->__n++; try { asort($this->__s, $flags); } finally { $this->__n--; } return true; }
    #[\Deprecated(since: '8.6')]
    public function ksort(int $flags = SORT_REGULAR): true { $this->__n++; try { ksort($this->__s, $flags); } finally { $this->__n--; } return true; }
    // spl_array_method parses the callback as "z": uasort() checks it.
    #[\Deprecated(since: '8.6')]
    public function uasort($callback): true { $this->__n++; try { uasort($this->__s, $callback); } finally { $this->__n--; } return true; }
    #[\Deprecated(since: '8.6')]
    public function uksort($callback): true { $this->__n++; try { uksort($this->__s, $callback); } finally { $this->__n--; } return true; }
    #[\Deprecated(since: '8.6')]
    public function natsort(): true { $this->__n++; try { natsort($this->__s); } finally { $this->__n--; } return true; }
    #[\Deprecated(since: '8.6')]
    public function natcasesort(): true { $this->__n++; try { natcasesort($this->__s); } finally { $this->__n--; } return true; }
    public function __serialize(): array { return [$this->__f & 0xffff, $this->__w ?? $this->__s, get_mangled_object_vars($this), null]; }
    public function __unserialize(array $data): void {
        self::__checkData($data);
        $this->__f = $data[0];
        if ($this->__n) { self::__sorting(); }
        if (is_object($data[1])) { __spl_deprecated('ArrayIterator::__unserialize(): Using an object as a backing array for ' . ($this instanceof ArrayIterator ? 'ArrayIterator' : 'ArrayObject') . ' is deprecated, as it allows violating class constraints and invariants'); }
        self::__store($this, $data[1]);
        $this->__loadMembers($data[2]);
    }
    // ArrayObject::__unserialize's checks.
    private static function __checkData(array $data): void {
        if (!isset($data[0]) || !array_key_exists(1, $data) || !isset($data[2]) || !is_int($data[0]) || !is_array($data[2])
                || (isset($data[3]) && !is_string($data[3]))) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        if (!is_array($data[1]) && !is_object($data[1])) {
            throw new InvalidArgumentException('Passed variable is not an array or object');
        }
    }
    // object_properties_load: members keyed by mangled names.
    private function __loadMembers(array $m): void { __object_properties_load($this, $m); }
    #[\Deprecated(since: '8.6')]
    public function serialize(): string {
        __serialize_init();
        try {
            $s = 'x:' . serialize($this->__f & 0x0100ffff);
            if ($this->__o !== $this) { $s .= serialize($this->__o ?? $this->__w ?? $this->__s) . ';'; }
            $s .= 'm:' . serialize(get_mangled_object_vars($this));
        } finally { __serialize_destroy(); }
        return $s;
    }
    public function __debugInfo(): array { return __spl_array_debug_info($this); }
    #[\Deprecated(since: '8.6')]
    public function unserialize(string $data): void {
        if ($this->__n) { self::__sorting(); }
        [$f, $s, $m] = __spl_array_unserialize($data, 'ArrayIterator::unserialize');
        if ($f === null) { return; }
        if (is_object($s)) { __spl_deprecated('ArrayIterator::unserialize(): Using an object as a backing array for ' . ($this instanceof ArrayIterator ? 'ArrayIterator' : 'ArrayObject') . ' is deprecated, as it allows violating class constraints and invariants'); $s = get_object_vars($s); }
        $this->__f = $f; if ($s !== null) { $this->__s = $s; $this->__k = array_keys($s); }
        $this->__loadMembers($m);
    }
}
class ArrayObject implements IteratorAggregate, ArrayAccess, Serializable, Countable {
    const STD_PROP_LIST = 1;
    const ARRAY_AS_PROPS = 2;
    private $__s = []; private $__f = 0; private $__i = 'ArrayIterator';
    // nApplyCount: the sorts running on this storage.
    private $__n = 0;
    // The backing object, whose property table offset writes also update
    // (not another ArrayObject / ArrayIterator: php uses its storage).
    private $__o = null;
    // The ArrayObject / ArrayIterator whose storage this one shares.
    private $__w = null;
    private static function __store($me, $array): void {
        // (storage another one shares stays shared: it sees the new array)
        if ($me->__w !== null) { __spl_array_bind($me, null); $me->__w = null; }
        if (($array instanceof ArrayObject || $array instanceof ArrayIterator) && $array !== $me) { __spl_array_bind($me, $array); $me->__w = $array; }
        else { $me->__s = is_object($array) ? get_object_vars($array) : $array; }
    }
    private static function __backing($a, $self) { return is_object($a) && ($a === $self || !($a instanceof ArrayObject || $a instanceof ArrayIterator)) ? $a : null; }
    public function __construct($array = [], int $flags = 0, $iteratorClass = 'ArrayIterator') { if (!func_num_args()) { return; } if (!is_array($array) && !is_object($array)) { __spl_not_array('ArrayObject::__construct', $array); } if ($iteratorClass !== 'ArrayIterator') { $iteratorClass = __spl_class_arg('ArrayObject::__construct', 3, 'iteratorClass', 'ArrayIterator', false, $iteratorClass); } if ($this->__n) { if (func_num_args() > 2) { $this->__i = $iteratorClass; } self::__sorting(); } $this->__o = self::__backing($array, $this); if (is_object($array)) { __spl_deprecated('ArrayObject::__construct(): Using an object as a backing array for ' . ($this instanceof ArrayIterator ? 'ArrayIterator' : 'ArrayObject') . ' is deprecated, as it allows violating class constraints and invariants'); } self::__store($this, $array); $this->__f = $flags; $this->__i = $iteratorClass; }
    public function getIterator(): Iterator { $c = $this->__i; return new $c($this->__s); }
    public function exchangeArray($array): array { if (!is_array($array) && !is_object($array)) { __spl_not_array('ArrayObject::exchangeArray', $array); } if ($this->__n) { self::__sorting(); } if (is_object($array)) { __spl_deprecated('ArrayObject::exchangeArray(): Using an object as a backing array for ' . ($this instanceof ArrayIterator ? 'ArrayIterator' : 'ArrayObject') . ' is deprecated, as it allows violating class constraints and invariants'); } $old = $this->__s; $this->__o = self::__backing($array, $this); self::__store($this, $array); return $old; }
    public function getIteratorClass(): string { return $this->__i; }
    public function setIteratorClass($iteratorClass): void { $this->__i = __spl_class_arg('ArrayObject::setIteratorClass', 1, 'iteratorClass', 'ArrayIterator', false, $iteratorClass); }
    public function count(): int { return count($this->__s); }
    private static function __sorting(): never { throw new Error('Modification of ArrayObject during sorting is prohibited'); }
    // spl_array_has_dimension_ex(check_empty=2): the key exists, even
    // with a null value.
    public function offsetExists($k): bool { return isset($this->__s[$k]) || ($k === null || is_scalar($k)) && array_key_exists($k === null ? '' : (is_float($k) || is_bool($k) ? (int) $k : $k), $this->__s); }
    public function offsetGet($k): mixed { if (is_array($k) || is_object($k)) { self::__badKey($k, $this); } return $this->__s[$k]; }
    public function offsetSet($k, $v): void { if ($this->__n) { self::__sorting(); } if ($k === null) { $this->__s[] = $v; if ($this->__o !== null) { __spl_obj_store($this->__o, array_key_last($this->__s), $v); } } else { if (is_array($k) || is_object($k)) { self::__badKey($k, $this); } $this->__s[$k] = $v; if ($this->__o !== null) { __spl_obj_store($this->__o, $k, $v); } } }
    // spl_array get_hash_key's failure (zend_illegal_container_offset).
    private static function __badKey($k, $o): never { throw new TypeError('Cannot access offset of type ' . (is_object($k) ? get_class($k) : 'array') . ' on ' . get_class($o)); }
    public function offsetUnset($k): void { if ($this->__n) { self::__sorting(); } unset($this->__s[$k]); if ($this->__o !== null) { __spl_obj_store($this->__o, $k, null, true); } }
    public function getArrayCopy(): array { return $this->__s; }
    public function append($v): void { if ($this->__n) { self::__sorting(); } if ($this->__o !== null) { throw new Error('Cannot append properties to objects, use ' . get_class($this) . '::offsetSet() instead'); } $this->__s[] = $v; }
    public function getFlags(): int { return $this->__f; }
    public function setFlags(int $flags): void { $this->__f = $flags; }
    public function asort(int $flags = SORT_REGULAR): true { $this->__n++; try { asort($this->__s, $flags); } finally { $this->__n--; } return true; }
    public function ksort(int $flags = SORT_REGULAR): true { $this->__n++; try { ksort($this->__s, $flags); } finally { $this->__n--; } return true; }
    // spl_array_method parses the callback as "z": uasort() checks it.
    public function uasort($callback): true { $this->__n++; try { uasort($this->__s, $callback); } finally { $this->__n--; } return true; }
    public function uksort($callback): true { $this->__n++; try { uksort($this->__s, $callback); } finally { $this->__n--; } return true; }
    public function natsort(): true { $this->__n++; try { natsort($this->__s); } finally { $this->__n--; } return true; }
    public function natcasesort(): true { $this->__n++; try { natcasesort($this->__s); } finally { $this->__n--; } return true; }
    public function __serialize(): array { return [$this->__f & 0xffff, $this->__w ?? $this->__s, get_mangled_object_vars($this), $this->__i === 'ArrayIterator' ? null : $this->__i]; }
    public function __unserialize(array $data): void {
        self::__checkData($data);
        $this->__f = $data[0];
        if ($this->__n) { self::__sorting(); }
        if (is_object($data[1])) { __spl_deprecated('ArrayObject::__unserialize(): Using an object as a backing array for ArrayObject is deprecated, as it allows violating class constraints and invariants'); }
        self::__store($this, $data[1]);
        $this->__loadMembers($data[2]);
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
            $this->__i = $c;
        }
    }
    // ArrayObject::__unserialize's checks.
    private static function __checkData(array $data): void {
        if (!isset($data[0]) || !array_key_exists(1, $data) || !isset($data[2]) || !is_int($data[0]) || !is_array($data[2])
                || (isset($data[3]) && !is_string($data[3]))) {
            throw new UnexpectedValueException('Incomplete or ill-typed serialization data');
        }
        if (!is_array($data[1]) && !is_object($data[1])) {
            throw new InvalidArgumentException('Passed variable is not an array or object');
        }
    }
    // object_properties_load: members keyed by mangled names.
    private function __loadMembers(array $m): void { __object_properties_load($this, $m); }
    public function serialize(): string {
        __serialize_init();
        try {
            $s = 'x:' . serialize($this->__f & 0x0100ffff);
            if ($this->__o !== $this) { $s .= serialize($this->__o ?? $this->__w ?? $this->__s) . ';'; }
            $s .= 'm:' . serialize(get_mangled_object_vars($this));
        } finally { __serialize_destroy(); }
        return $s;
    }
    public function __debugInfo(): array { return __spl_array_debug_info($this); }
    public function unserialize(string $data): void {
        if ($this->__n) { self::__sorting(); }
        [$f, $s, $m] = __spl_array_unserialize($data, 'ArrayObject::unserialize');
        if ($f === null) { return; }
        if (is_object($s)) { __spl_deprecated('ArrayObject::unserialize(): Using an object as a backing array for ' . ($this instanceof ArrayIterator ? 'ArrayIterator' : 'ArrayObject') . ' is deprecated, as it allows violating class constraints and invariants'); $s = get_object_vars($s); }
        $this->__f = $f; if ($s !== null) { $this->__s = $s; }
        $this->__loadMembers($m);
    }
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
    private function __push($v): void {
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
    private function __shift() {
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
    public function shift(): mixed { if ($this->__n === 0) { throw new RuntimeException("Can't shift from an empty datastructure"); } return $this->__shift(); }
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
    public function enqueue(mixed $value): void { $this->push($value); }
    public function dequeue(): mixed { return $this->shift(); }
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
    $iterator = IteratorIterator::__newIterator($iterator, true);
    // (a list's foreach has a position of its own)
    if (!($iterator instanceof Iterator) || $iterator instanceof SplDoublyLinkedList) {
        foreach ($iterator as $_) { unset($_); $count++; }
        return $count;
    }
    for ($iterator->rewind(); $iterator->valid(); $iterator->next()) { $count++; }
    return $count;
}

function iterator_apply(Traversable $iterator, callable $callback, ?array $args = null) {
    $callback = __spl_fcc($callback);
    $count = 0;
    $iterator = IteratorIterator::__newIterator($iterator, true);
    if (!($iterator instanceof Iterator) || $iterator instanceof SplDoublyLinkedList) {
        foreach ($iterator as $_) { unset($_); $count++; if (!call_user_func_array($callback, $args ?? [])) { break; } }
        return $count;
    }
    for ($iterator->rewind(); $iterator->valid(); $iterator->next()) {
        // spl_iterator_func_apply: the call that stops it counts too.
        $count++;
        if (!call_user_func_array($callback, $args ?? [])) { break; }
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
