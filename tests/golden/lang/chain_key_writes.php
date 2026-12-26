<?php
// A key that changes what it is looked up in.
class T { public $items=[1]; static $s=[1]; public $o; function add(){ $this->items[]=5; self::$s[]=6; return count($this->items)-1; } function self(){ echo "self\n"; return $this; }
 function run(){ var_dump($this->items[$this->add()]); var_dump(self::$s[$this->add()]); var_dump($this->self()->items[$this->add()]); $this->o=$this; var_dump($this->o->items[$this->add()]); var_dump($this?->items[$this->add()]); $n='items'; var_dump($$n[$this->z($items)] ?? 'none'); var_dump($$n[$this->z($items)]); 
 var_dump($this->items[$this->add()] ?? 'none', isset($this->items[$this->add()]), self::$s[$this->add()] ?? 'none'); }
 function z(&$i){ $i=[7]; return 0; } }
(new T)->run();
function gg(){ $GLOBALS['zz']=[3]; return 0; } $x=$GLOBALS['zz'][gg()]; var_dump($x); unset($zz); var_dump($GLOBALS['zz'][gg()] ?? 'no');
