<?php

require __DIR__.'/../vendor/autoload.php';
(new Symfony\Component\Dotenv\Dotenv())->bootEnv(__DIR__.'/../.env');
$k = new App\Kernel('prod', false);
$k->boot();
$c = $k->getContainer();
$em = $c->get('doctrine')->getManager();
$db = $em->getConnection();
use App\Entity\{Article, Remark, Tag, Kind};
use Doctrine\DBAL\{ArrayParameterType, ParameterType, LockMode};

class_exists(Article::class);
function section($n, $f)
{
    echo "== $n\n";
    try {
        $r = $f();
        echo json_encode($r, JSON_PRETTY_PRINT | JSON_INVALID_UTF8_SUBSTITUTE | JSON_PARTIAL_OUTPUT_ON_ERROR | JSON_UNESCAPED_UNICODE), "\n";
    } catch (Throwable $e) {
        do {
            echo get_class($e), '(', $e->getCode(), '): ', $e->getMessage(), "\n";
        } while ($e = $e->getPrevious());
    }
}
$new = function ($i) {
    $a = new Article("Art $i é😀");
    $a->body = "b'\\\0$i";
    $a->meta = ['i' => $i, 'f' => 1.0];
    $a->price = "$i.12345";
    $a->ratio = $i / 3;
    $a->live = $i % 2 == 1;
    $a->big = '18446744073709551615';
    $a->at = new DateTimeImmutable("2026-01-0$i 10:00");
    $a->data = "\0\xff$i";
    $a->kind = $i > 2 ? Kind::B : Kind::A;
    $a->remarks->add(new Remark("r1", $a));
    $a->remarks->add(new Remark("r2", $a));
    return $a;
};
section('persist', function () use ($em, $new) {
    $t = new Tag('php');
    foreach (range(1, 5) as $i) {
        $a = $new($i);
        $a->tags->add($t);
        if ($i > 3) {
            $a->tags->add(new Tag("t$i"));
        } $em->persist($a);
    } $em->flush();
    return $a->id;
});
section('find', function () use ($em) {
    $em->clear();
    $a = $em->find(Article::class, 3);
    return [
        $a->title,
        $a->body,
        $a->meta,
        $a->price,
        $a->ratio,
        $a->live,
        $a->big,
        $a->at->format('c'),
        bin2hex(is_resource($a->data) ? stream_get_contents($a->data) : $a->data),
        $a->kind,
        $a->version,
        count($a->remarks),
        $a->tags->map(fn ($t) => $t->name)->toArray(),
    ];
});
section('dql', fn () => [
    $em->createQuery('SELECT a, r FROM App\Entity\Article a JOIN a.remarks r WHERE a.kind = :k AND a.price > :p ORDER BY a.id')->setParameters(new Doctrine\Common\Collections\ArrayCollection([
        new Doctrine\ORM\Query\Parameter('k', Kind::B),
        new Doctrine\ORM\Query\Parameter('p', '3.5'),
    ]))->getArrayResult(),
    $em->createQuery('SELECT AVG(a.ratio), SUM(a.price), MAX(a.at), COUNT(a) FROM App\Entity\Article a')->getSingleResult(),
    $em->createQuery('UPDATE App\Entity\Article a SET a.live = true WHERE a.id < 3')->execute(),
]);
section('paginate', function () use ($em) {
    $p = new Doctrine\ORM\Tools\Pagination\Paginator($em->createQuery('SELECT a, t FROM App\Entity\Article a LEFT JOIN a.tags t ORDER BY a.id')->setFirstResult(1)->setMaxResults(2));
    return [count($p), array_map(fn ($a) => $a->title, iterator_to_array($p))];
});
section('iterate', function () use ($em) {
    $o = [];
    foreach ($em->createQuery('SELECT a FROM App\Entity\Article a ORDER BY a.id')->toIterable() as $a) {
        $o[] = $a->id;
    } return $o;
});
section('update', function () use ($em) {
    $a = $em->find(Article::class, 1);
    $a->title = "x'y";
    $a->remarks->first()->text = 'changed';
    $em->flush();
    return [
        $a->version,
        $em->wrapInTransaction(fn () => $em->find(Article::class, 1, LockMode::PESSIMISTIC_WRITE)?->id),
    ];
});
section('optimistic', function () use ($em) {
    $em->lock($em->find(Article::class, 2), LockMode::OPTIMISTIC, 99);
});
section('dbal', fn () => [
    $db->fetchAllAssociative('SELECT id, title, price, ratio, live, big FROM article WHERE id IN (?) ORDER BY id', [[1, 2, 3]], [ArrayParameterType::INTEGER]),
    $db->fetchAllKeyValue('SELECT id, title FROM article'),
    $db->fetchOne('SELECT ?', [null]),
    $db->executeStatement('UPDATE article SET title = CONCAT(title, ?) WHERE id = ?', ['!', 4], [ParameterType::STRING, ParameterType::INTEGER]),
    $db->insert('tag', ['name' => 'raw']),
    $db->delete('tag', ['name' => 'raw']),
    $db->getServerVersion(),
    get_class($db->getDatabasePlatform()),
    $db->quote("a'\\b"),
]);
section('tx', function () use ($db) {
    $db->beginTransaction();
    $db->executeStatement('DELETE FROM remark');
    $db->beginTransaction();
    $db->executeStatement('INSERT INTO tag VALUES (?)', ['sp']);
    $db->rollBack();
    $n = $db->fetchOne('SELECT COUNT(*) FROM tag');
    $db->rollBack();
    return [
        $n,
        $db->fetchOne('SELECT COUNT(*) FROM remark'),
        $db->transactional(fn ($c) => $c->fetchOne('SELECT 5')),
    ];
});
foreach (['unique' => "INSERT INTO tag VALUES ('php')", 'fk' => 'INSERT INTO remark (text, article_id) VALUES (1, 999)', 'syntax' => 'SELEC', 'table' => 'SELECT * FROM nope', 'col' => 'SELECT nope FROM tag', 'null' => 'INSERT INTO tag VALUES (NULL)', 'long' => "INSERT INTO tag VALUES (REPEAT('x', 99))"] as $n => $q) {
    section("error-$n", fn () => $db->executeStatement($q));
}
section('schema', function () use ($db) {
    $s = $db->createSchemaManager();
    $o = [];
    foreach ($s->introspectTables() as $t) {
        $o[] = (string) $t->getObjectName()->toString() . ': ' . implode(',', array_map(fn ($c) => $c->getObjectName()->toString() . ' ' . get_class($c->getType()) . ' ' . $c->getLength(), $t->getColumns()));
    } sort($o);
    return $o;
});
section('unique-orm', function () use ($em, $new) {
    $a = new Article('Art 5 é😀');
    $a->at = new DateTimeImmutable('2026-01-01');
    $em->persist($a);
    $em->flush();
});
$k = null;
echo "== mysqli driver\n";
$m = Doctrine\DBAL\DriverManager::getConnection([
    'driver' => 'mysqli',
    'host' => '127.0.0.1',
    'port' => 43318,
    'user' => 'rhp_app',
    'password' => 'rhp-app-pw',
    'dbname' => 'rhp_app_sf',
    'charset' => 'utf8mb4',
]);
section('mysqli', fn () => [
    $m->fetchAllAssociative('SELECT * FROM article WHERE id < ? AND title <> ? ORDER BY id', [3, 'q'], [ParameterType::INTEGER, ParameterType::STRING]),
    $m->executeStatement('INSERT INTO article (title, meta, price, ratio, live, big, at, data, kind, version) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1)', [
        'mi',
        '{}',
        '1.5',
        2.5,
        true,
        7,
        '2026-01-01',
        str_repeat("\0z", 9000),
        'a',
    ], [7 => ParameterType::LARGE_OBJECT]),
    $m->lastInsertId(),
    $m->fetchOne('SELECT LENGTH(data) FROM article WHERE title = ?', ['mi']),
    $m->fetchNumeric('SELECT 1, 1.5, NULL, "x"'),
    $m->getServerVersion(),
    $m->quote("a'b"),
]);
section('mysqli-error', fn () => $m->executeQuery('SELECT nope FROM article WHERE id = ?', [1]));
section('mysqli-dup', fn () => $m->insert('tag', ['name' => 'php']));
