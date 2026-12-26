<?php

// Laravel Excel: a workbook written, read back and imported with validation.

require __DIR__.'/boot.php';

use App\Exports\PostsExport;
use App\Imports\PostsImport;
use App\Models\Post;
use Maatwebsite\Excel\Excel as Type;
use Maatwebsite\Excel\Facades\Excel;
use Maatwebsite\Excel\Validators\ValidationException;
use PhpOffice\PhpSpreadsheet\IOFactory;
use PhpOffice\PhpSpreadsheet\Spreadsheet;
use PhpOffice\PhpSpreadsheet\Writer\Xlsx;

foreach (['xlsx' => Type::XLSX, 'ods' => Type::ODS, 'csv' => Type::CSV, 'html' => Type::HTML] as $ext => $type) {
    $file = storage_path("app/posts.$ext");
    file_put_contents($file, Excel::raw(new PostsExport, $type));
    $sheet = IOFactory::load($file)->getActiveSheet();
    section("$ext read back", [$sheet->getHighestRow(), $sheet->getHighestColumn(), array_slice($sheet->toArray(), 0, 4)]);
    unlink($file);
}

$book = new Spreadsheet;
$sheet = $book->getActiveSheet();
$sheet->fromArray([['Title', 'Price', 'Total'], ['One', 1.5, '=B2*2'], ['Two', 2, '=SUM(B2:B3)'], ['Drei é', 1234.5678, '=ROUND(AVERAGE(B2:B4),2)&" avg"']]);
$sheet->getStyle('B2:B4')->getNumberFormat()->setFormatCode('#,##0.00');
section('formulas', $sheet->toArray());
$file = storage_path('app/import.xlsx');
(new Xlsx($book))->save($file);
Excel::import(new PostsImport, $file);
section('imported', Post::where('title', 'like', 'Imported%')->get()->toArray());
$sheet->setCellValue('B3', 'not a number')->setCellValue('A4', null);
(new Xlsx($book))->save($file);
try {
    Excel::import(new PostsImport, $file);
} catch (ValidationException $e) {
    section('failures', array_map(fn ($f) => [$f->row(), $f->attribute(), $f->errors(), $f->values()], $e->failures()));
}
unlink($file);
