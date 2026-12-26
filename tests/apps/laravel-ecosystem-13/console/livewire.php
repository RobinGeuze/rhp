<?php

// Livewire's test helpers: a component driven without HTTP requests.

$_SERVER['TELESCOPE_ENABLED'] = 'false'; // the test requests have random paths
require __DIR__.'/boot.php';

use App\Livewire\Posts;
use Livewire\Livewire;

$test = Livewire::test(Posts::class, ['q' => 'of user 11']);
section('first', [$test->get('q'), $test->get('clicks'), $test->instance()->total()]);
$test->call('add', 3)->call('add');
section('dispatched', $test->effects['dispatches']);
$test->set('q', 'user 7');
section('state', [$test->get('clicks'), $test->get('log')]);
$test->set('title', 'x')->call('save');
section('errors', $test->errors()->toArray());
$test->set('title', 'From the console')->call('save')->dispatch('refresh');
section('html', preg_replace('~wire:(id|snapshot|effects)="[^"]*"~', 'wire:$1', $test->html()));
try {
    $test->set('clicks', 100);
} catch (Throwable $e) {
    section($e::class, $e->getMessage());
}
