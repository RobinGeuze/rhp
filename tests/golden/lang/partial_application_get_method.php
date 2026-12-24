<?php
// Partial applications of a method only the class's get_method handler
// gives: XMLReader::open() and XML() of an instance.
class Sub extends XMLReader {
    function f() { return parent::XML(?); }
}
function show($what, $f) {
    echo "-- $what\n";
    try {
        $r = $f();
        if ($r instanceof Closure) {
            $d = new ReflectionFunction($r);
            echo preg_replace('/\{closure:.*\}|@@.*/', '{closure}', $d);
            echo $d->getName() === 'XML' ? 'XML' : 'partial', ' ', get_debug_type($d->getClosureThis()), "\n";
            $r = $r('<a><b/></a>');
        }
        var_dump($r instanceof XMLReader ? $r::class : $r);
        if ($r === true) {
            global $x, $s;
            foreach ([$x, $s] as $o) {
                try {
                    var_dump($o->read(), $o->name);
                } catch (Error $e) {
                    echo $e->getMessage(), "\n";
                }
            }
        }
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
$x = new XMLReader;
$s = new Sub;
show('instance ?', fn() => $x->XML(?));
show('instance ...', fn() => $x->XML(...));
show('instance ?, ...', fn() => $x->XML(?, null, ...));
show('named', fn() => $x->XML(source: ?, flags: 0));
show('of the callable', fn() => $x->XML(...)(?));
show('array callable', fn() => [$x, 'XML'](?));
show('static', fn() => XMLReader::XML(?));
show('static ...', fn() => XMLReader::XML(...));
show('subclass', fn() => $s->XML(?));
show('parent', fn() => $s->f());
show('extra', fn() => $x->XML(?, ?, ?, ?));
show('too few', fn() => $x->XML(encoding: ?));
show('pipe', fn() => '<r/>' |> $x->XML(?));
