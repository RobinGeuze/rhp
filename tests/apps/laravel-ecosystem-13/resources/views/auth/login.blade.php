<x-page title="Log in">
<form method="post" action="{{ route('login') }}">@csrf
<input name="email" value="{{ old('email') }}"><input name="password" type="password"><button>Log in</button>
@foreach ($errors->all() as $error) <p class="error">{{ $error }}</p> @endforeach
</form></x-page>
