<?php
// php's property handlers never call a subclass's accessors.
class S extends SimpleXMLElement {
    function __get($n) { return "get $n"; }
    function __set($n, $v) { echo "set $n\n"; }
    function __isset($n) { return true; }
    function __unset($n) { echo "unset $n\n"; }
}
class S2 extends S {}
foreach (['S', 'S2'] as $c) {
    $s = new $c('<r a="1"><b>2</b><c><d/></c></r>');
    var_dump((string)$s->b, isset($s->nope), isset($s->b), empty($s->b), $s->nope ?? 'none');
    $s->b = 'new';
    $s->e = 'added';
    $s->c->d = 'deep';
    $s->f->g = 'made';
    unset($s->c->nope, $s->b);
    echo $s->asXML();
    var_dump($s->__get('b'), $s->__isset('zz'));
    $s->__set('b', 1);
    $s->__unset('b');
    foreach ($s as $k => $v) echo $k, '=', $v, ' ', get_class($v), "\n";
}
// Nothing to add below an attribute.
$s = new SimpleXMLElement('<r a="1"/>');
var_dump(get_class($s['a']->addChild('q', 'v')));
echo $s->asXML();
