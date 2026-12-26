<?php

namespace App\Livewire;

use App\Models\Post;
use Livewire\Attributes\Computed;
use Livewire\Attributes\Locked;
use Livewire\Attributes\On;
use Livewire\Attributes\Url;
use Livewire\Attributes\Validate;
use Livewire\Component;
use Livewire\WithPagination;

class Posts extends Component
{
    use WithPagination;

    #[Url]
    public string $q = '';

    #[Validate('required|min:3|max:20')]
    public string $title = '';

    #[Locked]
    public int $clicks = 0;

    public array $log = [];

    public function updatedQ(): void
    {
        $this->resetPage();
        $this->log[] = "search {$this->q}";
    }

    public function add(int $by = 1): void
    {
        $this->clicks += $by;
        $this->dispatch('added', by: $by);
    }

    public function save(): void
    {
        $this->validate();
        Post::create(['user_id' => 1, 'title' => $this->title, 'status' => 'draft']);
        $this->reset('title');
        $this->js('window.saved = true');
    }

    #[On('refresh')]
    public function refreshed(): void
    {
        $this->log[] = 'refreshed';
    }

    #[Computed]
    public function total(): int
    {
        return Post::count();
    }

    public function render()
    {
        return view('livewire.posts', [
            'posts' => Post::with('user')->where('title', 'like', "%{$this->q}%")->orderBy('id')->paginate(5),
        ]);
    }
}
