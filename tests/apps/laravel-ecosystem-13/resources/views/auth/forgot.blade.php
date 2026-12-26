<x-page title="Reset password"><form method="post" action="{{ route('password.email') }}">@csrf
@if (session('status')) <p>{{ session('status') }}</p> @endif
</form></x-page>
