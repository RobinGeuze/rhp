<?php
// PHP-CS-Fixer's token stream: a SplFixedArray subclass holding Token
// objects, walked by index with small predicates called on every token.
final class Token {
    public function __construct(private ?int $id, private string $content) {}
    public function getId(): ?int { return $this->id; }
    public function getContent(): string { return $this->content; }
    public function isGivenKind($kinds): bool {
        return is_array($kinds) ? in_array($this->id, $kinds, true) : $this->id === $kinds;
    }
    public function isWhitespace(): bool { return $this->id === T_WHITESPACE; }
    public function equals($other): bool {
        if (is_string($other)) { return $this->id === null && $this->content === $other; }
        if (is_array($other)) {
            if ($this->id !== $other[0]) { return false; }
            return !isset($other[1]) || $this->content === $other[1];
        }
        return $this->id === $other->id && $this->content === $other->content;
    }
    public function equalsAny(array $others): bool {
        foreach ($others as $other) { if ($this->equals($other)) { return true; } }
        return false;
    }
}
class Tokens extends SplFixedArray {
    private bool $changed = false;
    public static function fromCode(string $code): self {
        $raw = token_get_all($code);
        $t = new self(count($raw));
        foreach ($raw as $i => $x) {
            $t[$i] = is_array($x) ? new Token($x[0], $x[1]) : new Token(null, $x);
        }
        return $t;
    }
    public function offsetSet($index, $newval): void {
        if (!isset($this[$index]) || !$this[$index]->equals($newval)) { $this->changed = true; }
        parent::offsetSet($index, $newval);
    }
    public function nextMeaningful(int $index): ?int {
        for ($c = $this->count(), ++$index; $index < $c; ++$index) {
            if (!$this[$index]->isWhitespace()) { return $index; }
        }
        return null;
    }
    public function nextOf(int $index, array $kinds): ?int {
        while (true) {
            ++$index;
            if (!isset($this[$index])) { return null; }
            if ($this[$index]->equalsAny($kinds)) { return $index; }
        }
    }
}
$code = "<?php\n" . str_repeat("if (\$a === foo(1, [\$b, 'x'])) { \$c->d = new E(\$f); }\n", 60);
$n = 0;
for ($pass = 0; $pass < 50; $pass++) {
    $tokens = Tokens::fromCode($code);
    foreach ($tokens as $i => $t) { if ($t->isGivenKind([T_NEW, T_IF])) { $n++; } }
    for ($i = 0; $i !== null; $i = $tokens->nextMeaningful($i)) { $n += strlen($tokens[$i]->getContent()); }
    for ($i = 0; $i !== null; $i = $tokens->nextOf($i, ['(', [T_VARIABLE, '$c'], '{'])) { $n++; }
    for ($i = $tokens->count() - 1; $i >= 0; --$i) {
        if ($tokens[$i]->equals([T_VARIABLE, '$f'])) { $tokens[$i] = new Token(T_VARIABLE, '$g'); $n++; }
    }
}
echo $n, "\n";
