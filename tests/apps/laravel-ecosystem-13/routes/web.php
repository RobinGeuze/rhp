<?php

use App\Exports\PostsExport;
use App\Jobs\Count;
use App\Models\Post;
use App\Models\User;
use Barryvdh\DomPDF\Facade\Pdf;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Route;
use Maatwebsite\Excel\Facades\Excel;

// The fixture routes: one per package, deterministic but for what the
// corpus masks.

Route::view('/', 'home');
Route::view('/posts', 'posts');
Route::view('/home', 'home')->middleware('auth')->name('home');

// Uncompressed, so that its objects can be compared.
Route::get('/pdf', fn () => response(
    Pdf::loadView('invoice', ['posts' => Post::orderBy('id')->limit(40)->get()])->output(['compress' => 0]),
    200, ['Content-Type' => 'application/pdf'],
));

Route::get('/csv', fn () => Excel::download(new PostsExport, 'posts.csv'));

// The parts of the workbook, as the zip holds the time.
Route::get('/xlsx', function () {
    $file = tempnam(sys_get_temp_dir(), 'x');
    file_put_contents($file, Excel::raw(new PostsExport, \Maatwebsite\Excel\Excel::XLSX));
    $zip = new ZipArchive;
    $zip->open($file);
    $out = '';
    for ($i = 0; $i < $zip->numFiles; $i++) {
        $out .= '== '.$zip->getNameIndex($i)."\n".$zip->getFromIndex($i)."\n";
    }
    unlink($file);

    return response($out, 200, ['Content-Type' => 'text/plain']);
});

Route::get('/roles', function () {
    $may = fn (User $u) => ['roles' => $u->getRoleNames(), 'may' => $u->getAllPermissions()->pluck('name'), 'delete' => $u->can('delete posts')];

    return response()->json(User::with('roles', 'permissions')->orderBy('id')->limit(3)->get()->mapWithKeys(fn ($u) => [$u->name => $may($u)]));
});

Route::get('/edit', fn () => 'editing')->middleware(['auth', 'permission:edit posts']);

Route::get('/token', fn () => User::find(2)->createToken('fixture', ['posts:read'])->plainTextToken);

Route::get('/dispatch', function (Request $request) {
    foreach (User::orderBy('id')->limit(3)->get() as $user) {
        Count::dispatch($user, $user->id)->onQueue('default');
    }

    return 'queued';
});
