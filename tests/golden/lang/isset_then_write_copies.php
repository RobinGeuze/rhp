<?php

// A read or isset() of an element before the write must not leave a second
// owner behind: the write would copy the whole array each time.

class W
{
    public $p = [];
    public $o;
    public $q = ['a' => ['b' => []]];
    public static $s = [];

    public function isset($r) { if (!isset($this->p[$r])) $this->p[$r] = $r; }
    public function empty($r) { if (empty($this->p[$r])) $this->p[$r] = 1; }
    public function guard($r) { if (isset($this->p[$r])) return; $this->p[$r] = $r; }
    public function read($r) { if ($r && $this->p[$r - 1] === -1) return; $this->p[$r] = $r; }
    public function coalesce($r) { $x = $this->p[$r - 1] ?? 0; $this->p[$r] = $r; }
    public function exists($r) { if (!array_key_exists($r, $this->p)) $this->p[$r] = $r; }
    public function count($r) { if (count($this->p) >= 0) $this->p[] = $r; }
    public function nested($r) { if (!isset($this->q['a']['b'][$r])) $this->q['a']['b'][$r] = 1; }
    public function assign($r) { $this->q['a']['b'][$r] ??= 1; }
    public function static($r) { if (!isset(self::$s[$r])) self::$s[$r] = $r; }
    public function other($r) { $o = $this->o; if (!isset($o->p[$r])) $o->p[$r] = $r; }
    public function deep($r) { if (!isset($this->o->p[$r])) $this->o->p[$r] = $r; }
    public function dynamic($r) { $n = 'p'; if (!isset($this->$n[$r])) $this->$n[$r] = 1; }
    public function globals($r) { if (!isset($GLOBALS['zz'][$r])) $GLOBALS['zz'][$r] = 1; }
    public function match($r) { match (isset($this->p[$r])) { true => 1, false => $this->p[$r] = $r }; }
    public function ternary($r) { return isset($this->p[$r]) ? $this->p[$r] : ($this->p[$r] = $r); }
}

// A list of 10000 values takes 256 KB; a copy shows in the peak.
foreach (get_class_methods('W') as $m) {
    $w = new W;
    $w->o = new W;
    $w->p = $w->o->p = $w->q['a']['b'] = W::$s = $GLOBALS['zz'] = [];
    for ($i = 0; $i < 10000; $i++) {
        $w->$m($i);
    }
    memory_reset_peak_usage();
    $before = memory_get_usage();
    for (; $i < 10100; $i++) {
        $w->$m($i);
    }
    echo $m, ': ', memory_get_peak_usage() - $before < 100000 ? 'no copy' : 'copied', "\n";
}
