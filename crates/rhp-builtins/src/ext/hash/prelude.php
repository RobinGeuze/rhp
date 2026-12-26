final class HashContext {
    // $__c is php's context struct (null once finalized), $__d the data of an
    // algorithm whose state php does not serialize (xxh3, xxh128), $__k HMAC's
    // key block over the inner pad.
    private $__algo = ''; private $__c = null; private $__d = null; private $__k = null; private $__o = 0; private $__init = null;
    private function __construct() { throw new Error('Illegal call to private/final constructor'); }
    public function __serialize(): array {
        if ($this->__o & HASH_HMAC) { throw new Exception('HashContext with HASH_HMAC option cannot be serialized'); }
        $s = __hash_context_serialize($this->__algo, $this->__c, $this);
        if ($s === null) { throw new Exception("HashContext for algorithm \"{$this->__algo}\" cannot be serialized"); }
        return [$this->__algo, $this->__o, $s[0], $s[1], $s[2]];
    }
    public function __unserialize(array $data): void {
        if ($this->__c !== null || $this->__d !== null) { throw new Exception('HashContext::__unserialize called on initialized object'); }
        if (!is_string($data[0] ?? null) || !is_int($data[3] ?? null) || !is_int($data[1] ?? null)
            || !array_key_exists(2, $data) || !is_array($data[4] ?? null)) {
            throw new Exception('Incomplete or ill-formed serialization data');
        }
        if ($data[1] & HASH_HMAC) { throw new Exception('HashContext with HASH_HMAC option cannot be serialized'); }
        $algo = strtolower($data[0]);
        if (!in_array($algo, hash_algos(), true)) { throw new Exception('Unknown hash algorithm'); }
        $this->__algo = $algo === 'snefru256' ? 'snefru' : $algo;
        $this->__o = $data[1];
        $c = __hash_context_unserialize($this->__algo, $data[3], $data[2]);
        if (is_int($c)) { throw new Exception("Incomplete or ill-formed serialization data (\"{$this->__algo}\" code $c)"); }
        $this->__c = $c;
        __hash_context_load($this, $data[4]);
    }
    public function __debugInfo(): array { return ['algo' => $this->__algo]; }
    public static function __make(string $algo, int $flags, ?string $key, $init = null): HashContext {
        $c = __reflect_new_instance_noctor('HashContext'); $c->__algo = $algo === 'snefru256' ? 'snefru' : $algo; $c->__o = $flags;
        if ($algo === 'xxh3' || $algo === 'xxh128') { $c->__d = ''; $c->__init = $init; return $c; }
        $c->__c = __hash_context_new($algo, $init);
        if ($key !== null) {
            $c->__k = __hash_hmac_key($algo, $key);
            __hash_key_guard($c);
            $c->__c = __hash_context_update($algo, $c->__c, $c->__k);
        }
        return $c;
    }
    public static function __verify(HashContext $c, string $fn): void {
        if ($c->__c === null && $c->__d === null) { throw new TypeError("$fn(): Argument #1 (\$context) must be a valid, non-finalized HashContext"); }
    }
    public static function __final(HashContext $c, bool $binary): string {
        $r = $c->__d !== null ? __hash_digest($c->__algo, $c->__d, $c->__init) : __hash_context_final($c->__algo, $c->__c, $c->__k);
        $c->__c = $c->__d = null;
        if ($c->__k !== null) { __hash_key_free($c); }
        return $binary ? $r : bin2hex($r);
    }
}
function hash_init(string $algo, int $flags = 0, string $key = "", array $options = []): HashContext {
    $algo = strtolower($algo);
    if (!in_array($algo, hash_algos(), true)) {
        throw new ValueError('hash_init(): Argument #1 ($algo) must be a valid hashing algorithm');
    }
    if ($flags & HASH_HMAC) {
        if (!in_array($algo, hash_hmac_algos(), true)) {
            throw new ValueError('hash_init(): Argument #1 ($algo) must be a cryptographic hashing algorithm if HMAC is requested');
        }
        if ($key === '') {
            throw new ValueError('hash_init(): Argument #3 ($key) must not be empty when HMAC is requested');
        }
        return HashContext::__make($algo, $flags, $key);
    }
    return HashContext::__make($algo, $flags, null, func_num_args() > 3 ? __hash_init_options($algo, $options) : null);
}
function hash_final(HashContext $context, bool $binary = false): string {
    HashContext::__verify($context, 'hash_final');
    return HashContext::__final($context, $binary);
}
function hash_copy(HashContext $context): HashContext {
    HashContext::__verify($context, 'hash_copy');
    $copy = clone $context;
    __hash_key_guard($copy);
    return $copy;
}
