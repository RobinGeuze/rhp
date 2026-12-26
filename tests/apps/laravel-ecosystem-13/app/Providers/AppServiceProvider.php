<?php

namespace App\Providers;

use App\Actions\Fortify\CreateNewUser;
use Illuminate\Support\Facades\Gate;
use Illuminate\Support\ServiceProvider;
use Laravel\Fortify\Fortify;
use Laravel\Horizon\Horizon;
use Laravel\Telescope\Telescope;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        // The packages publish their migrations; the fixture runs them where
        // they are.
        $this->loadMigrationsFrom([
            base_path('vendor/laravel/sanctum/database/migrations'),
            base_path('vendor/laravel/telescope/database/migrations'),
            base_path('vendor/laravel/fortify/database/migrations'),
        ]);
        Fortify::createUsersUsing(CreateNewUser::class);
        Fortify::loginView(fn () => view('auth.login'));
        Fortify::registerView(fn () => view('auth.register'));
        Fortify::requestPasswordResetLinkView(fn () => view('auth.forgot'));
        Horizon::auth(fn () => true);
        Telescope::auth(fn () => true);
        Gate::before(fn ($user) => $user->hasRole('admin') ? true : null);
    }
}
