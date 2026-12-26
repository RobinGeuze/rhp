<?php
// Which calls of SPL classes are on a trace.
function t($f) { try { echo json_encode($f()), "\n"; } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n", str_replace(__DIR__, '', $e->getTraceAsString()), "\n"; } }
$o = new stdClass;
class S2 extends SplObjectStorage {}
class S3 extends SplObjectStorage { function getHash($o): string { throw new Exception('h'); } }
foreach (['SplObjectStorage', 'S2', 'S3'] as $c) {
t(fn() => (new $c)[$o]);
t(fn() => (new $c)[1]);
t(function() use ($c) { $s = new $c; $s[1] = 1; });
t(function() use ($c, $o) { $s = new $c; $s[$o] = 1; });
t(fn() => isset((new $c)[1]));
t(fn() => isset((new $c)[$o]));
t(function() use ($c) { $s = new $c; unset($s[1]); });
t(function() use ($c, $o) { $s = new $c; unset($s[$o]); });
}
t(fn() => (new SplFixedArray(1))[5]);
t(function() { $s = new SplFixedArray(1); $s[5] = 1; });
t(function() { $s = new SplFixedArray(1); $s[] = 1; });
t(fn() => (new SplDoublyLinkedList)[5]);
t(function() { $s = new SplDoublyLinkedList; $s[5] = 1; });
t(function() { $l = new SplDoublyLinkedList; unset($l[5]); });
t(fn() => isset((new SplDoublyLinkedList)[[]]));
t(fn() => (new SplQueue)->dequeue());
t(fn() => array_map([new SplQueue, 'dequeue'], []) + [(new SplQueue)->pop()]);
t(fn() => call_user_func([new SplQueue, 'dequeue']));
t(fn() => call_user_func([new SplObjectStorage, 'offsetGet'], $o));
t(fn() => (new SplMinHeap)->extract());
t(fn() => (new SplMinHeap)->top());
t(fn() => (new SplPriorityQueue)->extract());
t(fn() => (new SplPriorityQueue)->top());
t(fn() => (new SplDoublyLinkedList)->top());
t(fn() => (new SplDoublyLinkedList)->offsetGet(1));
t(fn() => (new SplDoublyLinkedList)->add(5, 1));
t(fn() => (new SplDoublyLinkedList)->setIteratorMode(99));
t(fn() => (new SplStack)->setIteratorMode(0));
t(fn() => (new SplTempFileObject)->seek(-1));
t(fn() => (new LimitIterator(new ArrayIterator([1,2,3]), 1, 1))->seek(5));
t(fn() => (new CachingIterator(new ArrayIterator([])))[1]);
t(fn() => (new CachingIterator(new ArrayIterator([])))->getCache());
t(fn() => (new AppendIterator)->append(new ArrayObject));
t(fn() => (new MultipleIterator)->attachIterator(new ArrayIterator([]), []));
t(function() { $m = new MultipleIterator(MultipleIterator::MIT_KEYS_ASSOC); $m->attachIterator(new ArrayIterator([1]), 'a'); $m->attachIterator(new ArrayIterator([1]), 'a'); });
t(function() { $m = new MultipleIterator; $m->attachIterator(new ArrayIterator([])); $m->current(); });
t(fn() => (new EmptyIterator)->current());
t(fn() => new RegexIterator(new ArrayIterator([]), '/a/', 9));
t(fn() => (new DirectoryIterator('')));
t(fn() => (new SplFileInfo('/nonexist'))->getSize());
t(fn() => (new SplObjectStorage)->unserialize('x'));
t(fn() => (new ArrayObject)->unserialize('x'));
t(fn() => (new SplDoublyLinkedList)->__unserialize([]));
t(fn() => iterator_to_array(new NoRewindIterator((function() { yield 1; throw new Exception('g'); })())));
t(fn() => iterator_to_array(new AppendIterator));
// enqueue() is push() itself, not a call of it.
class Q extends SplQueue { function push($v): void { echo "push\n"; } function shift(): mixed { echo "shift\n"; } }
$q = new Q; $q->enqueue(1); echo $q->dequeue(), "\n";
