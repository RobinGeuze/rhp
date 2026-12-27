<?php
// More arguments than a call has registers for.
function count_them(...$a)
{
    return count($a) . ' ' . $a[0] . ' ' . $a[count($a) - 1];
}
function add_to_all(&...$a)
{
    foreach ($a as &$v) {
        $v++;
    }
}
class Many
{
    public string $s;
    public function __construct(...$a)
    {
        $this->s = count_them(...$a);
    }
    public function method(&...$a)
    {
        add_to_all(...$a);
        return func_num_args();
    }
    public static function stat(...$a)
    {
        return count_them(...$a);
    }
}
$n = 40000;
$params = range(1, $n);
$all = '';
for ($i = 0; $i < $n; $i++) {
    $all .= '$params[' . $i . '],';
}
$literals = str_repeat('1,', $n - 1) . '2';
$o = new Many(1);
echo eval("return count_them($all);"), "\n";
eval("add_to_all($all);");
echo $params[0], ' ', $params[$n - 1], "\n";
echo eval("return \$o->method($all);"), ' ', $params[0], ' ', $params[$n - 1], "\n";
$f = 'add_to_all';
eval("\$f($all);");
echo $params[0], ' ', $params[$n - 1], "\n";
echo eval("return (new Many($literals))->s;"), "\n";
echo eval("return Many::stat($literals);"), "\n";
echo eval("return max($literals);"), "\n";
echo eval("return count(array_merge([0], ...[[1], [2]]));"), "\n";
