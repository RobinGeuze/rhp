<?php
// The containers php makes on the way stay when the write fails.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class T{public static $sa=[]; public $p=[]; public $n; public array $t=[];}
function w($l,$f){ echo "$l: "; $z=null; try{ $f($z); }catch(Throwable $e){echo get_class($e),": ",$e->getMessage();} echo ' ',json_encode($z),"\n"; }
w('static',function(&$z){ T::$sa=[]; try{ T::$sa['a']->q=1; }finally{$z=T::$sa;} });
w('prop',function(&$z){ $o=new T; try{ $o->p['a']->q=1; }finally{$z=$o;} });
w('prop typed',function(&$z){ $o=new T; try{ $o->t['a']->q=1; }finally{$z=$o;} });
w('prop null',function(&$z){ $o=new T; try{ $o->n['a']->q=1; }finally{$z=$o;} });
w('prop null2',function(&$z){ $o=new T; try{ $o->n['a']['b']->q=1; }finally{$z=$o;} });
w('elem',function(&$z){ $o=['x'=>[]]; try{ $o['x']['a']->q=1; }finally{$z=$o;} });
w('elem2',function(&$z){ $o=[]; try{ $o['x']['a']->q=1; }finally{$z=$o;} });
w('elem push',function(&$z){ $o=[]; try{ $o['x'][]->q=1; }finally{$z=$o;} });
w('elem ref',function(&$z){ $o=[]; try{ $r=&$o['x']['a']->q; }finally{$z=$o;} });
w('elem illegal',function(&$z){ $o=[]; try{ $o['x'][[]]=1; }finally{$z=$o;} });
w('elem illegal2',function(&$z){ $o=['x'=>null]; try{ $o['x'][[]]=1; }finally{$z=$o;} });
w('elem illegal3',function(&$z){ $o=new T; try{ $o->n['q'][[]]=1; }finally{$z=$o;} });
w('elem incdec',function(&$z){ $o=[]; try{ $o['x'][[]]++; }finally{$z=$o;} });
w('elem op',function(&$z){ $o=[]; try{ @$o['x'][[]].=1; }finally{$z=$o;} });
w('op prop',function(&$z){ $o=[]; try{ @$o['x']->y.=1; }finally{$z=$o;} });
w('op unsup',function(&$z){ $o=[]; try{ @$o['x']+=[]+[1]; $o['y']=1; @$o['q']/=0; }finally{$z=$o;} });
w('op unsup p',function(&$z){ $o=new T; try{ @$o->n['k']['j']/=0; }finally{$z=$o;} });
w('op unsup str',function(&$z){ $o=new T; try{ @$o->n['k']->j/="a"; }finally{$z=$o;} });
