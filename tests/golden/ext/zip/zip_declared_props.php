<?php
// The six properties ZipArchive declares: what reads, writes, isset(),
// unset(), references, the views of an object and Reflection make of them.
class Magic extends ZipArchive
{
    public $own = 1;
    public function __get($n) { return "get $n"; }
    public function __isset($n) { echo "isset $n\n"; return true; }
}
class Redeclared extends ZipArchive
{
    public int $numFiles = 7;
    public $extra = 2;
}
$f = sys_get_temp_dir() . '/rhp_zip_declared_props_' . getmypid() . '.zip';
// (The length of a string with a path in it is the machine's.)
ob_start(fn($s) => preg_replace('/string\(\d+\)(?= "(?:FILE"|\{"|.?ZipArchive::|.?Redeclared::|.?Magic::))/', 'string(N)', str_replace(['\\/', realpath(sys_get_temp_dir()) . '/' . basename($f), $f], ['/', 'FILE', 'FILE'], $s)));
foreach ([new ZipArchive, new Magic, new Redeclared] as $z) {
    echo '#### ', get_class($z), "\n";
    if (!$z instanceof Magic) {
        $z->open($f, ZipArchive::CREATE | ZipArchive::OVERWRITE);
        $z->addFromString('a', 'b');
    }
    $checks = [
        'read' => fn() => [$z->numFiles, $z->status, $z->comment, $z->filename, $z->lastId, $z->statusSys],
        'write' => function () use ($z) { $z->numFiles = 3; },
        'write a string' => function () use ($z) { $z->comment = 'x'; return $z->comment; },
        'isset' => fn() => [isset($z->numFiles), isset($z->status), isset($z->nope), empty($z->numFiles), empty($z->status), empty($z->comment), $z->numFiles ?? 'd'],
        'unset' => function () use ($z) { unset($z->numFiles); return $z->numFiles; },
        'reference' => function () use ($z) { $r = &$z->numFiles; $r = 5; return $z->numFiles; },
        '++' => function () use ($z) { $z->numFiles++; return $z->numFiles; },
        '+=' => function () use ($z) { $z->numFiles += 2; return $z->numFiles; },
        '.=' => function () use ($z) { $z->comment .= 'z'; return $z->comment; },
        'get_object_vars' => fn() => get_object_vars($z),
        'cast' => fn() => (array) $z,
        'json' => fn() => json_encode($z),
        'export' => fn() => var_export($z, true),
        'print' => function () use ($z) { print_r($z); },
        'foreach' => function () use ($z) { foreach ($z as $k => $v) { echo "$k=>", json_encode($v), "\n"; } },
        'property_exists' => fn() => [property_exists($z, 'numFiles'), property_exists($z, 'nope'), get_class_vars(get_class($z))],
        'reflection' => function () use ($z) {
            $r = new ReflectionProperty($z, 'numFiles');
            return [$r->getValue($z), $r->isInitialized($z), $r->hasDefaultValue(), $r->isVirtual(), $r->hasHooks(), $r->getModifiers(), (string) $r, (string) $r->getType(), $r->getDocComment(), $r->isReadOnly(), $r->isDynamic()];
        },
        'reflection set' => function () use ($z) { (new ReflectionProperty($z, 'numFiles'))->setValue($z, 4); },
        'compare' => fn() => $z == $z,
        'serialize' => fn() => serialize($z),
        'count' => fn() => count($z),
        'names' => fn() => array_map(fn($p) => $p->class . '::' . $p->name, (new ReflectionObject($z))->getProperties()),
        'closed' => function () use ($z) { $z->close(); return [$z->numFiles, $z->filename, $z->status]; },
    ];
    foreach ($checks as $n => $c) {
        echo "== $n\n";
        try {
            var_dump($c());
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
@unlink($f);
