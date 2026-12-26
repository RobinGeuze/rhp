<?php

// Routes that use the database (tests/apps/mysql/laravel-13/requests.toml).

use App\Models\{Comment, Post};
use Illuminate\Http\Request;
use Illuminate\Support\Facades\{Cache, DB, Route};

Route::prefix('shop')->group(function () {
    Route::get('/posts', fn () => Post::live()->select(['id', 'title', 'price', 'at', 'meta'])->withCount('comments')->orderBy('id')->paginate(4));
    Route::get('/cursor', fn () => Post::orderBy('id')->cursorPaginate(5, ['id', 'title']));
    // Route model binding (404 for a missing one), eager loading, casts.
    Route::get('/posts/{post}', fn (Post $post) => $post->load('comments')->makeHidden('raw'));
    Route::post('/posts', function (Request $r) {
        $data = $r->validate([
            'title' => 'required|string|max:60|unique:posts',
            'price' => 'required|numeric|min:0',
            'meta' => 'array',
        ]);
        return response()->json(Post::create($data + ['published' => true])->fresh()->makeHidden('raw'), 201);
    });
    Route::post('/posts/{post}/comments', function (Request $r, Post $post) {
        $post->comments()->create($r->validate(['body' => 'required']));
        return back()->with('note', 'added');
    });
    Route::delete('/posts/{post}', function (Post $post) {
        $post->delete();
        return ['live' => Post::count(), 'all' => Post::withTrashed()->count()];
    });
    // The session is a row of `sessions`.
    Route::get('/visits', function (Request $r) {
        $r->session()->increment('visits');
        return ['visits' => $r->session()->get('visits'), 'note' => $r->session()->get('note')];
    });
    Route::get('/cached', fn () => ['n' => Cache::remember('comments', 3600, fn () => Comment::count()), 'hits' => Cache::increment('hits')]);
    Route::get('/rollback', function () {
        try {
            DB::transaction(function () {
                Post::query()->update(['published' => false]);
                DB::table('comments')->insert(['post_id' => 999, 'body' => 'no such post']);
            });
        } catch (\Illuminate\Database\QueryException $e) {
            return ['code' => $e->getCode(), 'message' => $e->getMessage(), 'live' => Post::live()->count()];
        }
    });
    Route::get('/report', fn () => [
        'join' => DB::table('posts')->leftJoin('comments', 'posts.id', '=', 'comments.post_id')
            ->selectRaw('posts.kind, count(comments.id) as n, sum(price) as total, avg(ratio) as mean')->groupBy('posts.kind')->get(),
        'chunks' => tap(collect(), fn ($c) => Post::chunkById(5, fn ($p) => $c->push($p->pluck('id')))),
        'sets' => DB::selectResultSets('CALL two_sets(4)'),
    ]);
    Route::get('/queue', function () {
        dispatch(fn () => null)->onQueue('later');
        return ['jobs' => DB::table('jobs')->count(), 'queue' => DB::table('jobs')->value('queue')];
    });
    Route::get('/error', fn () => DB::select('select * from nowhere'));
});
