<?php
ob_start(fn($out) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $out));
enum E: int {
    case A = 1;
    public function __debugInfo(): array { return ['x' => 1, 'self' => $this]; }
}
enum N {
    case A;
    public function __debugInfo() { return null; }
}
// (evaluated: the compiler warns about a private one)
eval('enum P { case A; private function __debugInfo() { return [$this->name]; } }');
eval('class O { private function __debugInfo() { return ["private" => true]; } }');
var_dump(E::A, [E::A]);
var_export(E::A);
echo "\n", json_encode(E::A), "\n";
var_dump(P::A, N::A);
var_dump(new O);
