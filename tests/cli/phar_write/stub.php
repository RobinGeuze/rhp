<?php
// Phar::createDefaultStub()'s archive, run; an error names no key.
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_stub_' . getmypid();
mkdir($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace($d, 'DIR', $s));
foreach (['a.phar', 'b.phar.tar', 'c.phar.zip', 'd.phar'] as $name) {
    $p = new Phar($plain = "$d/$name");
    $n = "App_$name[0]";
    $p['main.php'] = "<?php namespace $n; require __DIR__ . '/lib/f.php'; echo f(), ' ', basename(\\Phar::running(false)), ' ', count(get_included_files()), \"\\n\";";
    $p['lib/f.php'] = "<?php namespace $n; function f() { return __FILE__ . ':' . __LINE__; }";
    if ($p->isFileFormat(Phar::PHAR)) {
        $p->setDefaultStub('main.php');
    } else {
        $p->setStub('<?php Phar::mapPhar("alias.phar"); require "phar://" . __FILE__ . "/main.php"; __HALT_COMPILER();');
    }
    if ($name === 'd.phar') { $p->compress(Phar::GZ, 'phar.gz'); $plain .= '.gz'; }
    unset($p);
    echo "== $name\n";
    include $plain;
}
try {
    (new PharData("$d/s.tar"))->setSignatureAlgorithm(Phar::OPENSSL, 'secret');
} catch (Exception $e) {
    echo $e->getMessage(), "\n", preg_replace('/^.*: /', '', explode("\n", $e->getTraceAsString())[0]), "\n";
}
foreach ([Phar::class, PharData::class] as $class) {
    $param = (new ReflectionMethod($class, 'setSignatureAlgorithm'))->getParameters()[1];
    echo $class, ' ', $param->getName(), ' ', implode(',', array_map(fn($a) => $a->getName(), $param->getAttributes())), "\n";
}
