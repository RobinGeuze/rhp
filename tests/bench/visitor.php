<?php
// PHP-Parser's node traverser: sub-nodes read by name through dynamic
// properties, visitors called on every node (PHPStan, Psalm, Rector).
abstract class Node {
    public function __construct(public array $attributes = []) {}
    abstract public function getSubNodeNames(): array;
    public function getAttribute(string $k, $default = null) {
        return array_key_exists($k, $this->attributes) ? $this->attributes[$k] : $default;
    }
    public function setAttribute(string $k, $v): void { $this->attributes[$k] = $v; }
}
final class Num extends Node {
    public function __construct(public int $value, array $a = []) { parent::__construct($a); }
    public function getSubNodeNames(): array { return ['value']; }
}
final class Plus extends Node {
    public function __construct(public Node $left, public Node $right, array $a = []) { parent::__construct($a); }
    public function getSubNodeNames(): array { return ['left', 'right']; }
}
final class Block extends Node {
    public function __construct(public array $stmts, public ?Node $cond = null, array $a = []) { parent::__construct($a); }
    public function getSubNodeNames(): array { return ['cond', 'stmts']; }
}
interface Visitor { public function enterNode(Node $n); public function leaveNode(Node $n); }
final class Summing implements Visitor {
    public int $sum = 0;
    public function enterNode(Node $n) { if ($n instanceof Num) { $this->sum += $n->value; } return null; }
    public function leaveNode(Node $n) { return null; }
}
final class Parents implements Visitor {
    private array $stack = [];
    public function enterNode(Node $n) {
        if ($this->stack !== []) { $n->setAttribute('depth', count($this->stack)); }
        $this->stack[] = $n;
        return null;
    }
    public function leaveNode(Node $n) { array_pop($this->stack); return null; }
}
final class Traverser {
    /** @param Visitor[] $visitors */
    public function __construct(private array $visitors) {}
    public function traverseNode(Node $node): void {
        foreach ($node->getSubNodeNames() as $name) {
            $sub = $node->$name;
            if (is_array($sub)) {
                foreach ($sub as $i => $x) { if ($x instanceof Node) { $this->visit($x); } }
            } elseif ($sub instanceof Node) {
                $this->visit($sub);
            }
        }
    }
    private function visit(Node $n): void {
        foreach ($this->visitors as $v) {
            $r = $v->enterNode($n);
            if ($r !== null) { throw new LogicException('replaced'); }
        }
        $this->traverseNode($n);
        foreach ($this->visitors as $v) { $v->leaveNode($n); }
    }
}
function tree(int $d): Node {
    if ($d === 0) { return new Num(1, ['line' => 1]); }
    if ($d % 3 === 0) { return new Block([tree($d - 1), tree($d - 1)], new Num($d)); }
    return new Plus(tree($d - 1), tree($d - 1), ['line' => $d]);
}
$t = 0;
$root = tree(11);
for ($i = 0; $i < 70; $i++) {
    $s = new Summing();
    (new Traverser([$s, new Parents()]))->traverseNode($root);
    $t += $s->sum;
}
echo $t, ' ', $root->left->getAttribute('depth', 'none'), "\n";
