<?php
// A property the scope may not see: isReadable() initializes a lazy object
// and then looks among its dynamic properties only.
#[AllowDynamicProperties] class L { protected $b = 2; private $k = 1; public $n; }
class M extends L {}
foreach (['L', 'M'] as $c) {
    foreach ([function ($o) { echo '<init>'; }, function ($o) { echo '<init>'; $o->dyn = 1; }] as $init) {
        foreach (['b', 'k', 'n'] as $p) {
            foreach ([null, 'L'] as $scope) {
                $rc = new ReflectionClass($c);
                $ghost = $rc->newLazyGhost($init);
                $proxy = $rc->newLazyProxy(function () use ($c, $init) { $x = new $c; $init($x); return $x; });
                foreach ([$ghost, $proxy] as $o) {
                    echo "$c $p ", $scope ?? 'null', ' ';
                    var_dump((new ReflectionProperty('L', $p))->isReadable($scope, $o));
                }
            }
        }
        $d = new L;
        $d->dyn = 1;
        var_dump((new ReflectionProperty($d, 'dyn'))->isReadable(null, (new ReflectionClass($c))->newLazyGhost($init)));
    }
}
// What the scope's autoloader throws is the previous exception.
spl_autoload_register(function ($c) { throw new Exception("loading $c"); });
foreach (['isReadable', 'isWritable'] as $m) {
    try { (new ReflectionProperty('L', 'n'))->$m('Boom'); } catch (Error $e) { echo $e->getMessage(), ' / ', $e->getPrevious()->getMessage(), "\n"; }
}
