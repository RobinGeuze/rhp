<?php

namespace App\Filament\Resources;

use App\Filament\Resources\PostResource\Pages;
use App\Models\Post;
use Filament\Actions\BulkActionGroup;
use Filament\Actions\DeleteBulkAction;
use Filament\Actions\EditAction;
use Filament\Forms\Components\DateTimePicker;
use Filament\Forms\Components\RichEditor;
use Filament\Forms\Components\Select;
use Filament\Forms\Components\TagsInput;
use Filament\Forms\Components\TextInput;
use Filament\Resources\Resource;
use Filament\Schemas\Components\Section;
use Filament\Schemas\Schema;
use Filament\Tables\Columns\TextColumn;
use Filament\Tables\Filters\SelectFilter;
use Filament\Tables\Table;

class PostResource extends Resource
{
    protected static ?string $model = Post::class;

    protected static ?string $recordTitleAttribute = 'title';

    private const STATUS = ['draft' => 'Draft', 'review' => 'In review', 'published' => 'Published'];

    public static function form(Schema $schema): Schema
    {
        return $schema->components([
            TextInput::make('title')->required()->maxLength(60),
            Select::make('user_id')->relationship('user', 'name')->searchable()->required(),
            Section::make('Content')->columns(2)->schema([
                RichEditor::make('body')->columnSpanFull(),
                Select::make('status')->options(self::STATUS)->default('draft')->live(),
                TextInput::make('price')->numeric()->minValue(0)->prefix('€'),
                DateTimePicker::make('published_at')->visible(fn ($get) => $get('status') === 'published'),
                TagsInput::make('meta.tags'),
            ]),
        ]);
    }

    public static function table(Table $table): Table
    {
        return $table
            ->columns([
                TextColumn::make('title')->searchable()->sortable(),
                TextColumn::make('user.name')->sortable(),
                TextColumn::make('status')->badge()->color(fn (string $state) => ['draft' => 'gray', 'review' => 'warning', 'published' => 'success'][$state]),
                TextColumn::make('price')->money('EUR')->sortable(),
                TextColumn::make('published_at')->date(),
            ])
            ->defaultSort('id')
            ->filters([SelectFilter::make('status')->options(self::STATUS)])
            ->recordActions([EditAction::make()])
            ->toolbarActions([BulkActionGroup::make([DeleteBulkAction::make()])]);
    }

    public static function getPages(): array
    {
        return [
            'index' => Pages\ListPosts::route('/'),
            'create' => Pages\CreatePost::route('/create'),
            'edit' => Pages\EditPost::route('/{record}/edit'),
        ];
    }
}
