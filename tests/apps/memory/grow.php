<?php

// What a long process does again and again, one row per kind of work
// (memory.py runs each under php and under rhp and compares the growth).
//
//     php -n grow.php list
//     php -n grow.php ROW ROUNDS      prints the growth of the process, in KB

$tmp = sys_get_temp_dir().'/rhp-grow-'.getmypid();

$rows = [
    // Files and streams.
    'stream-context' => function () {
        $c = stream_context_create(['http' => ['header' => str_repeat('x', 1000)]]);
        stream_context_set_params($c, ['notification' => function () use (&$c) {}]);
        fclose(fopen('php://memory', 'r', false, $c));
        stream_context_set_params($c, ['notification' => 'strlen']);
    },
    'memory-stream' => function () {
        $f = fopen('php://memory', 'w+');
        fwrite($f, str_repeat('x', 1000));
        fclose($f);
    },
    'stream-not-closed' => function () {
        $f = fopen('php://memory', 'w+');
        fwrite($f, str_repeat('x', 1000));
    },
    'file' => function () use ($tmp) {
        file_put_contents($tmp, 'x');
        file_get_contents($tmp);
    },
    'stream-filter' => function () {
        $f = fopen('php://memory', 'w+');
        stream_filter_append($f, 'zlib.deflate', STREAM_FILTER_WRITE);
        fwrite($f, 'abc');
        fclose($f);
    },
    'socket-pair' => function () {
        $p = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0);
        fwrite($p[0], 'x');
        fread($p[1], 1);
    },
    'process' => function (int $i) {
        if ($i % 200 === 0) {
            $p = proc_open(['true'], [1 => ['pipe', 'w']], $pipes);
            fclose($pipes[1]);
            proc_close($p);
        }
    },
    'zip' => function (int $i) use ($tmp) {
        if ($i % 50 === 0) {
            @unlink($tmp);
            $z = new ZipArchive;
            $z->open($tmp, ZipArchive::CREATE);
            $z->addFromString('a', str_repeat('b', 9999));
            $z->close();
        }
    },
    // The engine: cycles, closures, generators, fibers, code made at run time.
    'cycle' => function () {
        $a = new stdClass;
        $a->a = $a;
        $a->d = str_repeat('x', 1000);
    },
    'closure-cycle' => function () {
        $a = new class {
            public $f;

            public function init()
            {
                $this->f = function () {
                    return $this;
                };
            }
        };
        $a->init();
    },
    'generator' => function () {
        $g = (function () {
            yield 1;
            yield 2;
        })();
        $g->current();
    },
    'fiber' => function () {
        $f = new Fiber(function () {
            Fiber::suspend(1);
        });
        $f->start();
    },
    'exception' => function () {
        try {
            throw new Exception(str_repeat('x', 1000), 0, new Exception('p'));
        } catch (Exception) {
        }
    },
    'eval' => function (int $i) {
        eval("\$x = $i + 1;");
    },
    'autoloader' => function () {
        $f = function ($c) {};
        spl_autoload_register($f);
        spl_autoload_unregister($f);
    },
    'weak-map' => function () {
        static $w = new WeakMap;
        $o = new stdClass;
        $w[$o] = str_repeat('x', 500);
    },
    'reflection' => function () {
        foreach ((new ReflectionClass('ArrayObject'))->getMethods() as $m) {
            $m->getParameters();
        }
    },
    // Libraries that keep caches or objects of their own.
    'pdo' => function () {
        $p = new PDO('sqlite::memory:');
        $p->exec('create table a(b)');
        $p->prepare('insert into a values(?)')->execute([str_repeat('x', 500)]);
        $p->query('select * from a')->fetchAll();
    },
    'dom' => function () {
        $d = new DOMDocument;
        $d->loadXML('<a><b>x</b></a>');
        (new DOMXPath($d))->query('//b')->item(0)->textContent;
    },
    'simplexml' => function () {
        (string) simplexml_load_string('<a><b c="1">x</b></a>')->b['c'];
    },
    'xmlreader' => function () {
        $x = XMLReader::fromString('<a><b/></a>');
        while ($x->read());
    },
    'preg-new-pattern' => function (int $i) {
        preg_match("/a$i(b)/", "a{$i}b", $m);
    },
    'curl' => function () {
        $c = curl_init('http://127.0.0.1:1/');
        curl_setopt($c, CURLOPT_RETURNTRANSFER, true);
        curl_exec($c);
    },
    'gd' => function () {
        $i = imagecreatetruecolor(50, 50);
        ob_start();
        imagepng($i);
        ob_end_clean();
    },
    'date' => function () {
        (new DateTimeImmutable('2026-01-01 +1 day', new DateTimeZone('Europe/Amsterdam')))->format('c');
    },
    'intl' => function () {
        (new NumberFormatter('nl_NL', NumberFormatter::CURRENCY))->formatCurrency(1.5, 'EUR');
        (new Collator('de'))->compare('a', 'b');
    },
    'openssl' => function () {
        openssl_encrypt('abc', 'aes-256-gcm', str_repeat('k', 32), 0, str_repeat('i', 12), $tag);
        hash_hmac('sha256', 'a', 'b');
    },
    'json' => function () {
        json_decode(json_encode(['a' => range(1, 50)]), true);
    },
    'serialize' => function () {
        unserialize(serialize(new ArrayObject(range(1, 50))));
    },
    'charsets' => function () {
        mb_convert_encoding('é', 'ISO-8859-1', 'UTF-8');
        iconv('UTF-8', 'ASCII//TRANSLIT', 'é');
    },
];

if ($argv[1] === 'list') {
    exit(implode("\n", array_keys($rows))."\n");
}

/** The process's memory in KB, as the system counts it (php does not count
 * what libraries allocate). */
function rss(): int
{
    return (int) shell_exec('ps -o rss= -p '.getmypid());
}

$work = $rows[$argv[1]];
$rounds = (int) $argv[2];
// Caches and pools fill up first.
for ($i = 0; $i < $rounds / 5; $i++) {
    $work($i);
}
gc_collect_cycles();
$before = rss();
for (; $i < $rounds * 6 / 5; $i++) {
    $work($i);
}
gc_collect_cycles();
echo rss() - $before, "\n";
@unlink($tmp);
