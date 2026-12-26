<?php
// A compound assignment or ++ on a refused container does not run its operator.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class T{public $p; public ?array $na;}
function w($f){ try{ var_dump($f()); }catch(Throwable $e){echo get_class($e),": ",$e->getMessage(),"\n"; if($p=$e->getPrevious()) echo "  <- ",$p->getMessage(),"\n";} }
w(function(){ $a=new T; $a['k']*="s"; return $a;});
w(function(){ $a=new T; $a['k']+=1; return $a;});
w(function(){ $a=new T; $a['k'].="x"; return $a;});
w(function(){ $a=new T; $a['k']+=[]; return $a;});
w(function(){ $a=new T; $a->p['k']['z']+=[]; return $a;});
w(function(){ $a=1; $a['k']+=[]; return $a;});
w(function(){ $a=1; $a->x+=[]; return $a;});
w(function(){ $a=null; $a->x*="s"; return $a;});
w(function(){ $a="abc"; $a[0]*="s"; return $a;});
w(function(){ $a="abc"; $a['x']['y']*="s"; return $a;});
w(function(){ $a=1; $a->x['z']+=[]; return $a;});
w(function(){ $a=null; $a['x']--; return $a;});
w(function(){ $a=null; $a->x--; return $a;});
w(function(){ $a=[]; $a['q']->x--; return $a;});
w(function(){ $a=[]; $a['q']->x+=[]; return $a;});
w(function(){ $a=new T; $a['x']--; return $a;});
w(function(){ $a=new T; $a['x']['y']--; return $a;});
w(function(){ $a=new T; $a->p->x--; return $a;});
w(function(){ $a=new T; $a->p->x.=new T; return $a;});
w(function(){ $a=5; $a['x'].=new T; return $a;});
