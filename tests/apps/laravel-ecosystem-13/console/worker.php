<?php

// A queue worker that runs 500 jobs in one process, five of which fail once
// and are retried. How its memory grows is checked by memory.py.

$_SERVER['TELESCOPE_ENABLED'] = 'false'; // it would record each job
require __DIR__.'/boot.php';

use Illuminate\Queue\Events\JobExceptionOccurred;
use Illuminate\Queue\Events\JobProcessed;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Event;

$jobs = (int) ($argv[1] ?? 500);
Artisan::call('fixture:dispatch', ['count' => $jobs]);
section('queued', DB::table('jobs')->count());

$done = 0;
Event::listen(JobProcessed::class, function () use (&$done) {
    $done++;
    // The process's size in KB, for memory.py, which asks for it.
    if ($done % 100 === 0 && ($to = getenv('RHP_MEMORY_LOG'))) {
        gc_collect_cycles();
        file_put_contents($to, "$done ".(int) shell_exec('ps -o rss= -p '.getmypid())."\n", FILE_APPEND);
    }
});
Event::listen(JobExceptionOccurred::class, fn ($e) => section('failed', $e->exception->getMessage()));
$code = Artisan::call('queue:work', ['--stop-when-empty' => true, '--sleep' => 0, '--memory' => 1024]);
section('worked', [$code, $done, DB::table('jobs')->count(), DB::table('failed_jobs')->count(), DB::table('counters')->value('value')]);
