<?php
// The attributes of deprecated internal functions, methods and constants, and an internal constant's extension.
foreach (['E_ALL','E_STRICT','MB_CASE_UPPER','XX','SORT_ASC','PHP_EOL','STDIN','M_PI','CURLOPT_URL','PDO','LOCK_SH','SEEK_SET','INI_ALL'] as $c) { if (!defined($c)) continue; $r = new ReflectionConstant($c); var_dump($c, $r->getExtensionName(), $r->getFileName(), $r->getExtension()); }
foreach (['date_sunset','spl_classes','strftime','spl_object_hash','curl_close','lcg_value'] as $f) { $r = new ReflectionFunction($f); echo $f, "\n"; foreach ($r->getAttributes() as $a) { var_dump($a->getName(), $a->getArguments()); var_dump($a->newInstance()); echo $a; } }
foreach ([['ReflectionMethod','setAccessible'],['ReflectionProperty','setAccessible'],['ReflectionParameter','getClass'],['ReflectionParameter','isArray'],['ReflectionParameter','isCallable'],['ReflectionFunction','isDisabled'],['SplFixedArray','__wakeup'],['ArrayObject','__serialize'],['SplObjectStorage','attach'],['SplFileObject','fgetss'],['SplFileInfo','_bad_state_ex'],['DateTime','__wakeup'],['ReflectionClass','getName'],['SplFileObject','getCurrentLine'],['ArrayIterator','asort']] as [$c,$m]) { if (!method_exists($c,$m)) { echo "no $c::$m\n"; continue; } $r = new ReflectionMethod($c, $m); echo "$c::$m "; var_dump($r->isDeprecated()); foreach ($r->getAttributes() as $a) { var_dump($a->getName(), $a->getArguments()); } }
$c = new ReflectionClassConstant('DateTimeInterface','RFC7231'); var_dump($c->isDeprecated()); foreach ($c->getAttributes() as $a) { var_dump($a->getName(), $a->getArguments()); }
class P { const A = 1; }
class C extends P { #[Override] const A = 2; }
var_dump((new ReflectionClassConstant('C', 'A'))->getAttributes()[0]->newInstance());
foreach (['E_STRICT', 'MB_ONIGURUMA_VERSION', 'SORT_LOCALE_STRING', 'E_ALL'] as $c) {
    var_dump((new ReflectionConstant($c))->isDeprecated());
}
