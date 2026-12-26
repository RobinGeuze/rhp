<?php
// The iterators take one slash off the directory they open: "public://" is
// "public:/", and its entries "public://a".
class P
{
    public $context;
    private $i = 0;
    function url_stat($p, $f) { return ['mode' => 0100644, 'size' => 3]; }
    function dir_opendir($p, $o) { return true; }
    function dir_readdir() { return $this->i++ ? false : 'a'; }
    function dir_closedir() { return true; }
    function dir_rewinddir() { $this->i = 0; return true; }
}
stream_wrapper_register('public', 'P');
foreach (['public://', 'public://x', 'public://x/', 'public:///'] as $u) {
    foreach ([FilesystemIterator::class, RecursiveDirectoryIterator::class, DirectoryIterator::class] as $c) {
        foreach (new $c($u) as $k => $f) {
            echo "$c $k ", $f->getPathname(), ' ', $f->getPath(), ' ', (int) $f->isFile(), "\n";
        }
    }
    echo (new SplFileInfo($u))->getPathname(), "\n";
}
