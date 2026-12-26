<?php

namespace App\Providers;

use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    /**
     * Register any application services.
     */
    public function register(): void
    {
        //
    }

    /**
     * Bootstrap any application services.
     */
    public function boot(): void
    {
        \Illuminate\Support\Str::createRandomStringsUsing(fn ($n) => str_repeat('r', $n));
        config(['cache.stores.database.lock_lottery' => [0, 100], 'session.lottery' => [0, 100]]);
        \Illuminate\Support\Facades\Route::middleware('web')->group(base_path('routes/shop.php'));
    }
}
