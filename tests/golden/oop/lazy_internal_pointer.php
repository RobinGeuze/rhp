<?php
// The internal pointer functions initialize a lazy object, once.
error_reporting(E_ALL & ~E_DEPRECATED);
class L { public $a = 1; public $b = 2; }
$rc = new ReflectionClass('L');
foreach (['current', 'pos', 'key', 'next', 'prev', 'reset', 'end'] as $f) {
    $g = $rc->newLazyGhost(function () { echo '[init]'; });
    $p = $rc->newLazyProxy(function () { echo '[init]'; return new L; });
    echo $f, ' ';
    var_dump($f($g), $f($p), $rc->isUninitializedLazyObject($g), $f($g), $f($p));
    $g = $rc->newLazyGhost(function () { throw new Exception('no'); });
    try { $f($g); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
}
