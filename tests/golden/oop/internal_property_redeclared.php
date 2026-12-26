<?php
// An internal class's property handlers come before the hooks of a subclass.
function t($f){ try { $f(); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
class T extends DOMText { public string $data { get => 'mine:'.parent::$data::get(); set { echo "set $value\n"; parent::$data::set($value.'!'); } } }
t(function(){ $t=new T('abc'); var_dump($t->data, isset($t->data)); $t->data='q'; var_dump($t->data, $t->nodeValue); print_r(array_keys((array)$t)); var_dump(array_key_exists('data',get_object_vars($t))); $c=clone $t; var_dump($c->data); });
class G extends DOMText { public string $data { get => 'only get'; } }
t(function(){ $t=new G('abc'); var_dump($t->data); $t->data='w'; var_dump($t->nodeValue); });
class S extends DOMText { public string $data { set { echo "S set $value\n"; } } }
t(function(){ $t=new S('abc'); var_dump($t->data); $t->data='w'; var_dump($t->nodeValue); unset($t->data); });
class R extends DOMText { public string $data = 'zz'; }
t(function(){ $t=new R('abc'); var_dump($t->data, $t->nodeValue); $t->data='w'; var_dump($t->data, $t->nodeValue); });
class RR extends R { }
t(function(){ $t=new RR('abc'); var_dump($t->data, $t->nodeValue); });
class X extends XMLReader { public string $name { get => 'hooked'; } }
t(function(){ $x=X::XML('<a/>'); var_dump(get_class($x)); $x->read(); var_dump($x->name,$x->localName); });
class P extends DatePeriod { public ?DateInterval $interval { get => null; } }
t(function(){ $p=new P(new DateTime('2020-01-01'),new DateInterval('P1D'),2); var_dump($p->interval); foreach($p as $d) echo $d->format('d'),"\n"; });
class D extends DOMDocument { public bool $formatOutput { get => true; } public ?string $documentURI = 'zz'; }
t(function(){ $d=new D; $d->loadXML('<a><b/></a>'); var_dump($d->formatOutput, $d->documentURI === 'zz'); echo $d->saveXML(); $d->formatOutput=false; });
