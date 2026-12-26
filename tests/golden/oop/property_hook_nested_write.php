<?php
// Nested writes and unsets through a get hook, and the reference a &get
// hook gives to get_object_vars().
class A { public $n { get => null; } public array $arr = ['x'=>1] { get => $this->arr; } private $_b=['z'=>1]; public $b { &get => $this->_b; } public $w { get => 5; set { echo "set\n"; } } 
 public ?A $o { get => null; } }
function t($n,$f){ try { $f(new A); echo "$n ok\n"; } catch (Throwable $e) { echo "$n: ",get_class($e),' ',$e->getMessage(),"\n"; } }
t('n[x]=',fn($a)=>$a->n['x']=1);
t('n[x][y]=',fn($a)=>$a->n['x']['y']=1);
t('n->p=',fn($a)=>$a->n->p=1);
t('n->p[]=',function($a){$a->n->p[]=1;});
t('n->p->q=',function($a){$a->n->p->q=1;});
t('unset n[x]',function($a){unset($a->n['x']);});
t('unset n->p',function($a){unset($a->n->p);});
t('unset n->p->q',function($a){unset($a->n->p->q);});
t('unset n[x][y]',function($a){unset($a->n['x']['y']);});
t('unset o->p',function($a){unset($a->o->p);});
t('unset arr[x]',function($a){unset($a->arr['x']);});
t('unset arr[x][y]',function($a){unset($a->arr['x']['y']);});
t('unset b[z]',function($a){unset($a->b['z']); var_dump($a->b);});
t('unset n',function($a){unset($a->n);});
t('o->n=',function($a){$a->o->n=1;});
t('o->n[]=',function($a){$a->o->n[]=1;});
t('n->p+=',function($a){$a->n->p+=1;});
t('n->p++',function($a){$a->n->p++;});
t('&n->p',function($a){$r=&$a->n->p;});
t('&n[p]',function($a){$r=&$a->n['p'];});
t('vars',function($a){ $v=get_object_vars($a); var_dump($v); $v['b'][]=2; var_dump($a->b);});
t('foreach',function($a){ foreach($a as $k=>&$v) echo $k,"\n"; });
