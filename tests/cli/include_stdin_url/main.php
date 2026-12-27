<?php
set_include_path('.');
set_error_handler(function ($n, $m) { echo "  [$m]\n"; return true; });
$file = sys_get_temp_dir() . '/rhp_include_stdin_url_' . getmypid();
file_put_contents($file, '<?php echo "from the file\n"; return 5;');
$h = fopen($file, 'r');
for ($fd = 3; $fd < 100; $fd++) {
    $x = @fopen("php://fd/$fd", 'r');
    if ($x && fstat($x)['ino'] === fstat($h)['ino']) { break; }
}
rewind($h);
$bad = sys_get_temp_dir() . '/rhp_include_stdin_url_bad_' . getmypid();
file_put_contents($bad, '<?php a b c');
$urls = [
    "php://fd/$fd", 'php://filter/resource=php://stdin', 'php://stdin', 'php://input', 'PHP://INPUT',
    'php://filter/resource=php://input', 'php://fd/x', 'php://nope', 'php://filter/resource=php://nope',
    'php://filter/resource=foo://x', 'data:,<?php a b c', $bad, "php://filter/string.tolower/resource=$bad",
];
foreach ($urls as $u) {
    foreach (['include', 'include_once', 'include_once'] as $k) {
        echo "$k ", str_replace([$bad, "fd/$fd"], ['BAD', 'fd/N'], $u), "\n";
        ob_start(fn($s) => str_replace([$bad, trim($bad, '/'), "fd/$fd"], ['BAD', 'BAD', 'fd/N'], preg_replace('/filter "(' . $fd . '|' . implode('|', array_map('preg_quote', explode('/', trim($bad, '/')))) . ')"/', 'filter "PART"', $s)));
        try {
            var_dump($k === 'include' ? include $u : include_once $u);
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
        ob_end_flush();
    }
}
echo count(get_included_files()), "\n";
unlink($file);
unlink($bad);
