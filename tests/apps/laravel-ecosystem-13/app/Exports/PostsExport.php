<?php

namespace App\Exports;

use App\Models\Post;
use Illuminate\Database\Eloquent\Builder;
use Maatwebsite\Excel\Concerns\FromQuery;
use Maatwebsite\Excel\Concerns\ShouldAutoSize;
use Maatwebsite\Excel\Concerns\WithColumnFormatting;
use Maatwebsite\Excel\Concerns\WithHeadings;
use Maatwebsite\Excel\Concerns\WithMapping;
use PhpOffice\PhpSpreadsheet\Shared\Date;
use PhpOffice\PhpSpreadsheet\Style\NumberFormat;

class PostsExport implements FromQuery, ShouldAutoSize, WithColumnFormatting, WithHeadings, WithMapping
{
    public function query(): Builder
    {
        return Post::query()->with('user')->orderBy('id');
    }

    public function headings(): array
    {
        return ['Id', 'Title', 'User', 'Price', 'Published'];
    }

    public function map(mixed $post): array
    {
        return [$post->id, $post->title, $post->user->name, (float) $post->price, $post->published_at ? Date::dateTimeToExcel($post->published_at) : null];
    }

    public function columnFormats(): array
    {
        return ['D' => NumberFormat::FORMAT_NUMBER_00, 'E' => NumberFormat::FORMAT_DATE_YYYYMMDD];
    }
}
