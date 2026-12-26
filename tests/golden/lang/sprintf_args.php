<?php
// The printf family converts only the arguments its format uses.
class S{ function __toString(){ echo "ts "; return "S"; } }
$s='%s'; echo sprintf($s,1,new S),"\n"; echo sprintf('%s',1,new S),"\n"; printf('%s',1,new S); vprintf('%s',[1,new S]); echo sprintf('%2$s',new S,1);
echo "\n";
set_error_handler(function($n,$m,$f,$l){ throw new ErrorException($m,0,$n,$f,$l); });
class S2{ public $n; function __construct($n){ $this->n=$n; } function __toString(){ echo "ts{$this->n} "; return "S".$this->n; } function __destruct(){ echo "d{$this->n} "; } }
$t=[ fn()=>printf("%s-%s\n",new S2(1),new S2(2)), fn()=>sprintf("%s %d",new S2(1),'5x'), fn()=>sprintf("%s %d",new S2(1),"abc"), fn()=>sprintf("%d",new S2(3)), fn()=>sprintf("%s",[1]), fn()=>sprintf("%s"), fn()=>sprintf("%%%s%%",1.0), fn()=>sprintf('%s',null), fn()=>sprintf('%s',true).sprintf('%s',0.1+0.2), fn()=>printf('abc'), fn()=>printf('%%'), fn()=>printf('%s',$undef), fn()=>sprintf('%d',1.9).sprintf('%d',"1e3"), fn()=>sprintf('%d',NAN), fn()=>sprintf('%d',1e30), fn()=>printf("%d\n",null), fn()=>sprintf('%s%s',1), fn()=>sprintf('%s',1,new S2(9)), fn()=>sprintf('%d',[]), fn()=>sprintf('%d',[1]), fn()=>sprintf('%d',STDIN)>0, fn()=>is_string(sprintf('%s',STDIN)), fn()=>sprintf("%d",new stdClass), fn()=>sprintf("%s",new stdClass) ];
foreach($t as $i=>$f){ try{ $r=$f(); echo $i,' ret ',json_encode($r),"\n"; }catch(Throwable $e){ echo $i,' ',get_class($e),': ',$e->getMessage(),"\n", implode(',', array_column($e->getTrace(), 'function') |> (fn($t) => array_map(fn($f) => $f[0] == '{' ? '{closure}' : $f, $t))),"\n"; } }
