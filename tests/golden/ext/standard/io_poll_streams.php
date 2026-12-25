<?php
// Io\Poll over php's streams: casts, buffered data, the close hook, flags.
use Io\Poll\{Backend, Context, Event};
set_error_handler(function ($no, $message) {
    echo "Warning: $message\n";
});

function attempt(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        do {
            echo get_class($e), ': ', $e->getMessage(), ' (', $e->getCode(), ")\n";
        } while ($e = $e->getPrevious());
    }
}

function show(array $watchers): void
{
    foreach ($watchers as $w) {
        echo json_encode($w->getData()), ' ', implode('|', array_column($w->getTriggeredEvents(), 'name')), '; ';
    }
    echo count($watchers), "\n";
}

function pair(): array
{
    return stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0);
}

class Wrapped
{
    public $context;
    public static $inner;
    function stream_open(...$args) { return true; }
    function stream_cast($as) { echo "cast $as\n"; return self::$inner; }
    function stream_read($n) { return "abcdef\n"; }
    function stream_eof() { return false; }
    function stream_close() { echo "closed\n"; }
}
stream_wrapper_register('wrapped', 'Wrapped');

class Noisy
{
    function __construct(public string $name) {}
    function __destruct() { echo "destroyed {$this->name}\n"; }
}

$now = Time\Duration::fromSeconds(0);
$c = new Context(Backend::Poll);

echo "-- a user stream is watched by the stream its cast returns\n";
[$r, $w] = pair();
Wrapped::$inner = $r;
$u = fopen('wrapped://x', 'r');
$h = new StreamPollHandle($u);
$user = $c->add($h, [Event::Read], 'user');
show($c->wait($now));
attempt(fn() => $c->add(new StreamPollHandle($r), [Event::Read]));
fwrite($w, 'x');
show($c->wait($now));
foreach ([false, $u, 5, fopen('php://memory', 'r')] as Wrapped::$inner) {
    attempt(fn() => (new Context(Backend::Poll))->add($h, [Event::Read]));
}

echo "-- data in php's buffer counts as readable, one-shot\n";
$one = $c->add(new StreamPollHandle($w), [Event::Read, Event::OneShot], new Noisy('one'));
fwrite($r, "12345\n67");
echo fgets($w);
show($c->wait());
show($c->wait($now));
$one->modifyEvents([Event::Read]);
show($c->wait($now));
$one->modifyData(new Noisy('two'));
unset($one);
echo "closing\n";
fclose($w);
echo "after closing\n";
// (left in place, it would be looked at again when its number is reused)
$user->remove();
fclose($r);
unset($u, $h, $user);

echo "-- what has a descriptor\n";
foreach (['php://temp' => 'w+', 'data:text/plain,abc' => 'r', __FILE__ => 'r', '/dev/null' => 'r', 'php://memory' => 'r', 'php://output' => 'w'] as $name => $mode) {
    $s = fopen($name, $mode);
    echo basename($name), ": ";
    try {
        $c->add(new StreamPollHandle($s), [Event::Read]);
        echo "added\n";
    } catch (Io\Poll\InvalidHandleException $e) {
        echo $e->getMessage(), "\n";
    }
    fclose($s);
}
$quiet = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Exception]]);
$m = fopen('php://memory', 'r', false, $quiet);
attempt(fn() => $c->add(new StreamPollHandle($m), [Event::Read]));

echo "-- filtered reads\n";
[$r, $w] = pair();
stream_set_blocking($r, false);
stream_filter_append($r, 'string.toupper', STREAM_FILTER_READ);
$filtered = $c->add(new StreamPollHandle($r), [Event::Read], 'filtered');
fwrite($w, "abc\ndef");
show($c->wait($now));
echo fgets($r);
show($c->wait($now));
echo fread($r, 100), "\n";
show($c->wait($now));

echo "-- many descriptors, a few at a time\n";
$many = new Context(Backend::Poll);
$pairs = [];
for ($i = 0; $i < 12; $i++) {
    $pairs[$i] = pair();
    $many->add(new StreamPollHandle($pairs[$i][0]), $i % 3 ? [Event::Read, Event::Write] : [Event::Read], $i);
    fwrite($pairs[$i][1], 'x');
}
show($many->wait($now));
show($many->wait($now, 5));
fclose($pairs[4][0]);
show($many->wait($now));

echo "-- lifetimes\n";
unset($c);
var_dump($filtered->isActive());
$c = new Context(Backend::Poll);
$c->add(new StreamPollHandle(pair()[0]), [Event::Read], 'peer gone');
echo count($c->wait()), "\n";
$c->add(new StreamPollHandle(pair()[1]), [Event::Read], [$c, new Noisy('cycle')]);
unset($c);
echo "collecting\n";
var_dump(gc_collect_cycles() > 0);
echo "end\n";

echo "-- closing: the flush, the watchers one by one, the close\n";
class Written extends Wrapped
{
    function stream_cast($as) { return self::$inner; }
    function stream_write($data) { return strlen($data); }
    function stream_flush() { echo "flushed\n"; return true; }
}
class Watching extends Noisy
{
    function __construct(string $name, public $stream) { parent::__construct($name); }
    function __destruct() { parent::__destruct(); echo gettype($this->stream), "\n"; throw new Exception($this->name); }
}
stream_wrapper_register('written', 'Written');
[Wrapped::$inner, $w] = pair();
$u = fopen('written://x', 'r+');
$h = new StreamPollHandle($u);
[$a, $b] = [new Context(Backend::Poll), new Context(Backend::Poll)];
$first = $a->add($h, [Event::Read]);
$second = $b->add($h, [Event::Read]);
$second->modifyData(new Watching('second', $u));
$first->modifyData(new Watching('first', $u));
unset($first, $second);
fwrite($u, 'x');
attempt(fn() => fclose($u));
echo "after closing\n";
