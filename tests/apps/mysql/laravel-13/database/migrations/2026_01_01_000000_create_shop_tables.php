<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\{DB, Schema};

return new class () extends Migration {
    public function up(): void
    {
        Schema::create('posts', function (Blueprint $t) {
            $t->id();
            $t->string('title')->unique();
            $t->json('meta')->nullable();
            $t->boolean('published')->default(false);
            $t->dateTime('at', 3)->nullable();
            $t->decimal('price', 10, 3)->default(0);
            $t->double('ratio')->nullable();
            $t->float('small')->nullable();
            $t->unsignedBigInteger('big')->nullable();
            $t->bigInteger('neg')->nullable();
            $t->binary('raw')->nullable();
            $t->year('y')->nullable();
            $t->time('tm', 2)->nullable();
            $t->enum('kind', ['a', 'bc'])->default('a');
            $t->set('flags', ['x', 'y'])->nullable();
            $t->char('code', 4)->nullable()->comment('a "comment"');
            $t->fullText('title');
            $t->softDeletes();
            $t->timestamps();
        });
        Schema::create('comments', function (Blueprint $t) {
            $t->id();
            $t->foreignId('post_id')->constrained()->cascadeOnDelete();
            $t->text('body');
            $t->timestamps();
            $t->index(['post_id', 'created_at']);
        });
        Schema::table('posts', fn (Blueprint $t) => $t->string('slug', 100)->nullable()->after('title')->index());
        DB::statement('CREATE OR REPLACE VIEW post_titles AS SELECT id, title FROM posts');
        DB::unprepared('DROP PROCEDURE IF EXISTS two_sets');
        DB::unprepared('CREATE PROCEDURE two_sets(IN a INT) BEGIN SELECT a AS a; SELECT a+1 AS b, "x" AS c; END');
    }
    public function down(): void
    {
        DB::unprepared('DROP PROCEDURE IF EXISTS two_sets');
        DB::statement('DROP VIEW post_titles');
        Schema::dropIfExists('comments');
        Schema::dropIfExists('posts');
    }
};
