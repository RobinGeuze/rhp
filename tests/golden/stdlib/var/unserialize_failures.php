<?php
// unserialize() of data that is empty, cut short, of the wrong type or for a
// class with no unserializer, and the unserialize_callback_func directive.
ob_start();
function t($f){ try{ var_dump($f()); }catch(Throwable $e){ echo get_class($e),': ',$e->getMessage(),"\n"; } }
class SL{public $p=1; private $q=2; function __sleep(){return ['p','p','q',"n\0x",3];}} class SL2{function __sleep(){return 1;}} class SS{function __serialize(){return 1;}}
enum En:string{case A='a'; const B=1; const C=self::A;}
class T{public int $i=5; public ?T $n; public T|string $s='d'; public $u=9; readonly int $ro; function __destruct(){echo "~T\n";}}
class W extends T{function __wakeup(){echo "wake ";var_dump($this);}}
class U{public $d; function __unserialize($a){echo "uns\n"; $this->d=$a;}}
class R{public readonly int $x; function __construct($x=3){$this->x=$x;} function __unserialize($a){$this->x=1; try{$this->x=2;}catch(Error $e){echo $e->getMessage(),"\n";}}}
ob_start(); t(fn()=>serialize(new SL)); t(fn()=>serialize(new SL2)); t(fn()=>serialize(new SS)); echo str_replace("\0","<NUL>",ob_get_clean()),"\n";
foreach(['','a','i:5;x','E:4:"En:A";','E:4:"En:B";','E:4:"En:C";','E:5:"En:A'."\0".'";','E:4:"En:D";','E:7:"NoSuc:A";','E:3:"T:A";','E:2:"EN";','C:1:"T":0:{}','C:1:"T":1:{a}','C:3:"Nop":3:{abc}','a:1:{i:0;C:1:"T":0:{}}',
 'O:1:"T":1:{s:1:"i";s:1:"x";}','O:1:"T":1:{s:1:"i";i:7','O:1:"T":1:{s:1:"i";a:1:{i:0;i:1;','O:1:"T":2:{s:1:"i";i:7;s:1:"i";s:1:"q";}','O:1:"T":1:{s:1:"n";O:1:"T":1:{s:1:"i";N;}}','O:1:"W":1:{s:1:"i";i:3;','O:1:"W":1:{s:1:"i";i:3;}','O:1:"U":1:{i:0;i:3;','O:1:"U":1:{i:0;i:3;}','O:1:"R":0:{}',
 'a:2:{i:0;O:1:"T":1:{s:1:"i";s:1:"x";}i:1;R:3;}','O:1:"T":2:{s:1:"u";i:1;s:1:"i";R:2;}','O:1:"T":2:{s:1:"i";i:1;s:1:"u";R:2;}','O:9:"Exception":1:{s:16:"'."\0".'Exception'."\0".'trace";i:1;}','O:3:"Nop":1:{s:1:"a";i:1;}','O:7:"Closure":0:{}','a:2:{i:0;O:1:"U":1:{i:0;O:1:"U":0:{}}i:1;O:1:"W":0:{}'] as $s){ echo str_replace("\0",'<NUL>',$s),"\n"; ob_start(); t(fn()=>unserialize($s)); echo str_replace("\0","<NUL>",ob_get_clean()); }
foreach([["a\0b"],[1],["x y"],[new stdClass],[[]]] as $c){ob_start(); t(fn()=>unserialize('i:1;',['allowed_classes'=>$c]));echo str_replace("\0","<NUL>",ob_get_clean());}
t(fn()=>unserialize('i:1;',['max_depth'=>-1])); t(fn()=>unserialize('',['max_depth'=>-1])); t(fn()=>unserialize('',[]));
foreach(['nofn','T::x','strlen','cb1','cb2','cb3',"cb1\0z",'CB::st','CB::ns','CB::pr','a::b::c',''] as $cb){echo "== cb $cb\n"; ini_set('unserialize_callback_func',$cb); var_dump(ini_get('unserialize_callback_func')===$cb); t(fn()=>unserialize('O:4:"Mis1":0:{}')); t(fn()=>unserialize('a:2:{i:0;O:4:"Mis2":0:{}i:1;C:4:"Mis2":1:{x}}'));}
function cb1($c){echo "cb1 $c\n";} function cb2($c){throw new Exception("cb2 $c");} function cb3($c){echo "cb3\n"; eval("class $c{}");}
class CB{static function st($c){echo "st $c\n";} function ns($c){echo "ns\n";} private static function pr($c){echo "pr\n";}}
// The directory of the script is not part of the output.
$out = ob_get_clean();
echo str_replace(__DIR__ . '/', '', $out);
