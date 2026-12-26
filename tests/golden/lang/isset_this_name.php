<?php
// ${'this'} is $this; $$t with "this" is it only for a read.
class A { function m(){ $t='this'; $r=[isset(${'this'}), empty(${'this'}), isset($this), empty($this), isset($$t), is_object($$t ?? 5), empty($$t)]; echo json_encode($r),"\n"; }
static function s(){ $t='this'; $r=[isset(${'this'}), empty(${'this'}), isset($this), empty($this), isset($$t), is_object($$t ?? 5), empty($$t)]; echo json_encode($r),"\n"; if (empty($$t)) echo "e\n"; if (isset($$t)) echo "s\n"; if (isset(${'this'})) echo "s\n"; if (empty(${'this'})) echo "e\n"; }} (new A)->m(); A::s();
function t($e){ var_dump(isset(${'this'})); if (empty(${'this'})) echo "e\n"; if (isset(${'this'})) echo "s\n"; return [$e, empty(${'this'})]; } var_dump(t(2)); 
class B { static function s(){ return isset(${'this'}); } function m(){ return isset(${'this'}); } function c(){ return function(){ return isset(${'this'}); }; } } var_dump(B::s(), (new B)->m(), (new B)->c()()); var_dump(isset(${'this'}));
