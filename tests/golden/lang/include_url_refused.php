<?php
// include reads code only from local streams while allow_url_include is off,
// also below php://filter.
$code = '<?php echo "RAN\n";';
$d = 'data:text/plain,' . urlencode($code);
chdir(sys_get_temp_dir());
$local = basename(tempnam('.', 'inc'));
file_put_contents($local, $code);
set_error_handler(function ($n, $m) use ($local) { echo '  ', str_replace([$local, get_include_path()], ['LOCAL', 'PATH'], $m), "\n"; return true; });
$urls = [
    'data' => $d,
    'data://' => 'data://text/plain,' . urlencode($code),
    'filter, data' => "php://filter/resource=$d",
    'filter, data://' => 'php://filter/resource=data://text/plain;base64,' . base64_encode($code),
    'filter with rot13, data' => 'php://filter/read=string.rot13/resource=data:text/plain,' . urlencode(str_rot13($code)),
    'filter in filter' => "php://filter/read=string.toupper/resource=php://filter/resource=$d",
    'upper case' => "PHP://FILTER/RESOURCE=$d",
    'upper case scheme' => "PHP://filter/resource=DATA:text/plain," . urlencode($code),
    'input' => 'php://input',
    'filter, input' => 'php://filter/resource=php://input',
    'stdin' => 'php://stdin',
    'filter, stdin' => 'php://filter/resource=php://stdin',
    'fd' => 'php://fd/0',
    'filter, http' => 'php://filter/resource=http://127.0.0.1:1/x',
    'filter, local file' => "php://filter/resource=$local",
    'filter in filter, local file' => "php://filter/resource=php://filter/resource=$local",
];
foreach ($urls as $name => $u) {
    foreach (['include', 'include_once'] as $kind) {
        echo "$name, $kind\n";
        try {
            var_dump($kind === 'include' ? include $u : include_once $u);
        } catch (Error $e) {
            echo '  ', get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
unlink($local);
echo count($urls), " addresses done\n";
