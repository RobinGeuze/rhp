<?php
set_error_handler(function ($n, $m, $f, $l) { echo "$n: $m @$l\n"; return true; });
class P { public function __get($n){ echo "get $n\n"; return 1; } public function __isset($n){ echo "isset $n\n"; return true; } }
class Q extends DateInterval { public function __get($n){ echo "get $n\n"; return 1; } public function __isset($n){ echo "isset $n\n"; return true; } }
class Z extends DateTimeZone { public function __get($n){ echo "get $n\n"; return 1; } public function __isset($n){ echo "isset $n\n"; return true; } }
class E extends DatePeriod { public function __get($n){ echo "get $n\n"; return 1; } public function __isset($n){ echo "isset $n\n"; return true; } }
foreach ([new P, new Q('P1D'), new Z('UTC'), new E('R4/2012-07-01T00:00:00Z/P7D')] as $o) { echo get_class($o),"\n"; var_dump(isset($o->nope), $o->nope ?? 3, empty($o->nope)); }
class Q2 extends DateInterval { public function __isset($n){ echo "isset $n\n"; return $n=='a'; } }
$q=new Q2('P1D'); var_dump(isset($q->a), isset($q->b));
class DT extends DateTime {} class TZ extends DateTimeZone {}
$d=new DT('2020-01-01 UTC'); $d->x=1; $d=unserialize(serialize($d)); $z=new TZ('UTC'); $z->x=1; $z=unserialize(serialize($z)); $z=clone $z;
