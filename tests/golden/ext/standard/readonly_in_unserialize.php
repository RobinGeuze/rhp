<?php
// A readonly property may be written once more in __unserialize().
class R { public readonly int $x; public readonly array $d; function __construct($x){$this->x=$x;$this->d=[1];}
 function __serialize(): array { return ['x'=>$this->x]; }
 function __unserialize(array $a): void { $this->x = $a['x']+1; $this->d=[]; try { $this->x = 5; } catch (Error $e) { echo $e->getMessage(), "\n"; } } }
var_dump(unserialize(serialize(new R(1))));
class RD { public readonly int $x = 5; 
 function __serialize(): array { return ['x'=>$this->x]; }
 function __unserialize(array $a): void { var_dump($this->x); $this->x = $a['x']+1; try { $this->x = 5; } catch (Error $e) { echo $e->getMessage(), "\n"; } } }
var_dump(unserialize(serialize(new RD)));
try { $o = new RD; $o->__unserialize(['x'=>1]); } catch (Error $e) { echo $e->getMessage(), "\n"; }
