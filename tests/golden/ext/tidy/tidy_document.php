<?php
// A document's nodes, configuration and life; libtidy's own messages are only
// counted.
set_error_handler(function (int $no, string $message): bool {
    echo "[$no] $message\n";
    return true;
});
function tr(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        do {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        } while ($e = $e->getPrevious());
    }
}
class Text { function __toString(): string { return 'yes'; } }
class Throws { function __toString(): string { throw new Exception('thrown'); } }

$html = '<html><head><title>x</title></head><body class=a><p>Hi <b>there</b><!-- c --></p><?php echo 1 ?><% asp %><# jste #></body></html>';
$body = ['show-body-only' => true, 'tidy-mark' => false];

echo "-- configuration\n";
foreach ([
    ['indent' => true], ['indent' => 'auto'], ['indent' => 'bogus'], ['wrap' => '1e3'], ['wrap' => new Text], ['wrap' => new Throws],
    ['alt-text' => new Throws], ['alt-text' => null], ['doctype' => "a\0b"], ['nope' => 1], ["indent\0x" => true],
    [1], ['nope' => 1, 'nope2' => 2], ['output-xml' => new Text], ['new-blocklevel-tags' => 'foo'], '', false,
] as $i => $config) {
    echo "$i: ";
    tr(fn() => tidy_repair_string('<p>a <i>b', is_array($config) ? $config + $body : $config) !== false);
    tr(function () use ($config, $html) {
        $t = new tidy;
        return [$t->parseString($html, $config), $t->getOpt('wrap'), $t->getOpt('indent'), $t->getOpt('doctype')];
    });
}
echo "-- encodings\n";
foreach (['utf8', 'UTF8', 'latin1', 'raw', 'bogus', '', "utf8\0x", null] as $encoding) {
    tr(fn() => bin2hex((string) tidy_repair_string("<p>\xe9\u{e9}", $body, $encoding)));
}
echo "-- not parsed\n";
$t = new tidy;
foreach (['getHtmlVer', 'isXml', 'isXhtml', 'diagnose', 'cleanRepair', 'root', 'body', 'getStatus'] as $method) {
    tr(fn() => $t->$method());
}
tr(fn() => tidy_get_error_buffer($t));
tr(fn() => tidy_get_output($t));

echo "-- nodes\n";
$t->parseString($html, $body);
$walk = function (tidyNode $n, int $depth = 0) use (&$walk): void {
    echo str_repeat(' ', $depth), json_encode([$n->name, $n->type, $n->id, $n->line, $n->column, $n->proprietary, $n->attribute]), ' ',
        (int) $n->isHtml(), (int) $n->isText(), (int) $n->isComment(), (int) $n->isPhp(), (int) $n->isAsp(), (int) $n->isJste(),
        (int) $n->hasChildren(), (int) $n->hasSiblings(), ' ', $n->getParent()?->name ?? '-', ' ', $n->getPreviousSibling()?->name ?? '-', ' ',
        $n->getNextSibling()?->name ?? '-', "\n";
    foreach ($n->child ?? [] as $c) {
        $walk($c, $depth + 1);
    }
};
$root = $t->root();
$walk($root);
var_dump($t->body()->child[0], (string) $t->head());
tr(fn() => $root->name = 'x');
tr(function () use ($root) { unset($root->child); });
var_dump($t == new tidy, $root == $root, $t->root() == $t->root());

echo "-- the document changes below its nodes\n";
$t->parseString('new', $body);
tr(fn() => $root->hasChildren());
tr(fn() => (string) $root);
tr(fn() => $t->cleanRepair());
var_dump((string) $t, (int) $t, (float) $t, (bool) $t, (int) $t->root());
$node = $t->body();
unset($t);
tr(fn() => (string) $node);

echo "-- objects\n";
$t = tidy_parse_string('a');
tr(fn() => clone $t);
tr(fn() => clone $node);
tr(fn() => serialize($t));
tr(fn() => serialize($node));
tr(fn() => unserialize('O:4:"tidy":0:{}'));
tr(fn() => new tidyNode);
tr(fn() => $t->getOpt('zz'));
tr(fn() => $t->getOptDoc('zz'));
tr(fn() => $t->parseString([]));
tr(fn() => tidy_parse_file("a\0b"));
tr(fn() => new tidy("a\0b"));
tr(fn() => tidy_parse_file('data:text/html,<b>x', ['show-body-only' => true])->cleanRepair());
var_dump(tidy_error_count($t), tidy_warning_count($t) > 0, tidy_access_count($t), tidy_config_count($t));

echo "-- deep\n";
$deep = tidy_parse_string(str_repeat('<div>', 2000) . 'x', ['drop-empty-elements' => false]);
$n = $deep->body();
for ($depth = 0; $n->child; $depth++) {
    $n = $n->child[0];
}
var_dump($depth, trim($n->value));

echo "-- output handler\n";
ob_start();
ob_start('ob_tidyhandler');
echo '<p>handled <b>text';
ob_end_flush();
var_dump(str_contains(ob_get_clean(), '<p>handled <b>text</b></p>'));
