<?php
// Where extractTo() puts an entry: virtual_file_ex() on a relative name, then
// php_zip_make_relative_path().
$top = realpath(sys_get_temp_dir()) . '/rhp_golden_zip_extract_names';
function rmtree($p) {
    if (is_dir($p) && !is_link($p)) {
        foreach (array_diff(scandir($p), ['.', '..']) as $e) rmtree("$p/$e");
        rmdir($p);
    } elseif (is_link($p) || file_exists($p)) { unlink($p); }
}
function ls($d, $pre = '') {
    $o = [];
    foreach (is_dir($d) ? array_diff(scandir($d), ['.', '..']) : [] as $e) {
        if (is_dir("$d/$e")) { $o[] = "$pre$e/"; $o = array_merge($o, ls("$d/$e", "$pre$e/")); } else { $o[] = "$pre$e"; }
    }
    return $o;
}
set_error_handler(function ($no, $msg) use ($top) { echo "[$no] ", str_replace($top, 'TOP', $msg), "\n"; return true; });
rmtree($top);
mkdir($top);
$long = str_repeat('x/', PHP_MAXPATHLEN >> 1);
foreach ([
    'a', 'a/b', 'a../b', 'v1./readme', '.../h', 'x/v1./y/z', 'v1./w./k', 'g/../', 'g/..', 'g/../h', './c', 'a/./f', 'd//e', 'd//', 'dir/', 'dir/.', 'dir/./',
    '../up', '../../up', '../a/../up', 'a/../../b', 'a/../../../b', 'a/b/../../../../c', '../../', '..', 'x/..', 'x/../..', 'x/../../y/..', '.', './', '/', '//',
    '/abs', '/abs/../../q', '/v1./r', '/..', 'e/.', 'a/..b/c', 'a/b../c', '..a/b', '...', './../a', '.././../a', "{$long}y", $long,
] as $i => $name) {
    $z = new ZipArchive;
    $z->openString();
    $z->addFromString($name, str_ends_with($name, '/') ? '' : 'x');
    $z->openString($z->closeString());
    echo strlen($name) > 99 ? 'long' : $name, ': ';
    echo json_encode($z->extractTo("$top/in/d$i")), ' ', json_encode(ls("$top/in/d$i"), JSON_UNESCAPED_SLASHES), "\n";
}
echo json_encode(array_diff(scandir($top), ['.', '..', 'in'])), "\n";
rmtree($top);
