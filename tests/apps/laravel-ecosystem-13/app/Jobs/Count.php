<?php

namespace App\Jobs;

use App\Models\User;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;
use RuntimeException;

/** One unit of work for the queue workers: a model, the database, the cache. */
class Count implements ShouldQueue
{
    use Queueable;

    public int $tries = 2;

    public function __construct(public User $user, public int $n) {}

    public function handle(): void
    {
        if ($this->n % 100 === 0 && $this->attempts() < 2) {
            throw new RuntimeException("job {$this->n} fails once");
        }
        Cache::put('last', ['n' => $this->n, 'text' => view('home')->render()], 60);
        DB::table('counters')->where('name', 'jobs')->increment('value', $this->user->posts()->count());
    }
}
