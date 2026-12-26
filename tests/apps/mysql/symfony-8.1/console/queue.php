<?php

// Messages through the doctrine transport: sent, handled, failed, shown.
require __DIR__.'/../vendor/autoload.php';
(new Symfony\Component\Dotenv\Dotenv())->bootEnv(__DIR__.'/../.env');
$k = new App\Kernel('prod', false);
$app = new Symfony\Bundle\FrameworkBundle\Console\Application($k);
$app->setAutoExit(false);
$k->boot();
$b = $k->getContainer()->get('messenger.default_bus');
foreach ([new App\Message\Note('m1'), new App\Message\Note('m2', true), new App\Message\Note('m3')] as $m) {
    $b->dispatch($m);
}
foreach (['messenger:stats', 'messenger:consume async --limit=3 --time-limit=3 -v', 'messenger:stats', 'messenger:failed:show', 'messenger:failed:remove 4 --force', 'dbal:run-sql "SELECT id, title FROM article"'] as $c) {
    $o = new Symfony\Component\Console\Output\BufferedOutput();
    echo "\$ $c\n", $app->run(new Symfony\Component\Console\Input\StringInput($c), $o), "\n", $o->fetch();
}
