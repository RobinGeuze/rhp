<?php
// spl_classes(), and the class name arguments of SPL's methods.
set_error_handler(function ($no, $msg) { echo "[$no] $msg\n"; return true; });
$c = spl_classes();
echo count($c), ' ', implode(',', $c), "\n";
var_dump(array_keys($c) === array_values($c));
var_dump(spl_object_hash(new stdClass) !== '');
var_dump(class_parents('Missing'), class_implements('Missing', false), class_uses("a\0b"));
class Info extends SplFileInfo {}
class File extends SplFileObject {}
class Ar extends ArrayIterator {}
foreach (['stdClass', 'Missing', 'info', 'file', 'ar'] as $cl) {
    foreach (['setFileClass', 'setInfoClass', 'getFileInfo', 'getPathInfo'] as $m) {
        try { $r = (new Info(__FILE__))->$m($cl); echo "$m ok ", $r === null ? '' : get_class($r), "\n"; }
        catch (TypeError|LogicException $e) { echo $e->getMessage(), "\n"; }
    }
    try { echo (new ArrayObject([], 0, $cl))->getIteratorClass(), "\n"; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    $o = new ArrayObject([1]);
    try { $o->setIteratorClass($cl); echo $o->getIteratorClass(), ' ', get_class($o->getIterator()), "\n"; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
}
foreach (['GlobIterator', 'Missing', 'Ar'] as $cl) {
    try { var_dump((new ArrayObject)->__unserialize([0, [], [], $cl])); }
    catch (UnexpectedValueException $e) { echo $e->getMessage(), "\n"; }
}
