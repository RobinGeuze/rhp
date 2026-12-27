<?php
// Nodes point into a libtidy document that the tidy object owns.
class Throws { function __toString(): string { throw new Exception('thrown'); } }
$html = str_repeat('<div class=a><p>x <b>y</i></p><!-- c -->', 50);
for ($i = 0; $i < 50; $i++) {
    $t = new tidy;
    $t->parseString($html);
    $body = $t->body();
    $deep = $body->child[0]->child[0];
    $parent = $deep->getParent();
    if ($i % 2) {
        unset($t); // the nodes keep the document
        (string) $deep->getParent()?->getNextSibling()?->name;
    } else {
        $t->parseString('new'); // the nodes are of the old document
        $t->cleanRepair();
    }
    unset($body);
    foreach (['hasChildren', 'hasSiblings', 'isHtml', 'getParent', '__toString'] as $method) {
        foreach ([$deep, $parent] as $node) {
            try {
                $node->$method();
            } catch (Error $e) { // of a document that is gone
            }
        }
    }
    unset($node, $parent, $deep);
    try {
        tidy_parse_string($html, ['wrap' => 10, 'alt-text' => new Throws]);
    } catch (Exception $e) {
    }
    try {
        new tidy('data:text/html,<p>a', ['nosuch' => 1, 'indent' => new Throws]);
    } catch (Throwable $e) {
    }
}
ob_start('ob_tidyhandler');
echo $html;
ob_end_clean();
echo "ok\n";
