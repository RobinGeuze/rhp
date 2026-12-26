<?php
function t($n,$f){ echo "-- $n\n"; try { $r=$f(); if ($r!==null) var_dump($r); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
class H extends SplMinHeap { public $cb; function compare($a,$b):int { if ($this->cb) ($this->cb)($this); return parent::compare($a,$b); } }
class PQ extends SplPriorityQueue { public $cb; function compare($a,$b):int { if ($this->cb) ($this->cb)($this); return parent::compare($a,$b); } }
foreach(['H','PQ'] as $c) { echo "=== $c\n"; $mk=function() use($c){ $h=new $c; foreach([3,1,2] as $v) $c=='H'?$h->insert($v):$h->insert($v,$v); return $h; };
 $ins=fn($h)=>$c=='H'?$h->insert(9):$h->insert(9,9);
 foreach(['ins'=>$ins,'extract'=>fn($h)=>$h->extract(),'next'=>fn($h)=>$h->next(),'top'=>fn($h)=>$h->top(),'count'=>fn($h)=>var_dump(count($h)),'ser'=>fn($h)=>serialize($h),'throw'=>fn($h)=>throw new Exception('x'),'clone'=>function($h){ $g=clone $h; $g->cb=null; $g->extract(); }] as $n=>$f)
  t($n,function() use($f,$mk,$ins,$c){ foreach(['ins','ext'] as $w) { $h=$mk(); $h->cb=function($h) use($f){ $h->cb=null; $f($h); }; try { $w=='ins'?$ins($h):$h->extract(); } catch(Throwable $e){ echo get_class($e),': ',$e->getMessage(),"\n"; } $h->cb=null; var_dump($h->isCorrupted(),count($h));
   foreach(['top','extract','next','current','valid','key','__serialize','rewind'] as $m) { try { $r=$h->$m(); echo "$m ",json_encode($r),"\n"; } catch(Throwable $e){ echo "$m ",get_class($e),': ',$e->getMessage(),"\n"; } }
   try { foreach($h as $v) { echo "fe ",json_encode($v),"\n"; } } catch(Throwable $e){ echo "fe ",$e->getMessage(),"\n"; } $h->recoverFromCorruption(); var_dump($h->isCorrupted()); } });
 $e=new $c; foreach(['top','extract','next','current','key','valid'] as $m) t("empty $m",fn()=>$e->$m());
}
