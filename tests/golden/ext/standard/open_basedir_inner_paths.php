<?php
// open_basedir also holds for the file behind php://filter and for a
// file:// source of copy().
$top = realpath(sys_get_temp_dir()) . '/rhp-basedir-' . getmypid();
mkdir($top);
mkdir("$top/in");
file_put_contents("$top/out.txt", "secret\n");
file_put_contents("$top/in/in.txt", "fine\n");
chdir("$top/in");
set_error_handler(function ($no, $msg) use ($top) {
    echo "  [$no] ", str_replace($top, 'TOP', $msg), "\n";
    return true;
});
ini_set('open_basedir', "$top/in");
$filter = 'php://filter/read=string.toupper/resource=';
$urls = [
    "$top/out.txt", "file://$top/out.txt", "{$filter}$top/out.txt", "{$filter}file://$top/out.txt", "{$filter}../out.txt",
    "$filter{$filter}$top/out.txt", "php://filter/resource=$top/out.txt", "{$filter}in.txt", "{$filter}nowhere/x", "{$filter}foo://x/y",
];
foreach ($urls as $url) {
    echo str_replace($top, 'TOP', $url), "\n";
    var_dump(file_get_contents($url), is_resource(fopen($url, 'r')), copy($url, 'copy.txt'));
}
echo "written\n";
var_dump(file_put_contents("php://filter/write=string.toupper/resource=$top/new.txt", 'x'));
var_dump(exif_read_data("$top/out.txt"), exif_thumbnail("file://$top/out.txt"));
register_shutdown_function(function () use ($top) {
    // (the limit cannot be lifted: a child removes the files)
    exec('rm -r ' . escapeshellarg($top));
});
