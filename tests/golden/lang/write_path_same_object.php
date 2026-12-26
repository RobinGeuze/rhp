<?php
// A write whose path comes back to an object it started from.
class N
{
    public $parent;
    public $child;
    public $list = [3, 1, 2];
}

function tree(): N
{
    $n = new N;
    $n->child = new N;
    $n->child->parent = $n;
    return $n;
}

$n = tree();
sort($n->child->parent->list);
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
foreach($n->child->parent->list as &$v)$v++;
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
$x=&$n->child->parent->list;$x[]=4;
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
$n->child->parent->list[]=4;
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
unset($n->child->parent->list[0]);
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
$n->child->parent->list[0]+=5;
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
array_push($n->child->parent->child->list,4);
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
preg_match('/a/','a',$n->child->parent->list);
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
$n->child->parent->list=[1];
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
[$n->child->parent->list[5]]=[5];
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);

$n = tree();
$f=function(&$l){$l=[9];};$f($n->child->parent->list);
echo json_encode($n->list), ' ', json_encode($n->child->list), "\n";
unset($n, $x, $v, $f);
