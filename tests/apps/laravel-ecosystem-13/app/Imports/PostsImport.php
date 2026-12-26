<?php

namespace App\Imports;

use App\Models\Post;
use Maatwebsite\Excel\Concerns\ToModel;
use Maatwebsite\Excel\Concerns\WithHeadingRow;
use Maatwebsite\Excel\Concerns\WithValidation;

class PostsImport implements ToModel, WithHeadingRow, WithValidation
{
    public function model(array $row): Post
    {
        return new Post(['user_id' => 1, 'title' => 'Imported '.$row['title'], 'price' => $row['price'], 'status' => 'review']);
    }

    public function rules(): array
    {
        return ['title' => ['required', 'string'], 'price' => ['numeric', 'min:0']];
    }
}
