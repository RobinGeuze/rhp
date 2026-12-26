<?php

namespace App\Models;

use Illuminate\Database\Eloquent\{Model, SoftDeletes};

class Post extends Model
{
    use SoftDeletes;
    protected $guarded = [];
    protected $casts = ['meta' => 'array', 'published' => 'boolean', 'at' => 'datetime', 'price' => 'decimal:2'];
    public function comments()
    {
        return $this->hasMany(Comment::class);
    } public function scopeLive($q)
    {
        return $q->where('published', true);
    }
}
