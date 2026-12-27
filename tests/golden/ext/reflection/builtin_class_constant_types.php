<?php
// The types of built-in classes' constants, their attributes, and those of
// the classes.
$out = [];
foreach (['core', 'date', 'spl', 'standard', 'reflection', 'dom', 'intl', 'pdo', 'pdo_sqlite', 'phar', 'random', 'sqlite3', 'xmlreader', 'zip'] as $ext) {
    foreach ((new ReflectionExtension($ext))->getClasses() as $class) {
        foreach ($class->getAttributes() as $a) {
            $out[] = "$class->name #[{$a->getName()}] " . json_encode($a->getArguments());
        }
        $by = [];
        foreach ($class->getReflectionConstants() as $c) {
            // The driver's constants of PDO depend on php's build.
            if ($c->class !== $class->name || $c->isEnumCase() || preg_match('/^(PGSQL|MYSQL|DBLIB|ODBC|FB)_/', $c->name)) {
                continue;
            }
            $by[implode(' ', Reflection::getModifierNames($c->getModifiers())) . ' ' . ($c->getType() ?? '-')
                . ($c->isDeprecated() ? ' deprecated' : '')][] = $c->name;
        }
        ksort($by);
        foreach ($by as $kind => $names) {
            sort($names);
            $out[] = "$class->name $kind: " . count($names) . ' ' . md5(implode(' ', $names));
        }
    }
}
sort($out);
echo implode("\n", $out), "\n";
echo new ReflectionClassConstant('DateTimeInterface', 'ATOM'), new ReflectionMethod('SortDirection', 'cases');
class Same extends ArrayObject { const int STD_PROP_LIST = 5; }
class Zone extends DateTimeZone { const int UTC = 5; }
