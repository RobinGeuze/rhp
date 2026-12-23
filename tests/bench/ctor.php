<?php
// Constructors as frameworks write them: promoted, typed and readonly
// properties set for the first time, typed setters, and writes to an
// element of an array property ($this->items[$k] = $v).
final class Point
{
    public function __construct(public int $x, public int $y, private ?string $name = null)
    {
    }

    public function name(): ?string
    {
        return $this->name;
    }
}

final class Token
{
    public function __construct(public readonly int $id, public readonly string $text)
    {
    }
}

final class Node
{
    private int $line;
    private string $kind;
    private array $attributes;

    public function __construct(int $line, string $kind, array $attributes = [])
    {
        $this->line = $line;
        $this->kind = $kind;
        $this->attributes = $attributes;
    }

    public function set(string $key, mixed $value): void
    {
        $this->attributes[$key] = $value;
    }

    public function line(): int
    {
        return $this->line + count($this->attributes);
    }
}

function run(int $n): int
{
    $sum = 0;
    for ($i = 0; $i < $n; ++$i) {
        $p = new Point($i, $i + 1, 'p');
        $t = new Token($i, 'text');
        $node = new Node($i, 'expr');
        $node->set('start', $i);
        $node->set('end', $p->y);
        $node->set('start', $t->id);
        $sum = ($sum + $p->x + $node->line()) & 0xffffff;
    }
    return $sum;
}

echo run(200000), "\n";
