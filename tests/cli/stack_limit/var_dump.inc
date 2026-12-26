<?php
// php takes little of the stack for a level: all of them are printed.
class N { public $n; function __debugInfo(): array { return ['n' => $this->n]; } }
class P { public $n; }
ini_set('memory_limit', '1G');
$shapes = [
    '__debugInfo' => [2500, function ($p) { $o = new N; $o->n = $p; return $o; }],
    'SplObjectStorage' => [1000, function ($p) { $o = new SplObjectStorage; $o[$p ?? new P] = 1; return $o; }],
    'ArrayObject' => [2500, fn($p) => new ArrayObject([$p])],
    'object' => [4000, function ($p) { $o = new P; $o->n = $p; return $o; }],
    'array' => [4000, fn($p) => [$p]],
];
foreach ($shapes as $name => [$n, $wrap]) {
    $v = null;
    for ($i = 0; $i < $n; $i++) {
        $v = $wrap($v);
    }
    foreach (['var_dump', 'debug_zval_dump'] as $dump) {
        $size = 0;
        $limit = false;
        ob_start(function ($b) use (&$size, &$limit) {
            $size += strlen($b);
            $limit = $limit || str_contains($b, 'nesting level too deep');
            return '';
        }, 1 << 20);
        $dump($v);
        ob_end_clean();
        echo "$name $dump: ", $dump === 'var_dump' ? $size : 'done', $limit ? ' cut' : '', "\n";
    }
}
