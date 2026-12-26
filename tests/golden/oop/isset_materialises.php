<?php
// `??` and empty() take the property __isset() created, without __get().
#[AllowDynamicProperties]
class Lazy {
    public $declared;
    public function __construct(private string $how) { unset($this->declared); }
    public function __isset($n) { echo "isset $n\n"; if ($this->how === 'set') { $this->$n = 'made'; } if ($this->how === 'null') { $this->$n = null; } return $this->how !== 'no'; }
    public function __get($n) { echo "get $n\n"; return "got"; }
}
foreach (['set', 'null', 'none', 'no'] as $how) {
    foreach (['declared', 'dyn'] as $p) {
        echo "== $how $p\n";
        var_dump((new Lazy($how))->$p ?? 'default');
        var_dump(empty((new Lazy($how))->$p));
        var_dump(isset((new Lazy($how))->$p));
        var_dump((new Lazy($how))->$p[0] ?? 'default');
        $o = new Lazy($how);
        $o->$p ??= 'assigned';
        var_dump($o->$p);
    }
}
