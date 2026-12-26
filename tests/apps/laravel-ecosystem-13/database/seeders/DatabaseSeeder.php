<?php

namespace Database\Seeders;

use App\Models\Post;
use App\Models\User;
use Illuminate\Database\Seeder;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Spatie\Permission\Models\Permission;
use Spatie\Permission\Models\Role;

/** Fixed data: no clock, no random values. */
class DatabaseSeeder extends Seeder
{
    public function run(): void
    {
        Carbon::setTestNow('2026-01-01 12:00:00');
        foreach (['view posts', 'edit posts', 'delete posts'] as $name) {
            Permission::create(['name' => $name]);
        }
        Role::create(['name' => 'admin'])->givePermissionTo(Permission::all());
        Role::create(['name' => 'editor'])->givePermissionTo(['view posts', 'edit posts']);
        for ($i = 1; $i <= 25; $i++) {
            $user = User::create(['name' => "User $i", 'email' => "u$i@example.com", 'password' => 'secret123']);
            if ($i <= 2) {
                $user->assignRole($i === 1 ? 'admin' : 'editor');
            }
            for ($p = 1; $p <= $i % 4; $p++) {
                Post::create([
                    'user_id' => $i, 'title' => "Post $p of user $i", 'body' => "<p>Text é & \"$p\"</p>",
                    'status' => ['draft', 'review', 'published'][($i + $p) % 3], 'price' => $i * 1.255 + $p,
                    'published_at' => Carbon::parse('2026-01-01')->addDays($i), 'meta' => ['tags' => ["t$p", 'x']],
                ]);
            }
        }
        DB::table('counters')->insert(['name' => 'jobs']);
    }
}
