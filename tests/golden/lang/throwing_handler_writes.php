<?php
// What a write leaves behind when the error handler throws on its way.
class O { public $q; public int $i = 5; }
function t($name, $f) { $o = new O; $a='abc'; $arr=[1]; 
 try { $f($o,$a,$arr); } catch (\Throwable $e) { echo $name,': ',get_class($e),' ',$e->getMessage(),"\n"; }
 var_dump($o,$a,$arr); }
set_error_handler(function($n,$m){ throw new Exception($m); });
t('prop++', function($o,&$a,&$arr){ $o->a++; });
t('++prop', function($o,&$a,&$arr){ ++$o->a; });
t('prop--', function($o,&$a,&$arr){ $o->a--; });
t('--prop', function($o,&$a,&$arr){ --$o->a; });
t('prop.=', function($o,&$a,&$arr){ $o->a .= 1; });
t('prop+=', function($o,&$a,&$arr){ $o->a += 1; });
t('prop[]=', function($o,&$a,&$arr){ $o->a[] = 1; });
t('prop[u]=', function($o,&$a,&$arr){ $o->a[$u] = 1; });
t('dim++', function($o,&$a,&$arr){ $arr['x']++; });
t('++dim', function($o,&$a,&$arr){ ++$arr[7]; });
t('dim.=', function($o,&$a,&$arr){ $arr['x'] .= 'k'; });
t('dimdim.=', function($o,&$a,&$arr){ $arr['x']['y'] .= 'k'; });
t('str xy', function($o,&$a,&$arr){ $a[1]='xy'; });
t('str off', function($o,&$a,&$arr){ $a[1.7]='x'; });
t('str off2', function($o,&$a,&$arr){ $a[true]='x'; });
t('str neg', function($o,&$a,&$arr){ $a[-9]='x'; });
t('str nul', function($o,&$a,&$arr){ $a[1]=null; });
t('str arr', function($o,&$a,&$arr){ $a[1]=[1]; });
t('null ++', function($o,&$a,&$arr){ $u++; });
t('null .=', function($o,&$a,&$arr){ $u.='x'; });
t('null dim ??=', function($o,&$a,&$arr){ $arr[$u] ??= 3; });
t('nest', function($o,&$a,&$arr){ $arr[$u][$v] = $w; });
t('nest2', function($o,&$a,&$arr){ $arr[1.5][2.5] = 3; });
t('unset', function($o,&$a,&$arr){ unset($arr[1.5][2.5]); });
