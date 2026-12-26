<?php
// The conversion of a constructor's argument declares a class whose early
// binding fails, which empties what the engine remembers of classes.
spl_autoload_register(function ($n) { eval("class $n extends Known {}"); });
class Known { public function mk(): Known { return $this; } }
class Arg
{
    public function __construct(public $i) {}
    public function __toString(): string
    {
        $i = $this->i;
        eval("class Late$i extends Known { public function mk(): Ret$i { return new Ret$i; } }");
        return "s$i";
    }
}
class C
{
    public function __construct(string $s)
    {
        echo "ctor $s\n";
        if ($s !== 's0') {
            throw new Exception("no $s");
        }
    }
    public function __destruct() { echo "dtor\n"; }
}
for ($i = 0; $i < 6; $i++) {
    try {
        $c = new C(new Arg($i));
        unset($c);
    } catch (Exception $e) {
        echo $e->getMessage(), "\n";
    }
    unset($e);
}
for ($i = 6; $i < 9; $i++) {
    try {
        $c = new C(...[new Arg($i)]);
        unset($c);
    } catch (Exception $e) {
        echo $e->getMessage(), "\n";
    }
    unset($e);
}
