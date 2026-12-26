<?php
// ZipArchive's checks: which come before the one of the object, the options of
// addGlob() and addPattern(), and serialization.
function t(string $what, callable $f) {
    try { $r = $f(); echo $what, ': '; var_dump($r); }
    catch (Throwable $e) { echo $what, ': ', get_class($e), ': ', $e->getMessage(), "\n"; }
}
set_error_handler(function ($no, $msg) { echo "[$no] $msg\n"; return true; });
$dir = sys_get_temp_dir() . '/rhp_golden_zip_checks_' . getmypid();
mkdir($dir); mkdir("$dir/in"); file_put_contents("$dir/in/a.txt", 'aaaa'); file_put_contents("$dir/in/b.txt", 'bb');
chdir($dir);
$n = new ZipArchive;
foreach (['closed' => $n, 'open' => new ZipArchive] as $state => $z) {
    echo "== $state\n";
    if ($state === 'open') { t('openString', fn() => $z->openString()); $z->addFromString('e', 'entry'); }
    t('comp name empty', fn() => $z->setCompressionName('', 1));
    t('comp name method', fn() => $z->setCompressionName('e', -2));
    t('comp name method big', fn() => $z->setCompressionName('e', 2147483648));
    t('comp name flags', fn() => $z->setCompressionName('e', 8, 65536));
    t('comp name flags neg', fn() => $z->setCompressionName('e', 8, -1));
    t('comp name', fn() => $z->setCompressionName('e', 8, 9));
    t('comp name default', fn() => $z->setCompressionName('e', -1));
    t('comp index neg', fn() => $z->setCompressionIndex(-1, -2));
    t('comp index method', fn() => $z->setCompressionIndex(0, -2));
    t('comp index flags', fn() => $z->setCompressionIndex(0, 8, 65536));
    t('comp index', fn() => $z->setCompressionIndex(0, 8));
    t('mtime empty', fn() => $z->setMtimeName('', 1));
    t('mtime', fn() => $z->setMtimeName('e', 1));
    t('mtime index', fn() => $z->setMtimeIndex(-1, 1));
    t('delete empty', fn() => $z->deleteName(''));
    t('delete index', fn() => $z->deleteIndex(-1));
    t('rename index', fn() => $z->renameIndex(-1, ''));
    t('rename index empty', fn() => $z->renameIndex(0, ''));
    t('rename empty', fn() => $z->renameName('e', ''));
    t('rename from empty', fn() => $z->renameName('', 'x'));
    t('unchange index', fn() => $z->unchangeIndex(-1));
    t('unchange name', fn() => $z->unchangeName(''));
    t('comment name', fn() => $z->setCommentName('', 'x'));
    t('comment get', fn() => $z->getCommentName(''));
    t('attr', fn() => $z->setExternalAttributesName('', 1, 1));
    t('enc', fn() => $z->setEncryptionName('', 0));
    t('stat', fn() => $z->statName(''));
    t('locate', fn() => $z->locateName(''));
    t('extract empty', fn() => $z->extractTo(''));
    t('extract', fn() => $z->extractTo("$dir/made_$state", []));
    var_dump(is_dir("$dir/made_$state"));
    t('extract types', fn() => $z->extractTo("$dir/made_$state", [1.5, 'e']));
    t('extract types ref', fn() => $z->extractTo("$dir/made_$state", [&$z]));
    t('extract types 2', fn() => $z->extractTo("$dir/made_$state", ['nope', null]));
    t('closeString', fn() => strlen($z->closeString()) > 20);
    t('closeString again', fn() => $z->closeString());
}
t('comp method supported', fn() => ZipArchive::isCompressionMethodSupported(-2));
t('comp method supported', fn() => ZipArchive::isCompressionMethodSupported(2147483648));
t('comp method supported', fn() => ZipArchive::isCompressionMethodSupported(-1));
t('enc method supported', fn() => ZipArchive::isEncryptionMethodSupported(-1));
t('enc method supported', fn() => ZipArchive::isEncryptionMethodSupported(65536));
$z = new ZipArchive; $z->openString();
foreach ([
  ['remove_all_path' => 1], ['remove_all_path' => null], ['remove_all_path' => true],
  ['comp_method' => []], ['comp_method' => 'x'], ['comp_method' => '8'], ['comp_method' => 8.5], ['comp_method' => null], ['comp_method' => '8x'],
  ['comp_method' => -5], ['comp_method' => 4294967296 + 8], ['comp_method' => new stdClass],
  ['comp_method' => 8, 'comp_flags' => -1], ['comp_method' => 8, 'comp_flags' => 65536], ['comp_method' => 8, 'comp_flags' => []], ['comp_flags' => []],
  ['enc_method' => 'x'], ['enc_method' => '0'], ['enc_method' => 0, 'enc_password' => 1],
  ['flags' => 'x'], ['flags' => '8192'], ['flags' => []], ['flags' => 1.5], ['flags' => 0],
  ['remove_path' => ''], ['add_path' => 1], ['add_path' => 'p/', 'remove_path' => "in"], ['add_path' => "q\0r/", 'remove_path' => 'in/'],
] as $o) {
    $k = json_encode($o);
    t("glob $k", fn() => $z->addGlob('in/a*', 0, $o));
    t("pattern $k", fn() => $z->addPattern('/^b/', 'in', $o));
}
for ($i = 0; $i < $z->numFiles; $i++) { $s = $z->statIndex($i); echo $s['name'], ' ', $s['size'], ' ', $s['comp_method'], ' ', $s['encryption_method'], "\n"; }
t('pattern bad', fn() => $z->addPattern('/x', 'in'));
t('pattern dir', fn() => $z->addPattern('/x/', 'none'));
t('pattern scheme', fn() => $z->addPattern('/x/', 'foo://none'));
t('pattern empty dir', fn() => $z->addPattern('/x', 'made_open/..'));
t('pattern glob', fn() => $z->addPattern('/^a/', 'glob://in/*'));
unset($z);
t('serialize', fn() => serialize(new ZipArchive));
t('unserialize', fn() => unserialize('O:10:"ZipArchive":0:{}'));
class S extends ZipArchive { public $a = 1; }
class T extends ZipArchive { public $a = 1; function __serialize(): array { return ['a' => $this->a]; } function __unserialize(array $d): void { $this->a = $d['a'] + 1; } }
t('serialize sub', fn() => serialize(new S));
t('unserialize sub', fn() => unserialize('O:1:"S":0:{}'));
t('serialize T', fn() => serialize(new T));
t('unserialize T', fn() => unserialize(serialize(new T))->a);
t('write prop', function () { $s = new S; $s->numFiles = 1; });
t('var_export', fn() => var_export(new S, true));
chdir('/');
foreach (['in/a.txt', 'in/b.txt'] as $f) unlink("$dir/$f");
foreach (['in', 'made_closed', 'made_open', ''] as $f) rmdir("$dir/$f");
