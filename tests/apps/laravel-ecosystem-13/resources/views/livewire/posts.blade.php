<div>
    <input wire:model.live="q">
    <button wire:click="add">{{ $clicks }}</button>
    <p @class(['total', 'many' => $this->total > 10])>{{ $this->total }}</p>
    @foreach ($posts as $post)
        <li wire:key="post-{{ $post->id }}">{{ $post->title }} by {{ $post->user->name }}, {{ $post->price }}</li>
    @endforeach
    {{ $posts->links() }}
    @error('title') <b>{{ $message }}</b> @enderror
    @foreach ($log as $line) <i>{{ $line }}</i> @endforeach
    <span x-data="{ n: @js($clicks) }" x-text="n"></span>
</div>
