<?php
// shmop, sysvshm, sysvsem and sysvmsg as far as they go without an id of the
// system, which has few of them: tools/rhp-difftest/tests/sysv.rs does the rest.
function tr(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
foreach (['', 'x', 'aa', "a\0"] as $mode) {
    tr(fn() => shmop_open(1, $mode, 0600, 10));
}
tr(fn() => shmop_open(0, 'c', 0600, 0));
tr(fn() => shmop_open('x', 'c', 0600, 0));
tr(fn() => shm_attach(0, 0));
tr(fn() => shm_attach(0, -1));
tr(fn() => shmop_size(1));
tr(fn() => msg_stat_queue(null));
tr(fn() => sem_acquire());
foreach (['shmop', 'sysvmsg', 'sysvsem', 'sysvshm'] as $e) {
    var_dump(extension_loaded($e));
    $x = new ReflectionExtension($e);
    foreach ($x->getFunctions() as $f) {
        echo $f;
    }
    // (errno values)
    var_dump(array_diff_key($x->getConstants(), ['MSG_ENOMSG' => 1, 'MSG_EAGAIN' => 1]), $x->getINIEntries(), $x->getDependencies());
    foreach ($x->getClasses() as $c) {
        var_dump($c->name, $c->isFinal(), $c->isCloneable(), $c->isInstantiable());
        tr(fn() => $c->newInstance());
        tr(fn() => $c->newInstanceWithoutConstructor());
        tr(fn() => unserialize('O:' . strlen($c->name) . ":\"$c->name\":0:{}"));
    }
}
