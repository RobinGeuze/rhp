<x-page title="Register">
<form method="post" action="{{ route('register') }}">@csrf
@foreach ($errors->getMessages() as $field => $messages) <p class="error">{{ $field }}: {{ implode(' ', $messages) }}</p> @endforeach
</form></x-page>
