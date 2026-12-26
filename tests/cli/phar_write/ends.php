<?php
// How requests end: handles that are still open are closed and what was
// written to them goes into the archive, and an archive that runs keeps its
// file open.
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_ends_' . getmypid();
mkdir($d);
chdir($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
function run(string $args): void {
    global $d;
    exec(escapeshellarg(PHP_BINARY) . " -n -d phar.readonly=0 -d display_errors=1 -d log_errors=0 $args 2>&1", $out, $status);
    foreach ($out as $line) { echo str_replace($d, 'DIR', $line), "\n"; }
    echo "status $status\n";
}
$ends = [
    'exit' => '$h = fopen(URL, "w"); fwrite($h, "data"); exit(3);',
    'fatal' => '$h = fopen(URL, "w"); fwrite($h, "data"); nofunc();',
    'cycle' => '$o = new stdClass; $o->o = $o; $o->h = fopen(URL, "w"); fwrite($o->h, "data"); unset($o);',
    'object' => '$f = new SplFileObject(URL, "w"); $f->fwrite("data");',
    'gone' => '$h = fopen(URL, "w"); fwrite($h, "data"); rename(getcwd(), getcwd() . "_moved"); echo "end\n";',
];
foreach (['a.phar', 'a.phar.tar', 'a.phar.zip'] as $name) {
    foreach ($ends as $end => $code) {
        echo "== $name $end\n";
        // (a name with a dot could be an archive's)
        $dir = "$d/" . strtr($name, '.', '_') . "_$end";
        mkdir($dir);
        chdir($dir);
        // (made by a process of its own, for this one keeps archives open)
        file_put_contents('make.php', "<?php \$p = new Phar('$name'); \$p['old'] = 'old';");
        run('make.php');
        file_put_contents('end.php', "<?php const NAME = '$name'; define('URL', 'phar://' . getcwd() . '/$name/new'); $code");
        run('end.php');
        if ($end !== 'gone') {
            foreach (new Phar($name) as $file) { echo $file->getFilename(), '=', $file->getContent(), "\n"; }
        }
    }
}
// an archive that deletes or replaces itself as it runs
foreach (['a.phar', 'a.phar.tar', 'a.phar.zip'] as $name) {
    foreach (['unlink(FILE)', 'rename("new", FILE)'] as $i => $code) {
        echo "== $name $code\n";
        $dir = "$d/" . strtr($name, '.', '_') . "_$i";
        mkdir($dir);
        chdir($dir);
        foreach (['new', 'old'] as $n => $which) {
            $p = new Phar("$which.$name");
            if ($which === 'new') { $p['pad'] = str_repeat('x', 5000); }
            $p['main.php'] = "<?php define('FILE', Phar::running(false)); $code; require __DIR__ . '/lib.php'; echo \"done\\n\";";
            $p['lib.php'] = "<?php echo \"[$which]\";";
            $p->setStub('<?php require "phar://" . __FILE__ . "/main.php"; __HALT_COMPILER();');
            unset($p);
        }
        rename("new.$name", 'new');
        // (the phar format's own opens its file again, and may not find it)
        if ($name !== 'a.phar') { run("old.$name"); }
    }
}
