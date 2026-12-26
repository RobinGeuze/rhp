<?php
// __debugInfo() on a backed enum, and one that throws.
enum E: string {
    case A = 'a';
    function __debugInfo(): array { return ['n' => $this->name]; }
}
enum N: int {
    case One = 1;
}
print_r(E::A); echo "\n"; print_r([E::A, N::One]); var_dump(E::A);
class T { function __debugInfo(): array { throw new Exception('q'); } }
try { ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s)); var_dump(new T); } catch (Exception $e) { echo "caught"; }
