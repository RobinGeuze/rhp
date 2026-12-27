<?php

use Illuminate\Http\Request;
use Illuminate\Support\Facades\Route;

Route::middleware('auth:sanctum')->get('/me', fn (Request $request) => [
    'user' => $request->user(),
    'read' => $request->user()->tokenCan('posts:read'),
    'write' => $request->user()->tokenCan('posts:write'),
]);
