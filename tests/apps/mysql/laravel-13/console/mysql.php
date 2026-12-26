<?php

require __DIR__.'/boot.php';
use App\Models\{Post, Comment, User};
use Illuminate\Support\Facades\{DB, Schema, Cache, Queue, Session};

\Carbon\Carbon::setTestNow('2026-02-01 00:00:00');
Illuminate\Support\Str::createRandomStringsUsing(fn ($n) => str_repeat('r', $n));
config(['cache.stores.database.lock_lottery' => [0, 100]]);
$dump = fn ($v) => (function () use ($v) {
    ob_start();
    var_dump($v);
    return preg_replace('/#\d+/', '#', ob_get_clean());
})();
section('types', fn () => $dump(array_map(fn ($r) => array_diff_key((array) $r, ['raw' => 1]) + ['rawhex' => bin2hex($r->raw)], DB::select('select * from posts where id in (?, ?) order by id', [1, 7]))));
section('types-emulated', function () use ($dump) {
    config(['database.connections.emu' => config('database.connections.mysql')]);
    config(['database.connections.emu.options' => [PDO::ATTR_EMULATE_PREPARES => true]]);
    return $dump(DB::connection('emu')->select('select id, price, ratio, small, big, neg, y, tm, at, published, ? as s, ? as i, ? as f, ? as n, ? as b from posts where id = ?', ["o'x\\", 5, 1.5, null, true, 2]));
});
section('eloquent', fn () => [
    'with' => Post::with('comments')->orderBy('id')->limit(3)->get()->makeHidden('raw')->toArray(),
    'count' => Comment::count(),
    'avg' => Post::avg('price'),
    'sum' => Post::sum('ratio'),
    'max' => Post::max('neg'),
    'exists' => Post::whereTitle('no')->exists(),
    'has' => Post::has('comments', '>=', 2)->pluck('id'),
    'withCount' => Post::withCount('comments')->withSum('comments', 'id')->orderByDesc('id')->limit(2)->get(['id'])->toArray(),
    'json' => Post::where('meta->n', '>', 9)->pluck('id'),
    'jsonc' => Post::whereJsonContains('meta->tags', 't3')->pluck('title'),
    'ft' => Post::whereFullText('title', 'Post')->count(),
    'whereIn' => User::whereIn('id', range(1, 25))->count(),
    'date' => Post::whereDate('at', '2026-01-03')->pluck('id'),
    'scope' => Post::live()->latest('id')->first()->only('id', 'title', 'published'),
]);
section('write', function () {
    $p = Post::create([
        'title' => "New 'q' \\ % _",
        'meta' => ['x' => 1.50, 'u' => 'é'],
        'price' => '9.995',
        'raw' => "\0\x1a\n",
    ]);
    $c = $p->comments()->createMany([['body' => 'a'], ['body' => 'b']]);
    $p->update(['title' => 'Upd', 'meta->x' => 2]);
    $r = $p->fresh();
    $p->delete();
    return [
        $r->makeHidden('raw')->toArray(),
        bin2hex($r->raw),
        Post::withTrashed()->count(),
        Post::count(),
        $p->restore(),
        $p->forceDelete(),
        Comment::whereKey($c->modelKeys())->count(),
        DB::table('posts')->where('id', '<', 4)->increment('neg', 5),
        DB::table('posts')->updateOrInsert(['title' => 'uoi'], ['price' => 1]),
        DB::table('posts')->upsert([
            ['title' => 'uoi', 'price' => 3],
            ['title' => 'uoj', 'price' => 4],
        ], ['title'], ['price']),
        DB::table('posts')->insertOrIgnore([['title' => 'uoi'], ['title' => 'uok']]),
        User::firstOrCreate(['email' => 'u1@example.com'], ['name' => 'z', 'password' => 'y'])->id,
        DB::table('comments')->join('posts', 'posts.id', '=', 'comments.post_id')->where('posts.id', 3)->delete(),
    ];
});
section('transactions', function () {
    $o = [];
    try {
        DB::transaction(function () {
            DB::table('users')->where('id', 1)->update(['name' => 'gone']);
            throw new RuntimeException('roll');
        });
    } catch (RuntimeException $e) {
        $o[] = $e->getMessage();
    } $o[] = User::find(1)->name;
    DB::beginTransaction();
    User::whereKey(1)->update(['name' => 'l1']);
    DB::beginTransaction();
    User::whereKey(1)->update(['name' => 'l2']);
    $o[] = DB::transactionLevel();
    DB::rollBack();
    $o[] = User::find(1)->name;
    DB::commit();
    $o[] = User::lockForUpdate()->find(1)->name;
    $o[] = DB::connection()->getPdo()->inTransaction();
    DB::beginTransaction();
    DB::statement('CREATE TABLE ddl_t (i int)');
    $o[] = DB::connection()->getPdo()->inTransaction();
    try {
        DB::commit();
    } catch (Throwable $e) {
        $o[] = get_class($e).$e->getMessage();
    } return $o;
});
foreach (['unique' => fn () => Post::create(['title' => 'Post 1 é😀']), 'fk' => fn () => Comment::insert(['post_id' => 999, 'body' => 'x']), 'syntax' => fn () => DB::select('selec 1'), 'nocol' => fn () => DB::select('select nope from posts where id = ?', [1]), 'notable' => fn () => DB::table('nope')->get(), 'toolong' => fn () => Post::create(['title' => str_repeat('x', 300)]), 'badenum' => fn () => DB::insert('insert into posts (title, kind) values (?, ?)', ['e', 'zz']), 'count' => fn () => DB::select('select ? , ?', [1])] as $k => $f) {
    section("error-$k", function () use ($f) {
        try {
            $f();
            return 'none';
        } catch (Illuminate\Database\QueryException $e) {
            return [
                get_class($e),
                $e->getMessage(),
                $e->getCode(),
                $e->errorInfo,
                get_class($e->getPrevious()),
                $e->getPrevious()->getCode(),
            ];
        }
    });
}
section('cursor-chunk', function () {
    $o = [];
    foreach (DB::table('users')->orderBy('id')->cursor() as $u) {
        $o[] = $u->id;
        if ($u->id > 5) {
            break;
        }
    } $o[] = DB::table('users')->count();
    DB::table('users')->orderBy('id')->chunk(10, function ($c) use (&$o) {
        $o[] = count($c);
    });
    User::lazyById(7)->each(function ($u) use (&$o) {
        $o[] = $u->id;
    });
    return implode(',', $o);
});
section('unbuffered', function () {
    $pdo = DB::connection()->getPdo();
    $pdo->setAttribute(Pdo\Mysql::ATTR_USE_BUFFERED_QUERY, false);
    $n = 0;
    foreach (DB::cursor('select a.id, b.name from users a cross join users b order by a.id, b.id') as $r) {
        $n += $r->id;
    } $s = $pdo->query('select id from users');
    $s->fetch();
    try {
        $pdo->query('select 1');
        $e = 'none';
    } catch (PDOException $x) {
        $e = $x->getMessage();
    } $s->closeCursor();
    $pdo->setAttribute(Pdo\Mysql::ATTR_USE_BUFFERED_QUERY, true);
    return [$n, $e, $pdo->query('select 2')->fetchColumn()];
});
section('procedures', fn () => [
    DB::select('call two_sets(?)', [4]),
    DB::selectResultSets('call two_sets(?)', [5]),
    DB::scalar('select count(*) from post_titles'),
]);
section('schema', fn () => [
    Schema::getColumns('posts'),
    Schema::getIndexes('posts'),
    Schema::getForeignKeys('comments'),
    collect(Schema::getTables())->where('schema', 'rhp_app_lv')->map(fn ($t) => $t['name'].'/'.$t['engine'].'/'.$t['collation'])->values(),
    Schema::getViews('rhp_app_lv'),
    Schema::hasColumn('posts', 'slug'),
]);
section('schema-change', function () {
    Schema::table('posts', function ($t) {
        $t->renameColumn('slug', 'slug2');
        $t->string('code', 40)->default('zz')->change();
        $t->dropColumn('small');
    });
    Schema::rename('comments', 'remarks');
    return [Schema::getColumnListing('posts'), Schema::hasTable('remarks')];
});
section('cache-db', function () {
    Cache::put('k', ['v' => [1, 2], 'b' => "\0é"], 60);
    Cache::increment('n');
    Cache::add('n2', 5, 60);
    Cache::increment('n2', 5);
    $l = Cache::lock('l', 5);
    return [
        Cache::get('k'),
        Cache::get('n2'),
        Cache::add('k', 1),
        Cache::many(['k', 'none']),
        Cache::remember('r', 10, fn () => 'computed'),
        $l->get(),
        Cache::lock('l', 5)->get(),
        $l->release(),
        Cache::forget('k'),
        Cache::has('k'),
        Cache::flush(),
    ];
});
section('queue-db', function () {
    App\Jobs\RecordVisit::dispatch('Ann', ['z' => 1]);
    App\Jobs\RecordVisit::dispatch('Later')->delay(60);
    Queue::bulk([new App\Jobs\RecordVisit('b1'), new App\Jobs\RecordVisit('b2')]);
    $n = [Queue::size()];
    $w = app('queue.worker');
    $w->runNextJob('database', 'default', new Illuminate\Queue\WorkerOptions());
    $n[] = Queue::size();
    $n[] = Cache::get('rhp-job');
    return $n;
});
section('pdo', function () {
    $p = DB::connection()->getPdo();
    return [
        get_class($p),
        $p->getAttribute(PDO::ATTR_SERVER_VERSION),
        $p->getAttribute(PDO::ATTR_CLIENT_VERSION),
        $p->getAttribute(PDO::ATTR_CONNECTION_STATUS),
        $p->getAttribute(PDO::ATTR_DRIVER_NAME),
        $p->quote("a'\"\\\0\n\x1a"),
        DB::getServerVersion(),
        DB::connection()->isMaria(),
        DB::selectOne('select @@sql_mode m, @@collation_connection c'),
    ];
});
section('reconnect', function () {
    DB::statement('SET SESSION wait_timeout = 1');
    sleep(2);
    $r = [DB::scalar('select 7')];
    DB::statement('SET SESSION wait_timeout = 1');
    DB::beginTransaction();
    sleep(2);
    try {
        DB::select('select 8');
    } catch (Throwable $e) {
        $r[] = get_class($e).': '.$e->getMessage();
    } return $r;
});
section('log', function () {
    DB::enableQueryLog();
    User::where('id', '>', 23)->pluck('email');
    return array_map(fn ($q) => [$q['query'], $q['bindings']], DB::getQueryLog());
});
