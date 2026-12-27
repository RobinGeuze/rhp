<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Comment extends Model
{
    protected $guarded = [];
    protected $touches = ['post'];
    public function post()
    {
        return $this->belongsTo(Post::class);
    }
}
