<?php
// The order of php's class table, and what a directive's row shows.
$exts = ['Core', 'date', 'random', 'SPL', 'PDO', 'Phar', 'Reflection', 'dom', 'SimpleXML', 'libxml'];
$skip = ['Time\TimeException', 'Time\Duration']; // (not in every build of rhp yet)
foreach (['Core', 'random', 'SPL', 'Phar', 'Reflection', 'dom'] as $e) {
    echo "$e: ", implode(' ', (new ReflectionExtension($e))->getClassNames()), "\n";
}
echo implode(' ', array_keys((new ReflectionExtension('Phar'))->getClasses())), "\n";
class_alias('ArrayObject', 'AO2');
class U {}
foreach (['classes', 'interfaces', 'traits'] as $k) {
    $names = array_filter(('get_declared_' . $k)(), function ($c) use ($exts, $skip) {
        $r = new ReflectionClass($c);
        return $r->isUserDefined() || in_array($r->getExtensionName(), $exts, true) && !in_array($c, $skip, true);
    });
    // (Which extension comes first depends on which ones php loads as shared modules.)
    $by = [];
    foreach ($names as $c) $by[(new ReflectionClass($c))->getExtensionName() ?: 'user'][] = $c;
    ksort($by);
    foreach ($by as $e => $list) echo "$k of $e: ", implode(' ', $list), "\n";
}
function show($name) {
    preg_match_all('/    Entry \[ (.*) \]\n((?:      .*\n)*)/', (string) new ReflectionExtension($name), $m, PREG_SET_ORDER);
    foreach ($m as [, $entry, $rows]) echo $entry, ' ', trim(preg_replace('/\s+/', ' ', $rows)), "\n";
}
ini_set('pcre.jit', ini_get('pcre.jit'));
ini_set('date.default_latitude', '12');
ini_set('date.sunrise_zenith', '12');
ini_restore('date.sunrise_zenith');
show('pcre'); show('date');
echo implode(' ', array_keys((new ReflectionExtension('date'))->getINIEntries())), "\n";
ini_get_all('pcre');
show('date');
echo implode(' ', array_keys((new ReflectionExtension('date'))->getINIEntries())), "\n";
