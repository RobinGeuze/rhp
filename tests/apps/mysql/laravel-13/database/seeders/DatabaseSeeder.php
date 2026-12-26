<?php

namespace Database\Seeders;

use App\Models\User;
use Illuminate\Database\Seeder;
use Illuminate\Support\Facades\DB;

class DatabaseSeeder extends Seeder
{
    public function run(): void
    {
        \Carbon\Carbon::setTestNow('2026-01-01 12:00:00');
        foreach (range(1, 25) as $i) {
            DB::table('users')->insert([
                'name' => "User $i",
                'email' => "u$i@example.com",
                'password' => 'x',
                'created_at' => now(),
                'updated_at' => now(),
            ]);
        }
        foreach (range(1, 12) as $i) {
            $id = DB::table('posts')->insertGetId([
                'title' => "Post $i é😀",
                'meta' => json_encode(['n' => $i, 'tags' => ['a', "t$i"]]),
                'published' => $i % 2,
                'at' => "2026-01-0".($i % 9 + 1)." 10:00:00.123",
                'price' => $i * 1.255,
                'ratio' => $i / 7,
                'small' => $i / 3,
                'big' => '18446744073709551615',
                'neg' => -$i,
                'raw' => "\0\xff'\\$i",
                'y' => 2026,
                'tm' => '-12:34:56.78',
                'kind' => 'bc',
                'flags' => 'x,y',
                'code' => 'ab',
                'created_at' => now(),
                'updated_at' => now(),
            ]);
            foreach (range(1, $i % 4) as $c) {
                DB::table('comments')->insert([
                    'post_id' => $id,
                    'body' => "c$c of $i",
                    'created_at' => now(),
                    'updated_at' => now(),
                ]);
            }
        }
    }
}
