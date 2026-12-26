<?php
// Callbacks are checked before the arrays (array_udiff family, array_walk).
$fs=['array_udiff'=>1,'array_udiff_assoc'=>1,'array_diff_ukey'=>1,'array_diff_uassoc'=>1,'array_udiff_uassoc'=>2,'array_uintersect'=>1,'array_uintersect_assoc'=>1,'array_intersect_ukey'=>1,'array_intersect_uassoc'=>1,'array_uintersect_uassoc'=>2];
$A=[[],['a'],['a','zz'],['a',[1],'zz'],[[1],'b','zz'],[[1],[1],'zz'],[[1],[1],'zz','zz'],['a','b','strcmp'],[[1],'b','strcmp'],['a','b','strcmp','strcmp'],[[1],'b','strcmp','strcmp'],[[1],[1],'strcmp','zz'],[[1],[1],'zz','strcmp'],[[1],'strcmp'],['strcmp'],[[1],'zz'],[[1],[1]],['zz','strcmp','strcmp']];
foreach($fs as $f=>$_) foreach($A as $i=>$a) { try { echo $f,$i,' ',json_encode($f(...$a)),"\n"; } catch(Error $e) { echo $f,$i,' ',get_class($e),' ',$e->getMessage(),"\n"; } }
foreach(['array_walk','array_walk_recursive'] as $f) foreach([5,'x',null,new stdClass,[1]] as $v) { try { echo json_encode($f($v,'zz')),"\n"; } catch(Error $e) { echo $e->getMessage(),"\n"; } }
foreach(['array_map','array_filter','array_reduce','usort','uasort','uksort','array_find','preg_replace_callback_array','iterator_apply','call_user_func_array'] as $f) { $v=5; foreach([[5,'zz'],['zz',5],['zz','zz',5]] as $a) try { echo json_encode(@$f(...$a)),"\n"; } catch(Error $e) { echo $e->getMessage(),"\n"; } }

var_dump(array_walk(...)); try{array_walk(5,'x');}catch(Error $e){echo $e->getMessage(),"\n";} $i=5; try{array_walk($i,'x');}catch(Error $e){echo $e->getMessage(),"\n";} try{var_dump(iterator_to_array(5));}catch(Error $e){echo $e->getMessage(),"\n";} try{usort($i,'x');}catch(Error $e){echo $e->getMessage(),"\n";}
