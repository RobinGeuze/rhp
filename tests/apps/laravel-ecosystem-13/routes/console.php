<?php

use App\Jobs\Count;
use App\Models\User;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\Schedule;

Artisan::command('fixture:dispatch {count}', function (int $count) {
    $users = User::orderBy('id')->limit(10)->get();
    for ($i = 1; $i <= $count; $i++) {
        Count::dispatch($users[$i % 10], $i);
    }
    $this->info("$count jobs queued");
})->purpose('Queue jobs for the workers');

Schedule::command('telescope:prune')->daily();
Schedule::command('horizon:snapshot')->everyFiveMinutes();
