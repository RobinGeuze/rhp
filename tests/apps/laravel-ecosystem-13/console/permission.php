<?php

// spatie/laravel-permission: grants, gates, scopes, Blade directives, errors.

require __DIR__.'/boot.php';

use App\Models\User;
use Illuminate\Support\Facades\Blade;
use Spatie\Permission\Exceptions\PermissionDoesNotExist;
use Spatie\Permission\Models\Role;

[$admin, $editor, $guest] = User::orderBy('id')->limit(3)->get();
section('can', array_map(fn ($u) => [$u->can('view posts'), $u->can('delete posts'), $u->can('nothing'), $u->hasAnyRole('admin|editor')], [$admin, $editor, $guest]));
$guest->givePermissionTo('delete posts');
$guest->syncRoles('editor');
section('granted', [$guest->getPermissionsViaRoles()->pluck('name'), $guest->getDirectPermissions()->pluck('name'), $guest->fresh()->can('delete posts')]);
section('scopes', [User::role('editor')->pluck('id'), User::permission('delete posts')->pluck('id'), User::withoutRole('editor')->count()]);
Role::findByName('editor')->revokePermissionTo('edit posts');
section('revoked', [$editor->fresh()->can('edit posts'), Role::with('permissions')->get()->toArray()]);
foreach ([fn () => $guest->givePermissionTo('fly'), fn () => $guest->assignRole('nobody')] as $wrong) {
    try {
        $wrong();
    } catch (Throwable $e) {
        section($e::class, $e->getMessage());
    }
}
auth()->login($editor);
section('blade', Blade::render("@role('editor') editor @endrole @hasanyrole('admin|writer') no @else other @endhasanyrole @can('view posts') views @endcan"));
