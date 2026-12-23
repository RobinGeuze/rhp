<?php
// Growing a string in a property or an array element (printers, dumpers),
// and a lexer matching at an offset of a long subject.
final class Printer {
    private string $out = '';
    public array $parts = ['head' => ''];
    public function add(string $s): void { $this->out .= $s; $this->parts['head'] .= '.'; }
    public function get(): string { return $this->out; }
}
$t = 0;
$p = new Printer();
for ($i = 0; $i < 90000; $i++) { $p->add("ab {$i};\n"); }
$s = $p->get();
$t += strlen($s) + strlen($p->parts['head']);
$s = substr($s, 0, 30000);
$pos = 0;
$len = strlen($s);
while ($pos < $len) {
    if (preg_match('~\G(?:(\s+)|(\w+)|(;))~Au', $s, $m, 0, $pos) !== 1) { break; }
    $pos += strlen($m[0]);
    $t += count($m) + (str_starts_with($s, 'ab') ? 1 : 0) + ord($s[$pos - 1]);
}
echo $t, "\n";
