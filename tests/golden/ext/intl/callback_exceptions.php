<?php
// UConverter::convert() goes on after a callback threw, without calling back
// again: ICU's error becomes the exception, the callback's its previous.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
class N {}
class C extends UConverter
{
    public $act;

    public function toUCallback($reason, $source, $units, &$error): string|int|array|null
    {
        echo "callback $reason\n";
        return $reason < 3 ? ($this->act)($this) : null;
    }
}
foreach ([false, true] as $exceptions) {
    ini_set('intl.use_exceptions', $exceptions);
    foreach ([
        fn($c) => throw new Exception('mine'),
        fn($c) => (string) $c->setSourceEncoding('latin1'),
        fn($c) => (string) $c->__construct('utf-8', 'latin1'),
        fn($c) => 'ok',
    ] as $act) {
        $c = new C('utf-16be', 'utf-8');
        $c->act = $act;
        try {
            var_dump($c->convert("a\xffb\xffc"));
        } catch (Throwable $e) {
            for (; $e; $e = $e->getPrevious()) {
                echo get_class($e), ': ', $e->getMessage(), "\n";
            }
        }
        echo $c->getErrorCode(), ' ', $c->getErrorMessage(), "\n";
    }
}
ini_set('intl.use_exceptions', false);
// An object for a {0,number} argument is converted with php's warning.
var_dump(MessageFormatter::formatMessage('en', '{0,number}', [new N()]));
