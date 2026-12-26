<html><head><style>
body { font-family: DejaVu Sans, sans-serif; font-size: 11px }
table { width: 100%; border-collapse: collapse } td, th { border: 1px solid #888; padding: 4px } tr:nth-child(even) td { background: #eef }
.r { text-align: right }
</style></head><body><h1>Invoice é €</h1>
<table><tr><th>Post</th><th>Status</th><th>Price</th></tr>
@foreach ($posts as $post)<tr><td>{{ $post->title }}</td><td>{{ $post->status }}</td><td class="r">{{ $post->price }}</td></tr>
@endforeach</table></body></html>
